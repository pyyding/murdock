//! `bring`: a person's accounts, repositories and settings from their other computer, or to it.

use std::net::SocketAddr;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use murdock_core::brand::{CLI, NAME};
use murdock_core::config::Config;
use murdock_core::remote::bring::{
    self, Answers, Asking, Door, Found, Line, PORT, Sender, Setup, Shut, answers, find_clones,
    goes_from_here, no_store_here, plan_here, save_here, setup_of_here,
};
use murdock_core::remote::tailnet::{Computer, Computers, Off, Tailnet};
use murdock_core::text::{capital, count, one_or};

use super::Args;
use super::safe::{Misuse, Plan, must_ask, somebody_is_there, typed};

/// How long `bring send` waits to be asked.
const WAITS: Duration = Duration::from_secs(10 * 60);

pub(super) fn bring_cmd(args: &Args) -> Result<()> {
    match args.words()[..] {
        [] => list(),
        ["on"] => turn(true),
        ["off"] => turn(false),
        ["send", ref number @ ..] => send(&number.concat()),
        [name] => from(name, args),
        _ => bail!(Misuse(format!("usage: {CLI} bring [COMPUTER]"))),
    }
}

fn turn(on: bool) -> Result<()> {
    Config::write_sends_setup(on)?;
    println!(
        "{}",
        if on {
            "your other computers can ask this one for its setup, and you say yes here each time"
        } else {
            "no computer can ask this one for its setup"
        }
    );
    Ok(())
}

fn computers() -> Result<Computers> {
    Ok(Tailnet::here().ok_or(Off::NotInstalled)?.computers()?)
}

fn at(c: &Computer) -> SocketAddr {
    SocketAddr::new(c.address, PORT)
}

fn list() -> Result<()> {
    let all = computers()?.others;
    if all.is_empty() {
        println!("No other computer of yours is on Tailscale now.");
        return Ok(());
    }
    let said: Vec<Answers> = std::thread::scope(|s| {
        let asked: Vec<_> =
            all.iter().map(|c| murdock_core::work::spawn_scoped(s, "bring", || answers(at(c)))).collect();
        asked.into_iter().map(|a| a.join().unwrap_or(Answers::No)).collect()
    });
    let wide = all.iter().map(|c| c.name.len()).max().unwrap_or(0);
    for (c, said) in all.iter().zip(&said) {
        let said = match said {
            Answers::Yes => "can be asked".into(),
            Answers::OtherVersion => format!("another version of {NAME}: update both"),
            Answers::No => format!("{NAME} is not open there"),
        };
        println!("{:wide$}  {}, {said}", c.name, capital(&c.system));
    }
    if said.contains(&Answers::Yes) {
        println!("\nAsk one with `{CLI} bring NAME`, and say yes on it.");
    }
    Ok(())
}

fn printed(lines: &[Line]) -> Vec<String> {
    lines.iter().map(|l| format!("  {:<13} {}", l.what, l.about)).collect()
}

fn from(name: &str, args: &Args) -> Result<()> {
    let all = computers()?.others;
    let Some(computer) = all.iter().find(|c| c.name.eq_ignore_ascii_case(name)) else {
        bail!("{name} is no other computer of yours that is on Tailscale now; `{CLI} bring` lists them");
    };
    let name = &computer.name;
    let ended = |e: bring::Ended| anyhow::anyhow!(e.says(name));
    let asking = Asking::of(at(computer));
    println!("Say yes on {name}, which shows {} too. Nothing leaves it before.", asking.number);
    knock(&asking, name).map_err(ended)?;
    let setup = asking.wait(|| false).map_err(ended)?;

    let shown = plan_here(&setup, &crate::editor::is_here)?;
    let mut said = Plan::new();
    if shown.asks() {
        said.say(match shown.is_set_up() {
            true => "Something is set up here already.",
            false => "Commands came along. Go on only if you know each of them.",
        });
        for (title, lines) in [
            ("Runs commands", &shown.runs),
            ("Added", &shown.adds),
            ("Changed", &shown.changes),
            ("Stays as it is", &shown.stays),
        ] {
            if !lines.is_empty() {
                said.say(title);
                printed(lines).iter().for_each(|l| said.say(l));
            }
        }
    }
    let in_a_file = no_store_here() && shown.keeps_tokens();
    if in_a_file {
        said.say("This computer has no secret store. The tokens would be in a file only you can read: secrets.toml.");
    }
    if (shown.asks() || in_a_file || must_ask()) && !said.ask(args, &format!("Save what {name} sent?"))? {
        return Ok(());
    }
    save_here(&setup, &shown, crate::theme::user::dir().as_deref(), &crate::editor::is_here)?;
    println!("Everything is here from {name}:");
    let mut lines = shown.came();
    lines.extend(shown.not_here());
    printed(&lines).iter().for_each(|l| println!("{l}"));
    println!("{}", clones(&find_clones(&setup.repositories())?));
    Ok(())
}

/// Asks until the other computer listens: `bring send` there is started once the number is known.
fn knock(asking: &Asking, name: &str) -> Result<(), bring::Ended> {
    let since = Instant::now();
    let mut said = false;
    loop {
        match asking.knock() {
            Err(bring::Ended::Away) if since.elapsed() < bring::LASTS => {}
            told => return told,
        }
        if !said {
            println!(
                "{NAME} is not open on {name}. Open it, or run `{CLI} bring send {}` there.",
                asking.number
            );
            said = true;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn clones(found: &Found) -> String {
    let n: usize = found.folders.iter().map(|(_, n)| n).sum();
    let mut out = match n {
        0 => "No clone of them was found on this computer.".to_string(),
        n => format!(
            "{} {} found on this computer.",
            capital(&count(n)),
            one_or(n, "clone was", "clones were")
        ),
    };
    if found.without > 0 {
        out +=
            &format!(" `{CLI} clone NAME` clones one, and `{CLI} repos add PATH` takes one from elsewhere.");
    }
    out
}

struct FromHere(mpsc::Sender<(String, Result<()>)>);

impl Sender for FromHere {
    fn setup(&self) -> Result<Setup> {
        setup_of_here(crate::theme::user::dir().as_deref())
    }

    fn sent(&self, to: &str, read: Result<()>) {
        let _ = self.0.send((to.to_string(), read));
    }
}

fn send(number: &str) -> Result<()> {
    let given = (!number.is_empty()).then_some(number);
    if given.is_none() && !somebody_is_there() {
        bail!(Misuse(format!(
            "give the number the other computer shows, once the person says yes: {CLI} bring send NUMBER"
        )));
    }
    let (told, sent) = mpsc::channel();
    let door = Door::open(&Config::load()?, Box::new(FromHere(told))).map_err(|shut| match shut {
        Shut::Off => anyhow::anyhow!("{shut}; `{CLI} bring on` turns it on"),
        Shut::Taken => anyhow::anyhow!("{NAME} is open here and takes the ask itself: say yes in its window"),
        shut => shut.into(),
    })?;
    println!("This computer can be asked now, for ten minutes. Open {NAME} on the other one.");
    let since = Instant::now();
    while since.elapsed() < WAITS {
        std::thread::sleep(Duration::from_millis(200));
        let Some(asked) = door.asked() else { continue };
        println!("{} asks for your setup and shows {}. It would get:", asked.from, asked.number);
        printed(&goes_from_here()?).iter().for_each(|l| println!("{l}"));
        let yes = match given {
            Some(number) => number == asked.number,
            None => {
                let said = typed(&format!("Send it to {}? [y/N] ", asked.from))?;
                matches!(said.to_lowercase().as_str(), "y" | "yes")
            }
        };
        if !door.say(asked.id, yes) {
            println!("{} does not ask any more.", asked.from);
            continue;
        }
        if !yes {
            let told = Instant::now();
            while door.waits() && told.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(100));
            }
            bail!("nothing was sent{}", given.map_or(String::new(), |n| format!(": it does not show {n}")));
        }
        let (to, read) = sent
            .recv_timeout(bring::LASTS)
            .map_err(|_| anyhow::anyhow!("{} did not fetch it, and nothing was sent", asked.from))?;
        read.context("nothing was sent")?;
        println!("Your setup went to {to}.");
        return Ok(());
    }
    bail!("nobody asked")
}
