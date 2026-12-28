use std::io::{BufRead, BufReader, Read};
use std::ops::Range;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use regex::{Regex, RegexBuilder};

use super::{Arg, Git, args, log_command, not_a_rev, rev};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Grep {
    pub case: bool,
    pub word: bool,
    pub regex: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub line: u32,
    pub text: String,
    pub lit: Range<usize>,
    pub other: bool,
}

#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Running>>);

#[derive(Default)]
struct Running {
    stopped: bool,
    git: Option<Child>,
}

impl Stop {
    pub fn stop(&self) {
        let mut now = self.0.lock().unwrap_or_else(|e| e.into_inner());
        now.stopped = true;
        if let Some(git) = &mut now.git {
            let _ = git.kill();
        }
    }

    fn watch(&self, mut git: Child) {
        let mut now = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if now.stopped {
            let _ = git.kill();
        }
        now.git = Some(git);
    }

    fn stopped(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).stopped
    }

    fn done(&self) -> Option<Child> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).git.take()
    }
}

const OTHER_LETTERS: usize = 4;
const ROW: usize = 240;
const CUT_PAST: usize = 36;
const CUT_KEEPS: usize = 16;

const STDERR_KEPT: u64 = 4096;

struct Wanted {
    kind: &'static str,
    pattern: String,
    typed: Option<Regex>,
    other: Option<Regex>,
}

impl Wanted {
    fn new(text: &str, how: Grep) -> Self {
        let read = |p: String| RegexBuilder::new(&p).case_insensitive(!how.case).build().ok();
        let word = |p: &str| if how.word { format!(r"\b(?:{p})\b") } else { p.to_string() };
        if how.regex {
            return Wanted { kind: "-P", pattern: text.into(), typed: read(word(text)), other: None };
        }
        let typed = regex::escape(text);
        let plain = Wanted { kind: "-F", pattern: text.into(), typed: read(word(&typed)), other: None };
        let letters: Vec<String> =
            text.chars().filter(char::is_ascii_alphanumeric).map(String::from).collect();
        let name = text.chars().all(|c| c.is_ascii_alphanumeric() || "-_ ./".contains(c));
        if how != Grep::default() || !name || letters.len() < OTHER_LETTERS {
            return plain;
        }
        let other = format!("(^|[^0-9A-Za-z])({})", letters.join("[-_ ./]?"));
        Wanted { kind: "-P", pattern: format!("{typed}|{other}"), other: read(other), ..plain }
    }

    fn hit(&self, path: String, line: u32, text: &str) -> Hit {
        let typed = self.typed.as_ref().and_then(|r| r.find(text)).map(|m| m.range());
        let other = match typed {
            Some(_) => None,
            None => self.other.as_ref().and_then(|r| r.captures(text)?.get(2)).map(|m| m.range()),
        };
        let at = typed.or(other.clone()).unwrap_or_default();
        let (text, lit) = around(text, at);
        Hit { path, line, text, lit, other: other.is_some() }
    }
}

fn around(text: &str, at: Range<usize>) -> (String, Range<usize>) {
    let edge = |mut n: usize| {
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        n
    };
    let indent = (text.len() - text.trim_start().len()).min(at.start);
    let (from, cut) = match at.start > indent + CUT_PAST {
        true => (edge(at.start - CUT_KEEPS), "…"),
        false => (indent, ""),
    };
    let to = edge(text.len().min(from + ROW));
    let shown = format!("{cut}{}", text[from..to].trim_end());
    let moved = |n: usize| (n.saturating_sub(from) + cut.len()).min(shown.len());
    (shown.clone(), moved(at.start)..moved(at.end))
}

impl Git {
    pub fn grep_text(
        &self,
        text: &str,
        how: Grep,
        rev: Option<&str>,
        max: usize,
        stop: &Stop,
    ) -> Result<Vec<Hit>> {
        let rev = rev.map(|r| self.rev(r)).transpose()?;
        let wanted = Wanted::new(text, how);
        match self.grep(&wanted, how, rev.as_ref(), max, stop) {
            Err(e) if wanted.kind == "-P" && e.to_string().contains("Perl-compatible") => {
                self.grep(&Wanted { kind: "-E", ..wanted }, how, rev.as_ref(), max, stop)
            }
            found => found,
        }
    }

    fn grep(
        &self,
        wanted: &Wanted,
        how: Grep,
        rev: Option<&rev::Rev>,
        max: usize,
        stop: &Stop,
    ) -> Result<Vec<Hit>> {
        let args = args!["grep", "-n", "-z", "-I", wanted.kind, "--no-color", "--no-column", "--full-name"];
        let mut args = args.to_vec();
        if !how.case {
            args.push("-i".into());
        }
        if how.word {
            args.push("-w".into());
        }
        args.extend(args!["-e", not_a_rev(&wanted.pattern)]);
        args.extend(rev.map(Arg::from));
        args.push("--".into());
        let args = &rev::line(&args)[..];
        let start = std::time::Instant::now();
        let mut git = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("running git {}", args.join(" ")))?;
        let out = git.stdout.take().context("git's output")?;
        let errors = git.stderr.take().map(|mut errors| {
            crate::work::spawn("grep", move || {
                let mut said = Vec::new();
                let _ = errors.by_ref().take(STDERR_KEPT).read_to_end(&mut said);
                let _ = std::io::copy(&mut errors, &mut std::io::sink());
                String::from_utf8_lossy(&said).into_owned()
            })
        });
        stop.watch(git);
        let prefix = rev.map(|r| format!("{r}:")).unwrap_or_default();
        let (mut typed, mut other) = (Vec::new(), Vec::new());
        let mut lines = BufReader::new(out);
        let mut line = Vec::new();
        let mut broken = None;
        while typed.len() < max {
            match lines.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => {
                    broken = Some(e);
                    break;
                }
            }
            if line.iter().filter(|b| **b == 0).count() < 2 {
                continue; // the path itself holds a newline
            }
            let read = String::from_utf8_lossy(&line);
            let mut parts = read.trim_end_matches(['\n', '\r']).splitn(3, '\0');
            if let (Some(path), Some(Ok(no)), Some(text)) =
                (parts.next(), parts.next().map(str::parse), parts.next())
            {
                let hit = wanted.hit(path.strip_prefix(&prefix).unwrap_or(path).to_string(), no, text);
                if !hit.other {
                    typed.push(hit);
                } else if other.len() < max {
                    other.push(hit);
                }
            }
            line.clear();
        }
        let mut git = stop.done().context("the search was not started")?;
        let ended = typed.len() == max || broken.is_some() || stop.stopped();
        if ended {
            let _ = git.kill();
        }
        drop(lines);
        let status = git.wait()?;
        let said = errors.and_then(|e| e.join().ok()).unwrap_or_default();
        log_command(start, args, ended || status.code().is_some_and(|c| c < 2));
        if status.code().is_some_and(|c| c > 1) {
            bail!("git grep: {}", said.trim());
        }
        if let Some(e) = broken {
            return Err(e).context("reading what git grep found");
        }
        typed.extend(other);
        typed.truncate(max);
        Ok(typed)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::temp_repo;
    use super::*;

    fn search(files: &[(&str, &str)]) -> (tempfile::TempDir, Git) {
        let (dir, g) = temp_repo();
        for (path, text) in files {
            std::fs::write(dir.path().join(path), text).unwrap();
        }
        g.run(&args!["add", "-A"]).unwrap();
        g.run(&args!["commit", "-qm", "m"]).unwrap();
        (dir, g)
    }

    #[test]
    fn a_search_of_every_file_is_read_as_its_options_say() {
        let (_dir, g) = search(&[("m.txt", "Member\nmember\nmembership\na.b\naxb\n")]);
        let lines = |q: &str, how: Grep| -> Vec<u32> {
            let found = g.grep_text(q, how, Some("HEAD"), 50, &Stop::default()).unwrap();
            found.into_iter().map(|h| h.line).collect()
        };
        let plain = Grep::default();
        assert_eq!(lines("Member", plain), [1, 2, 3], "any case, capitals or not");
        assert_eq!(lines("member", Grep { case: true, ..plain }), [2, 3]);
        assert_eq!(lines("member", Grep { word: true, ..plain }), [1, 2]);
        assert_eq!(lines("a.b", plain), [4], "a plain query's dot is a dot");
        assert_eq!(lines("a.b", Grep { regex: true, ..plain }), [4, 5]);
        assert!(lines("nowhere", plain).is_empty());
        let bad = g.grep_text("a(", Grep { regex: true, ..plain }, Some("HEAD"), 50, &Stop::default());
        assert!(bad.is_err());
    }

    #[test]
    fn other_separators_are_found_after_what_was_typed() {
        let (_dir, g) = search(&[
            ("a.txt", "  run docker-compose up\nDOCKER COMPOSE\nmydocker-compose\ndocker, compose\n"),
            ("b:c.txt", "dockercompose\n"),
        ]);
        let found = |q: &str, how: Grep, max: usize| -> Vec<(String, u32, String)> {
            let hits = g.grep_text(q, how, Some("HEAD"), max, &Stop::default()).unwrap();
            hits.into_iter().map(|h| (h.path, h.line, h.text[h.lit].to_string())).collect()
        };
        let at = |p: &str, n, lit: &str| (p.to_string(), n, lit.to_string());
        let all = [at("b:c.txt", 1, "dockercom"), at("a.txt", 1, "docker-com"), at("a.txt", 2, "DOCKER COM")];
        assert_eq!(found("dockercom", Grep::default(), 9), all);
        assert_eq!(found("dockercom", Grep::default(), 1), all[..1], "as typed first, however few");
        assert_eq!(found("dockercom", Grep { case: true, ..Grep::default() }, 9), all[..1]);
        let typed = found("docker-comp", Grep::default(), 9);
        assert_eq!(typed[..2], [at("a.txt", 1, "docker-comp"), at("a.txt", 3, "docker-comp")]);
        assert_eq!(found("docker, com", Grep::default(), 9), [at("a.txt", 4, "docker, com")], "no name");
        assert_eq!(found("run  docker", Grep::default(), 9), [at("a.txt", 1, "run docker")]);
    }

    #[test]
    fn a_long_line_is_cut_to_what_is_around_the_match() {
        let long = format!("\t{}needle{}", "é".repeat(400), "x".repeat(400));
        let (text, lit) = around(&long, 801..807);
        assert_eq!(&text[lit], "needle");
        assert!(text.len() <= ROW + "…".len() && text.starts_with('…'));
        assert_eq!(around("\t\tlet x = 1;", 6..7), ("let x = 1;".to_string(), 4..5));
    }

    #[test]
    fn a_stopped_search_ends() {
        let (_dir, g) = search(&[("m.txt", "member\n")]);
        let stop = Stop::default();
        stop.stop();
        let _ = g.grep_text("member", Grep::default(), None, 50, &stop);
        assert!(stop.done().is_none(), "nothing is left running");
    }
}
