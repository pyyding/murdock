use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;

use super::protocol::{Kind, Refused, answer};

const LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    Socket(PathBuf),
    Command(String),
}

impl Transport {
    pub fn call(&self, req: &Value, timeout: Duration) -> Result<Value> {
        let mut line = serde_json::to_vec(req)?;
        line.push(b'\n');
        let got = match self {
            Transport::Socket(path) => socket(path, &line, timeout)?,
            Transport::Command(run) => command(run, &line, timeout)?,
        };
        let v: Value = serde_json::from_str(&got).context("the adapter's answer did not parse")?;
        answer(v)
    }
}

#[cfg(unix)]
fn socket(path: &std::path::Path, line: &[u8], timeout: Duration) -> Result<String> {
    use std::os::unix::net::UnixStream;
    let mut s = UnixStream::connect(path).map_err(|_| {
        Refused::new(Kind::Unreachable, format!("nothing is listening at {}", path.display()))
    })?;
    s.set_read_timeout(Some(timeout))?;
    s.write_all(line)?;
    let mut answer = String::new();
    BufReader::new(s.take(LIMIT)).read_line(&mut answer).context("the adapter did not answer in time")?;
    Ok(answer)
}

#[cfg(not(unix))]
fn socket(_: &std::path::Path, _: &[u8], _: Duration) -> Result<String> {
    Err(Refused::new(Kind::Unreachable, "a socket adapter needs a Unix socket").into())
}

fn command(run: &str, line: &[u8], timeout: Duration) -> Result<String> {
    let (shell, flag) = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
    let mut child = Command::new(shell)
        .args([flag, run])
        .env("PATH", crate::login_path::path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Refused::new(Kind::Unreachable, format!("`{run}` did not start: {e}")))?;
    let stdin = child.stdin.take().context("no stdin")?;
    let stdout = child.stdout.take().context("no stdout")?;
    let stderr = child.stderr.take().context("no stderr")?;
    crate::pipe::write_while_the_answer_is_read(stdin, line.to_vec());
    let (tx, rx) = std::sync::mpsc::channel();
    crate::work::spawn("transport", move || {
        let mut answer = String::new();
        let got = BufReader::new(stdout.take(LIMIT)).read_line(&mut answer).map(|_| answer);
        let _ = tx.send(got);
    });
    let got = rx.recv_timeout(timeout);
    let _ = child.kill();
    let _ = child.wait();
    match got {
        Ok(Ok(answer)) if !answer.trim().is_empty() => Ok(answer),
        Ok(_) => {
            let mut err = String::new();
            let _ = stderr.take(4096).read_to_string(&mut err);
            let err = err.trim();
            Err(Refused::new(
                Kind::Unreachable,
                if err.is_empty() { format!("`{run}` answered nothing") } else { format!("`{run}`: {err}") },
            )
            .into())
        }
        Err(_) => Err(Refused::new(Kind::Unreachable, format!("`{run}` did not answer in time")).into()),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_command_adapter_answers_one_line() {
        let t = Transport::Command(r#"read l; echo '{"ok":true,"href":"x"}'"#.into());
        let v = t.call(&json!({"op": "put"}), Duration::from_secs(5)).unwrap();
        assert_eq!(v["href"], "x");
    }

    #[test]
    fn a_command_that_says_nothing_is_unreachable_with_its_words() {
        let t = Transport::Command("echo broken >&2".into());
        let e = t.call(&json!({}), Duration::from_secs(5)).unwrap_err();
        assert_eq!(Refused::kind_of(&e), Kind::Unreachable);
        assert!(e.to_string().contains("broken"));
    }
}
