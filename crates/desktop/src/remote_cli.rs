use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use murdock_core::brand::CLI;
use murdock_core::now;
use murdock_core::remote::client::{self, Remotes};
use murdock_core::remote::grants::{Grants, Scope};
use murdock_core::remote::machine::Machine;
use murdock_core::remote::server::{self, Daemon, Owned, Owner};
use murdock_core::usage::Runs;

use crate::cli::flag;
use crate::session::Session;

fn dir() -> Result<PathBuf> {
    murdock_core::remote::default_dir().with_context(murdock_core::brand::no_home)
}

#[derive(Default)]
struct Sessions(Mutex<Option<Kept>>);

struct Kept {
    config: Option<std::time::SystemTime>,
    opened: std::time::Instant,
    walked: std::time::Instant,
    problems: bool,
    sessions: Vec<Arc<Session>>,
}

const WALK: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(15);

fn config_stamp() -> Option<std::time::SystemTime> {
    let path = murdock_core::config::default_path()?;
    std::fs::metadata(path).ok()?.modified().ok()
}

impl Sessions {
    fn all(&self, fresh: bool) -> Vec<Arc<Session>> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let good = kept.as_ref().is_some_and(|k| {
            k.config == config_stamp() && !(k.problems && (fresh || k.opened.elapsed() > RETRY))
        });
        if !good {
            match crate::session::connect_all() {
                Ok(o) => {
                    for p in &o.problems {
                        tracing::warn!(target: "murdock::remote", "{p}");
                    }
                    let now = std::time::Instant::now();
                    *kept = Some(Kept {
                        config: config_stamp(),
                        opened: now,
                        walked: now,
                        problems: !o.problems.is_empty(),
                        sessions: o.sessions.into_iter().map(Arc::new).collect(),
                    });
                }
                Err(e) => {
                    tracing::warn!(target: "murdock::remote", "could not open repositories: {e:#}");
                    *kept = None;
                    return Vec::new();
                }
            }
        }
        let Some(k) = kept.as_mut() else { return Vec::new() };
        if fresh || k.walked.elapsed() > WALK {
            if let Ok(cfg) = murdock_core::config::Config::load() {
                let found = crate::session::discover(&cfg);
                for s in &k.sessions {
                    s.rescan(&found);
                }
            }
            let known: Vec<_> = k.sessions.iter().map(|s| s.repo.clone()).collect();
            match crate::session::discover_local(&known) {
                Ok(new) => k.sessions.extend(new.into_iter().map(Arc::new)),
                Err(e) => tracing::debug!(target: "murdock::remote", "look for new checkouts: {e:#}"),
            }
            k.config = config_stamp();
            k.walked = std::time::Instant::now();
        }
        k.sessions.clone()
    }
}

impl Owner for Sessions {
    fn repositories(&self) -> Vec<Owned> {
        self.all(false)
            .into_iter()
            .filter_map(|s| {
                let git = s.git.clone()?;
                Some(Owned {
                    id: format!("{}/{}", s.repo.workspace, s.repo.repo),
                    git,
                    forge: s.forge.clone(),
                    account: s.config.binding(&s.repo, None).ok().map(|c| c.id()),
                })
            })
            .collect()
    }

    fn sessions(&self, fresh: bool) -> Vec<Arc<Session>> {
        self.all(fresh)
    }

    fn reopen(&self) -> bool {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let old = kept.as_ref().is_some_and(|k| k.opened.elapsed() > RETRY);
        if old {
            *kept = None;
        }
        old
    }

    fn unopened(&self) -> Option<String> {
        murdock_core::config::Config::load().err().map(|e| format!("the settings do not read: {e:#}"))
    }

    fn changed(&self, what: &str) {
        crate::cli::tell_app(what, None);
    }
}

const SERVING: &str = "serving";

fn qr(text: &str) -> Option<String> {
    use qrcode::{Color, EcLevel, QrCode};
    let code = QrCode::with_error_correction_level(text, EcLevel::L).ok()?;
    let (w, quiet) = (code.width() as i32, 2);
    let dark = |x: i32, y: i32| {
        (0..w).contains(&x) && (0..w).contains(&y) && code[(x as usize, y as usize)] == Color::Dark
    };
    let mut out = String::new();
    for y in (-quiet..w + quiet).step_by(2) {
        out.push_str("\x1b[30;107m");
        for x in -quiet..w + quiet {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push_str("\x1b[0m\n");
    }
    Some(out)
}

pub fn serve(args: &[String]) -> Result<()> {
    let port: u16 = flag(args, "--port").map(|p| p.parse()).transpose()?.unwrap_or(server::DEFAULT_PORT);
    let ip = if args.iter().any(|a| a == "--tailscale") {
        server::tailscale_ip()?
    } else {
        flag(args, "--bind").map(|a| a.parse()).transpose()?.unwrap_or([127, 0, 0, 1].into())
    };
    let dir = dir()?;
    let me = Machine::load_or_create(&dir, None)?;
    let running = Daemon::new(dir.clone(), Box::new(Sessions::default())).spawn(SocketAddr::new(ip, port))?;
    let at = dir.join(SERVING);
    if let Err(e) = std::fs::write(&at, format!("http://{}", running.addr)) {
        tracing::warn!(target: "murdock::remote", "remember the address in {}: {e}", at.display());
    }
    println!("{} ({}) serving http://{}", me.name, &me.id[..8], running.addr);
    println!("`{CLI} machines pair [--act]` on this machine prints the code another one pairs with");
    crate::reports::keep_sending();
    crate::memory::sweep_while_open();
    running.wait();
    Ok(())
}

pub fn machines(args: &[String]) -> Result<()> {
    let dir = dir()?;
    match args.first().map(String::as_str).unwrap_or("whoami") {
        "whoami" => {
            let m = Machine::load_or_create(&dir, None)?;
            println!("{}  {}", m.name, m.id);
        }
        "rename" => {
            let m = Machine::rename(&dir, &args[1..].join(" "))?;
            println!("this machine is now {}", m.name);
        }
        "pair" => {
            let scope = if args.iter().any(|a| a == "--act") { Scope::Act } else { Scope::Read };
            let ttl: u64 = flag(args, "--ttl").map(|t| t.parse()).transpose()?.unwrap_or(10);
            let code = Grants::at(&dir).issue_code(scope, ttl * 60, now())?;
            println!("one-time code ({scope:?}, {ttl} min): {code}");
            let at = flag(args, "--url")
                .map(str::to_string)
                .or_else(|| std::fs::read_to_string(dir.join(SERVING)).ok())
                .map(|u| u.trim().trim_end_matches('/').to_string());
            match &at {
                Some(at) => {
                    if let Some(code) = qr(&format!("{at}#{code}")) {
                        println!("\nscan it in the phone app:\n{code}");
                    }
                    println!("or type it there: {at} and the code");
                }
                None => println!("start `{CLI} serve --tailscale` first and this prints a code to scan too"),
            }
            let at = at.unwrap_or_else(|| "http://<this machine's tailnet address>:<port>".into());
            println!("on another computer: {CLI} remote add {at} {code}");
        }
        "list" => {
            let grants = Grants::at(&dir).list()?;
            if grants.is_empty() {
                println!("no machine has paired with this one");
            }
            for g in grants {
                let state = match (g.revoked, g.last_used) {
                    (Some(_), _) => "revoked".to_string(),
                    (None, Some(t)) => format!("last used {}s ago", now().saturating_sub(t)),
                    (None, None) => "never used".to_string(),
                };
                println!("{}  {:<20} {:?}  {state}", g.id, g.client_name, g.scope);
            }
        }
        "revoke" => {
            let who = args.get(1).context("revoke <ID or name>")?;
            let g = Grants::at(&dir).revoke(who, now())?;
            println!("revoked {} ({}); its next request is refused", g.id, g.client_name);
        }
        other => bail!(
            "unknown `machines {other}`; try whoami, rename NAME, pair [--act] [--ttl MIN], list, revoke ID"
        ),
    }
    Ok(())
}

pub fn remote(args: &[String]) -> Result<()> {
    let dir = dir()?;
    let remotes = Remotes::at(&dir);
    match args.first().map(String::as_str).unwrap_or("list") {
        "list" => {
            let all = remotes.list()?;
            if all.is_empty() {
                println!("no paired machines; `{CLI} remote add URL CODE` pairs one");
            }
            for r in all {
                let reach = match client::probe(&r.url) {
                    Ok(m) => format!("{} · v{}", m.name, m.api),
                    Err(e) => e.to_string(),
                };
                println!("{:<16} {:?}  {}  {reach}", r.name, r.scope, r.url);
            }
        }
        "add" => {
            let (Some(url), Some(code)) = (args.get(1), args.get(2)) else { bail!("remote add URL CODE") };
            let me = Machine::load_or_create(&dir, None)?;
            let r = client::pair(url, code, &me)?;
            println!("paired with {} ({:?})", r.name, r.scope);
            remotes.put(r)?;
        }
        "forget" => {
            let r = remotes.forget(args.get(1).context("remote forget NAME")?)?;
            println!("forgot {}; `{CLI} machines revoke` on it ends its grant", r.name);
        }
        who => {
            let r = remotes.get(who)?;
            match args.get(1).map(String::as_str).unwrap_or("prs") {
                "prs" => match client::repos(&r) {
                    Err(e) => bail!("{} — {e}", r.name),
                    Ok(repos) => {
                        let name = &repos.machine.name;
                        for repo in &repos.repos {
                            println!("{name} · {}  ({})", repo.id, repo.checkout);
                            if let Some(e) = &repo.error {
                                println!("  could not be read: {e}");
                            }
                            if let Some(down) = &repo.host_down {
                                println!("  the host did not answer; from git alone: {down}");
                            }
                            for row in &repo.in_flight {
                                let pr = row.pr.map(|p| format!(" #{p}")).unwrap_or_default();
                                println!(
                                    "  {name} · {:<40} {:<10}{pr}  {}",
                                    row.branch, row.state, row.title
                                );
                            }
                            for l in &repo.local_prs {
                                println!(
                                    "  ◌ {name} · {} → {}  {} commits{}",
                                    l.branch,
                                    l.parent.as_deref().unwrap_or("?"),
                                    l.commits,
                                    if l.needs_restack { "  (needs restack)" } else { "" }
                                );
                            }
                        }
                    }
                },
                "push" => {
                    let branch = args.get(2).context("remote NAME push BRANCH [--repo ID]")?;
                    let repo = match flag(args, "--repo") {
                        Some(id) => id.to_string(),
                        None => {
                            let repos = client::repos(&r)?;
                            let holding: Vec<_> = repos
                                .repos
                                .iter()
                                .filter(|p| p.in_flight.iter().any(|row| &row.branch == branch))
                                .map(|p| p.id.clone())
                                .collect();
                            match &holding[..] {
                                [one] => one.clone(),
                                [] => bail!("{} has no repository with {branch}", r.name),
                                _ => bail!("{branch} is in {}; pick one with --repo", holding.join(", ")),
                            }
                        }
                    };
                    let p = client::push(&r, &repo, branch)?;
                    println!(
                        "{} · {}: {} (ran on {} in {})",
                        p.machine.name, p.repo, p.said, p.machine.name, p.checkout
                    );
                }
                other => bail!("unknown `remote {who} {other}`; try prs, push BRANCH [--repo ID]"),
            }
        }
    }
    Ok(())
}

pub fn sync_usage() -> Result<Vec<murdock_core::remote::usage::MachineUsage>> {
    let dir = dir()?;
    let repos: Vec<(String, PathBuf)> = Sessions::default()
        .repositories()
        .into_iter()
        .map(|o| (o.id, o.git.git_common_dir().to_path_buf()))
        .collect();
    let here = murdock_core::remote::usage::here(&dir, &repos)?;
    murdock_core::remote::usage::sync(&dir, here)
}

pub fn usage_machines(json: bool) -> Result<()> {
    let all = sync_usage()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&all)?);
        return Ok(());
    }
    let mut total = murdock_core::usage::Stats::default();
    for m in &all {
        let s = m.total();
        total.merge(&s);
        let Runs { ended: flows, unfinished: failed } = s.flows_total();
        let at = if m.here { "here".to_string() } else { crate::when::ago(&m.read_at) };
        println!(
            "{:<16} {} repos  {} days  {} merged  {flows} flows, {failed} not to the end  ({at})",
            m.name,
            m.repos.len(),
            s.days_used(),
            s.pull_requests_merged,
        );
        if let Some(e) = &m.error {
            println!("  not reached: {e}");
        }
    }
    let Runs { ended: flows, unfinished: failed } = total.flows_total();
    println!("all machines     {} days  {flows} flows, {failed} not to the end", total.days_used());
    for (flow, Runs { ended: n, unfinished: f }) in &total.flows {
        println!("  {flow:<15} {n} ({f} not to the end)");
    }
    Ok(())
}
