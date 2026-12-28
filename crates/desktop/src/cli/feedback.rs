use super::safe::{self, Plan};
use anyhow::{Context as _, Result, bail};
use murdock_core::brand::NAME;
use murdock_core::config::Config;
use murdock_core::reports::{Channel, Desk, KEPT_DAYS, Kind, MESSAGE, Report, email_reads};

pub(super) fn feedback_cmd(args: &[String]) -> Result<()> {
    let Some(to) = crate::reports::channel() else {
        bail!("this build was given nowhere to send feedback");
    };
    crate::reports::load(&Config::load()?);
    let desk = Desk::here().context("no data directory to keep it in")?;
    if args.iter().any(|a| a == "--crash") {
        murdock_core::reports::crash::ended(&desk);
        let Some(report) = desk.asks() else {
            println!("no crash is waiting to be sent");
            return Ok(());
        };
        if said(&report).ask(args, &format!("Send it to the people who make {NAME}?"))? {
            desk.answered(&report, true)?;
            send(&desk, to)?;
        }
        return Ok(());
    }
    let (mut words, mut email, mut log) = (Vec::new(), String::new(), false);
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--email" => email = rest.next().context("--email needs an address")?.clone(),
            "--log" => log = true,
            "--yes" | "--dry-run" => {}
            _ => words.push(a.as_str()),
        }
    }
    let message = match words[..] {
        ["-"] => std::io::read_to_string(std::io::stdin()).context("reading stdin")?,
        _ => words.join(" "),
    };
    if message.trim().is_empty() {
        bail!("say what to send: TEXT, or `-` for stdin");
    }
    if message.chars().count() > MESSAGE {
        bail!("that is longer than the {MESSAGE} characters the site takes");
    }
    if !email.is_empty() && !email_reads(&email) {
        bail!("{email} is not an email address");
    }
    let log = log.then(crate::reports::recent_log);
    let mut report =
        Report::feedback(crate::version(), &message, &email, log.as_deref(), &crate::reports::scrub());
    if safe::must_ask()
        && let Some(shown) = desk.shown().filter(|s| s.log.is_some() && report.log.is_some())
        && (&shown.message, &shown.email) == (&report.message, &report.email)
    {
        report = shown;
    }
    match said(&report).ask(args, &format!("Send it to the people who make {NAME}?")) {
        Ok(true) => {}
        Ok(false) => return Ok(()),
        Err(e) => {
            if safe::waits(&e) && report.log.is_some() {
                desk.show(&report)?;
            }
            return Err(e);
        }
    }
    desk.post(Kind::Feedback, &report)?;
    send(&desk, to)
}

fn said(report: &Report) -> Plan {
    let mut said = Plan::new();
    let (id, at) = (format!("{:<10}{}", "id", report.id), format!("{:<10}{}", "at", report.at));
    for line in report.shown().lines() {
        match line == id || line == at {
            true => said.aside(line),
            false => said.say(line),
        }
    }
    said.say("");
    said
}

fn send(desk: &Desk, to: &Channel) -> Result<()> {
    let sent = desk.send(to, chrono::Utc::now());
    match sent {
        _ if sent.refused > 0 && sent.sent == 0 => bail!("the site did not take it; the log says why"),
        _ if sent.left > 0 => println!("kept: {NAME} sends it when it is open and the network is back"),
        _ if sent.sent > 0 => println!("sent, thank you"),
        _ if sent.expired > 0 => {
            println!("not sent: it waited more than {KEPT_DAYS} days to go out, so it was dropped")
        }
        _ => println!("not sent: nothing was waiting to go out"),
    }
    Ok(())
}
