use crate::session::connect;
use anyhow::Context as _;
use anyhow::{Result, bail};
use murdock_core::brand::CLI;
use murdock_core::stack::Store;
use murdock_core::usage::Runs;
use std::path::Path;

pub(super) fn open_cmd(args: &[String]) -> Result<()> {
    let first = args.first().map(String::as_str).unwrap_or(".");
    let url = if let Some(link) = murdock_core::link::pasted(first) {
        link.into_owned()
    } else if first.starts_with(murdock_core::brand::WEB_LINK.trim_end_matches('#')) {
        bail!("{first} is no link to a pull request: part of it may be missing");
    } else if first == super::change::TRUNK {
        let here = absolute(".")?;
        let git = murdock_core::git::Git::open(&here)?;
        let file = args.get(1).map(|path| in_checkout(git.root(), &here, path)).transpose()?.flatten();
        murdock_core::link::trunk_url(git.root(), file.as_deref())
    } else if let Some(link) = named(args).then(|| super::link::link_of(first)).flatten() {
        link?
    } else {
        let (path, line) = match first.rsplit_once(':').map(|(p, l)| (p, l.parse::<u32>())) {
            Some((path, Ok(line))) => (path, Some(line)),
            _ => (first, None),
        };
        murdock_core::link::diff_url(&absolute(path)?, args.get(1).map(String::as_str), line)
    };
    #[cfg(target_os = "macos")]
    if !crate::send_url(&url) {
        let status = std::process::Command::new("open")
            .arg(&url)
            .status()
            .context("running `open` to hand the link to macOS")?;
        if !status.success() {
            bail!("macOS has no app for {url}; install the bundle with scripts/bundle.sh");
        }
    }
    #[cfg(target_os = "linux")]
    open_linux(&url)?;
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    bail!("{CLI} open is not supported on this platform");
    println!("{url}");
    Ok(())
}

/// Whether `open` was given one word that is no path here.
fn named(args: &[String]) -> bool {
    matches!(args, [word] if absolute(word).is_ok_and(|path| !path.exists()))
}

#[cfg(target_os = "linux")]
fn open_linux(url: &str) -> Result<()> {
    use murdock_core::brand::LINK;
    if crate::send_url(url) {
        return Ok(());
    }
    // Both ways below start the window in the person's own session, with its home and its screen.
    if murdock_core::brand::made_up() {
        bail!("no window of this made-up run is up to take {url}: start one with `just up`");
    }
    let mut launch = std::process::Command::new("systemd-run");
    launch.args([
        "--user",
        "--quiet",
        "--collect",
        "--same-dir",
        &format!("--unit={}", murdock_core::brand::temp_name(&format!("link-{}", std::process::id()))),
    ]);
    for key in [
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "XDG_RUNTIME_DIR", // no folder: handed on.
        "DBUS_SESSION_BUS_ADDRESS",
        crate::instance::ENV,
        murdock_core::forge::registry::FORGE_ENV,
    ] {
        if let Ok(value) = std::env::var(key) {
            launch.arg(format!("--setenv={key}={value}"));
        }
    }
    if let Some(exe) = murdock_core::brand::program()
        && launch.arg(exe).arg(url).status().is_ok_and(|status| status.success())
    {
        return Ok(());
    }
    let status = std::process::Command::new("gio").arg("open").arg(url).status().with_context(|| {
        format!("opening the link through the Linux desktop; run scripts/restart.sh to register {LINK}")
    })?;
    if !status.success() {
        bail!("the Linux desktop could not open {url}; run scripts/restart.sh to register {LINK}");
    }
    Ok(())
}

/// `path` as it is said in the folder `here`, from the top of its checkout. It need not be there: trunk may have it. None
/// is the top itself.
fn in_checkout(root: &Path, here: &Path, path: &str) -> Result<Option<String>> {
    use std::path::Component;
    let mut at = std::path::PathBuf::new();
    for part in here.join(murdock_core::config::expand_home(Path::new(path))).components() {
        match part {
            Component::ParentDir => drop(at.pop()),
            Component::CurDir => {}
            part => at.push(part),
        }
    }
    let Ok(inside) = at.strip_prefix(root) else { bail!("{path} is not in {}", root.display()) };
    let parts: Vec<_> = inside.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    Ok(Some(parts.join("/")).filter(|path| !path.is_empty()))
}

fn absolute(path: &str) -> Result<std::path::PathBuf> {
    let given = murdock_core::config::expand_home(std::path::Path::new(path));
    if let Ok(real) = std::fs::canonicalize(&given) {
        return Ok(real);
    }
    if given.is_absolute() {
        return Ok(given);
    }
    let here = std::env::current_dir().context("reading the working directory")?;
    let root = std::fs::canonicalize(&here).unwrap_or(here);
    Ok(root.join(given))
}

pub(super) fn live(git: &murdock_core::git::Git) -> Vec<String> {
    git.current_branch().into_iter().collect()
}

pub(super) fn git() -> Result<(crate::session::Session, murdock_core::git::Git)> {
    let s = connect()?;
    let git = s.git.clone().context("this command needs to run inside a git repository")?;
    Ok((s, git))
}

pub(super) fn history(args: &[String]) -> Result<()> {
    let (_, git) = git()?;
    let limit = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(|n| n.parse())
        .transpose()
        .context("history takes a number")?
        .unwrap_or(30);
    let log = Store::history(&git, limit)?;
    if args.iter().any(|a| a == "--json") {
        let rows: Vec<_> =
            log.iter().map(|(at, what)| serde_json::json!({ "at": at, "what": what })).collect();
        return super::stack::print_json(&rows);
    }
    if log.is_empty() {
        println!("no stack history yet");
    }
    for (date, message) in log {
        println!("{date}  {message}");
    }
    Ok(())
}

pub(super) fn usage_cmd(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "--machines") {
        return crate::remote_cli::usage_machines(args.iter().any(|a| a == "--json"));
    }
    let (_, git) = git()?;
    let stats = murdock_core::usage::Stats::gather([git.git_common_dir()]);
    if args.iter().any(|a| a == "--json") {
        println!("{}", serde_json::to_string_pretty(&stats)?);
        return Ok(());
    }
    let Runs { ended: flows, unfinished: failed } = stats.flows_total();
    println!("days used         {}", stats.days_used());
    println!("stacks merged     {}", stats.stacks_merged);
    println!("PRs merged        {}", stats.pull_requests_merged);
    println!("flows             {flows}, {failed} not to the end");
    for (flow, Runs { ended: n, unfinished: f }) in &stats.flows {
        println!("  {flow:<15} {n} ({f} not to the end)");
    }
    Ok(())
}

pub(super) fn auth_cmd(args: &[String]) -> Result<()> {
    use murdock_core::config::Config;
    use murdock_core::forge::access::{self, Missing, Status};
    use murdock_core::forge::registry;
    if args.first().map(String::as_str) == Some("add") {
        return super::repositories::auth_add(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("forget") {
        let id = args.get(1).context("usage: auth forget CONNECTION")?;
        let had = access::forget(id);
        println!(
            "{id}: {}",
            if had { "forgot what its token may do; the host is asked again" } else { "nothing kept" }
        );
        return Ok(());
    }
    let json = args.iter().any(|a| a == "--json");
    let only = args.iter().find(|a| !a.starts_with("--"));
    let cfg = Config::load()?;
    let here = std::env::current_dir()
        .ok()
        .and_then(|d| murdock_core::git::Git::open(&d).ok())
        .and_then(|g| g.repository().ok())
        .and_then(|r| Some((cfg.connection_of(&r).ok()?.id(), r.full_name())));
    let mut out = Vec::new();
    let connections = cfg.connections();
    if !connections.is_empty() {
        super::repositories::connection(&cfg, only.map(String::as_str))?;
    }
    for conn in connections.iter().filter(|c| only.is_none_or(|o| *o == c.id())) {
        let (id, kind) = (conn.id(), conn.provider);
        let info = registry::info(kind);
        let known = access::of(&id);
        let repo = here.as_ref().filter(|(of, _)| *of == id).map(|(_, r)| r.as_str());
        let rows = access::matrix(kind, &id, repo);
        if json {
            out.push(serde_json::json!({
                "connection": id,
                "provider": kind,
                "directory": conn.root(),
                "token_page": info.token_url,
                "scopes": known.scopes,
                "roles": known.roles,
                "actions": rows.iter().map(|(a, st)| {
                    let refused_in = match st {
                        Status::Missing(Missing::Refused(r)) => r.repo.as_deref(),
                        _ => None,
                    };
                    let (state, why, fix) = match st {
                        Status::Granted => ("granted", None, None),
                        Status::Untried => ("untried", None, None),
                        Status::Missing(m) => ("missing", Some(access::why(kind, *a, m)), Some(access::fix(kind, *a, m))),
                    };
                    serde_json::json!({"action": a, "label": a.label(), "needs": a.scope(kind),
                        "role": a.need().role, "state": state, "why": why, "add": fix,
                        "refused_in": refused_in})
                }).collect::<Vec<_>>(),
            }));
            continue;
        }
        println!("{id} · {kind}");
        match conn.root() {
            Some(root) => println!("  directory  {}", root.display()),
            None => println!("  directory  none, so `{CLI} clone NAME DIR` says where to"),
        }
        match &known.scopes {
            Some(s) => println!("  scopes   {} (as the host said)", s.join(", ")),
            None if matches!(
                kind,
                murdock_core::forge::ProviderKind::GitHub | murdock_core::forge::ProviderKind::GitLab
            ) =>
            {
                println!(
                    "  scopes   {} does not say; an action is known once it has been tried",
                    kind.label()
                )
            }
            None => println!("  scopes   not said by the host yet"),
        }
        for (repo, role) in &known.roles {
            println!("  role     {} on {repo}", role.label());
        }
        let mut missing = 0;
        for (a, st) in &rows {
            let (mark, tail) = match st {
                Status::Granted => ("✓", String::new()),
                Status::Untried => ("·", "not tried yet".to_string()),
                Status::Missing(m) => {
                    missing += 1;
                    ("✗", format!("{} — add {}", access::why(kind, *a, m), access::fix(kind, *a, m)))
                }
            };
            println!("  {mark} {:<28} {:<40} {tail}", a.label(), a.scope(kind));
        }
        if missing > 0 {
            println!("  token page  {}", info.token_url);
        }
        println!();
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else if connections.is_empty() {
        println!("no account connected: {}", super::repositories::connect_hint(None));
    }
    Ok(())
}

pub(super) fn secrets_cmd(args: &[String]) -> Result<()> {
    use murdock_core::config::{self, Config};
    use murdock_core::secrets;
    if let Some(other) = args.first().map(String::as_str).filter(|a| *a != "status") {
        bail!("unknown `secrets {other}`; try `secrets [status]`");
    }
    let path = config::default_path().with_context(murdock_core::brand::no_home)?;
    let raw = match std::fs::read_to_string(&path) {
        Ok(text) => Config::parse(&text).with_context(|| format!("parsing {}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    println!("store  {}", secrets::store());
    let loaded = Config::load()?;
    if let Some(why) = secrets::refused() {
        println!("refused  {why}");
    }
    for conn in &raw.connections {
        let id = conn.id();
        let live = loaded.connection(&id);
        let kept = if live.is_some() { secrets::store().to_string() } else { "missing".to_string() };
        println!("{id:<14} token    {kept}");
        if let Some(t) = live.as_ref().and_then(|c| c.tracker.as_ref()) {
            let from = match t.token.as_deref().is_some_and(|t| !t.is_empty()) {
                true => secrets::store().to_string(),
                false => "the connection's own".to_string(),
            };
            println!("{id:<14} tracker  {from}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_said_from_the_folder_it_is_typed_in() {
        let of = |here: &str, path: &str| in_checkout(Path::new("/w/shop"), Path::new(here), path);
        let said = |here: &str, path: &str| of(here, path).unwrap();
        for path in ["src/a.rs:12", "./src/a.rs:12", "src//b/../a.rs:12", "/w/shop/src/a.rs:12"] {
            assert_eq!(said("/w/shop", path).as_deref(), Some("src/a.rs:12"), "{path}");
        }
        assert_eq!(said("/w/shop/src", "a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(said("/w/shop/src", "../docs/").as_deref(), Some("docs"));
        assert_eq!(said("/w/shop/src", ".."), None);
        assert!(of("/w/shop", "../other/a.rs").is_err());
    }
}
