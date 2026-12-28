use anyhow::{Context as _, Result, bail};
use murdock_core::reports::issue::Of;
use murdock_core::reports::{Desk, crash};
use std::io::IsTerminal as _;
use std::process::{Command, Stdio};

/// Any other word is what the person says, `--squash` too.
const FLAGS: [&str; 3] = ["--json", "--idea", "--crash"];

pub(super) fn feedback_cmd(args: &[String]) -> Result<()> {
    let Some(issues) = crate::reports::issues() else {
        bail!("this build was given no repository to open an issue at");
    };
    let has = |f: &str| args.iter().any(|a| a == f);
    let (json, idea, crash) = (has("--json"), has("--idea"), has("--crash"));
    let mut report = None;
    let url = if crash {
        let desk = Desk::here().context("no data directory to keep it in")?;
        crash::ended(&desk);
        let Some(found) = desk.asks() else {
            println!("{}", if json { "null" } else { "no crash is waiting to be reported" });
            return Ok(());
        };
        let url = issues.crash(&found);
        report = Some((desk, found));
        url
    } else {
        let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| !FLAGS.contains(a)).collect();
        let text = match words[..] {
            ["-"] => std::io::read_to_string(std::io::stdin()).context("reading stdin")?,
            _ => words.join(" "),
        };
        let of = if idea { Of::Idea } else { Of::Problem };
        let url = issues.form(of, crate::version(), &murdock_core::about::system(), &text);
        url.context("that is longer than an address holds: open one without it, and paste it there")?
    };
    if json {
        let report = report.map(|(_, report)| report.shown());
        println!("{:#}", serde_json::json!({ "url": url, "report": report }));
        return Ok(());
    }
    if let Some((_, report)) = &report {
        println!("{}\n", report.shown());
    }
    println!("An issue is public, and nothing is posted before you press Submit there:\n{url}");
    let at_terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if at_terminal && !murdock_core::brand::made_up() {
        let open = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        // Not waited for: where xdg-open knows no desktop it is the browser, until that is closed.
        let mut open = Command::new(open);
        open.arg(&url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut open, 0);
        match open.spawn() {
            Ok(_) => report.map_or(Ok(()), |(desk, report)| desk.answered(&report))?,
            Err(_) => println!("No browser was found: open the address yourself."),
        }
    }
    Ok(())
}
