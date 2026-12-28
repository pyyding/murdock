use super::safe::Plan;
use crate::released;
use anyhow::{Result, bail};
use murdock_core::brand::{CLI, NAME};
use murdock_core::update::{News, lines};
use semver::Version;
use std::io::{IsTerminal as _, Write as _};

pub(super) fn update_cmd(args: &[String]) -> Result<()> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let updater = match released::updater() {
        Ok(updater) => updater,
        Err(off) if has("--check") => {
            if has("--json") {
                let says = serde_json::json!({ "version": crate::version(), "updates": false, "why": off.to_string() });
                println!("{says:#}");
            } else {
                println!("{NAME} {}: {off}", crate::version());
            }
            return Ok(());
        }
        Err(off) => bail!("{off}"),
    };
    let installed = updater.installed().unwrap_or_else(|| updater.running().clone());

    if has("--back") {
        let Some(previous) = updater.previous() else {
            bail!("the version before {installed} is not here any more")
        };
        if older(&installed, &previous).ask(args, &format!("Go back to {previous}?"))? {
            updater.back()?;
            println!("{NAME} is {previous}. Restart an open window to run it.");
        }
        return Ok(());
    }

    let offer = updater.look(true)?;
    if has("--check") && has("--json") {
        let next = offer
            .as_ref()
            .map(|o| serde_json::json!({ "version": o.version.to_string(), "date": o.date, "news": o.news }));
        let says = serde_json::json!({ "version": installed.to_string(), "updates": true, "next": next });
        println!("{says:#}");
        return Ok(());
    }
    let Some(offer) = offer else {
        println!("{NAME} {installed} is the newest version");
        return Ok(());
    };
    let said = newer(&installed, (&offer.version, &offer.date), &offer.news, offer.sha256());
    if has("--check") {
        println!("`{CLI} update` puts it in place");
        return Ok(());
    }
    if !said.ask(args, &format!("Update to {}?", offer.version))? {
        return Ok(());
    }
    let shown = std::io::stderr().is_terminal();
    let mut last = 101;
    updater.prepare(&offer, |got, whole| {
        let percent = got * 100 / whole.max(1);
        if shown && percent != last {
            last = percent;
            eprint!("\r{percent:>3} % of {} MB", whole.div_ceil(1 << 20));
            let _ = std::io::stderr().flush();
        }
    })?;
    if shown {
        eprintln!();
    }
    let now = updater.swap()?;
    println!("{NAME} is {now}. Restart an open window to run it.");
    Ok(())
}

fn newer(installed: &Version, (version, date): (&Version, &str), news: &[News], sha256: &str) -> Plan {
    let mut said = Plan::new();
    said.say(format!("{NAME} {installed} → {version} ({date})"));
    for line in lines(news) {
        said.say(format!("  {line}"));
    }
    said.say(format!("  sha256 {sha256}"));
    said
}

fn older(installed: &Version, previous: &Version) -> Plan {
    let mut said = Plan::new();
    said.say(format!("{NAME} {installed} → {previous}"));
    said.say(format!("{installed} will not be offered again by itself."));
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_version_or_archive_is_another_plan() {
        let v = |s: &str| s.parse::<Version>().unwrap();
        let up = |from: &str, to: &str, sha: &str| newer(&v(from), (&v(to), "2026-12-14"), &[], sha).code("");
        let one = up("0.1.0", "0.2.0", "aa");
        assert_eq!(one, up("0.1.0", "0.2.0", "aa"));
        for other in [up("0.1.1", "0.2.0", "aa"), up("0.1.0", "0.3.0", "aa"), up("0.1.0", "0.2.0", "bb")] {
            assert_ne!(one, other);
        }
        let back = |from: &str, to: &str| older(&v(from), &v(to)).code("");
        assert_ne!(back("0.2.0", "0.1.0"), back("0.3.0", "0.1.0"));
        assert_ne!(back("0.3.0", "0.1.0"), back("0.3.0", "0.2.0"));
    }
}
