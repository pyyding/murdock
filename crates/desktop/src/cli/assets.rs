use super::packs::{flag, plain};
use super::{safe, workspace::git};
use crate::session::connect;
use anyhow::Context as _;
use anyhow::{Result, bail};
use murdock_core::{
    brand::CLI,
    cli,
    git::Git,
    stack::{Store, pr_of},
};

pub(super) fn asset_cmd(args: &[String]) -> Result<()> {
    use murdock_core::review::assets;
    const USAGE: &str = concat!(
        "usage: ",
        cli!(),
        " asset add FILE [--caption TEXT] [--describe] [--branch BRANCH]\n       ",
        cli!(),
        " asset list [BRANCH] | remove [--branch BRANCH] N|NAME | publish [BRANCH]"
    );
    let (_, git) = git()?;
    let flag = |name: &str| flag(args, name).map(str::to_string);
    let positional = plain(&args[1.min(args.len())..], &["--caption", "--branch"]);
    let branch = match flag("--branch").or_else(|| {
        (!matches!(args.first().map(String::as_str), Some("add" | "remove")))
            .then(|| positional.first().map(|b| b.to_string()))
            .flatten()
    }) {
        Some(b) => b,
        None => git.current_branch()?,
    };
    let publish = |git: &Git| -> Result<()> {
        let s = connect()?;
        match pr_of(git, s.forge.as_ref(), &branch)? {
            None => println!(
                "queued: {branch} is not on the host yet; `{CLI} push` sends it with the pull request"
            ),
            Some(pr) => {
                let done = assets::publish(git, s.forge.as_ref(), &branch, pr.id)?;
                for href in &done.sent {
                    println!("#{}: in the description: {href}", pr.id);
                }
                if let Some(why) = done.waiting {
                    println!("queued: {why}");
                }
            }
        }
        Ok(())
    };
    match args.first().map(String::as_str) {
        Some("add") => {
            let file = positional.first().with_context(|| USAGE.to_string())?;
            let describe = args.iter().any(|a| a == "--describe");
            let forge = if describe { Some(connect()?.forge) } else { None };
            if let Some(forge) = forge.filter(|f| !matches!(pr_of(&git, f.as_ref(), &branch), Ok(Some(_)))) {
                murdock_core::stack::refuse_open(&git, forge.as_ref(), &branch)?;
                let (a, line) = assets::attach_local(
                    &git,
                    &branch,
                    std::path::Path::new(file),
                    flag("--caption").as_deref(),
                )?;
                let parent = Store::load(&git)?.branches.get(&branch).map(|t| t.parent.clone());
                let parent = match parent {
                    Some(p) => p,
                    None => git.trunk()?,
                };
                let line = [line];
                safe::recorded(|rec| assets::attach_to_local(safe::kept(rec)?, &branch, &parent, &line))?;
                println!("{branch}: added {} as {}", a.name, a.file);
                println!("in the local PR's description; `{CLI} push` sends it up with the pull request");
                return Ok(());
            }
            let a = assets::add(
                &git,
                &branch,
                std::path::Path::new(file),
                flag("--caption").as_deref(),
                describe,
            )?;
            println!("{branch}: added {} as {}", a.name, a.file);
            if describe {
                publish(&git)?;
            } else if assets::description_media(std::path::Path::new(&a.file)).is_ok() {
                let n =
                    assets::list(&git, &branch)?.iter().rposition(|x| x.file == a.file).map_or(0, |i| i + 1);
                println!(
                    "to show it in the description where it belongs, put `![{}](asset:{n})` on a line of its own there",
                    a.caption.as_deref().unwrap_or(&a.name)
                );
            }
        }
        Some("remove") => {
            let which = positional.first().with_context(|| USAGE.to_string())?;
            let gone = assets::remove(&git, &branch, which)?;
            println!("{branch}: removed {} ({}); its file stays in the store", gone.name, gone.file);
        }
        Some("list") | None => {
            let all = assets::list(&git, &branch)?;
            if all.is_empty() {
                println!("{branch}: no assets");
            }
            let description =
                Store::load(&git).ok().and_then(|st| st.branches.get(&branch)?.description.clone());
            for (n, a) in all.iter().enumerate() {
                let kind = murdock_core::review::attachments::FileKind::of(&a.file)
                    .unwrap_or(murdock_core::review::attachments::FileKind::File)
                    .label();
                let used: Vec<String> =
                    assets::uses(&git, a, description.as_deref()).iter().map(|u| u.says()).collect();
                let state = match (&a.uploaded, used.is_empty()) {
                    (Some(h), _) if a.pr.is_none() => format!("uploaded, not in a description yet {h}"),
                    (_, true) => "not used".into(),
                    (_, false) => used.join(", "),
                };
                println!(
                    "{:>2}  {}  {kind}  {}  {}  {}{}",
                    n + 1,
                    a.added,
                    a.name,
                    assets::path(&git, a)
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|_| "(missing)".into()),
                    match assets::since(&git, &branch, a).warning() {
                        Some(w) => format!("{state}  ({w})"),
                        None => state,
                    },
                    a.caption.as_deref().map(|c| format!("  — {c}")).unwrap_or_default()
                );
            }
        }
        Some("publish") => publish(&git)?,
        _ => bail!("{USAGE}"),
    }
    Ok(())
}

/// The attachment as the host has it now, not a copy kept here.
fn fetch_attachment(
    forge: &dyn murdock_core::forge::Forge,
    conn: &murdock_core::config::Connection,
    pr: u64,
    name: &str,
) -> Result<std::path::PathBuf> {
    use murdock_core::artifact_files;
    let place = artifact_files::attached::place(name);
    if let Some(kept) = artifact_files::cached(&place) {
        std::fs::remove_file(kept)?;
    }
    murdock_core::forge::artifacts::page_file(forge, Some(conn), pr, &place, None)
}

/// What Settings › Artifacts says of `conn`, then what its program says, then what changes it.
fn files_say(
    conn: &murdock_core::config::Connection,
    goes: &murdock_core::artifact_files::goes::Goes,
    adapter: Option<murdock_core::artifact_files::Adapter>,
    from_env: bool,
) {
    use murdock_core::artifact_files::{browser, goes, setup};
    let id = conn.id();
    let on = goes::puts_in_downloads(conn, browser::linked().as_ref());
    println!("`{id}`: {}", goes.says());
    if on && goes.takes() {
        println!("{}", goes::WHO);
    }
    adapter.iter().for_each(adapter_says);
    if !setup::takes_one(conn, from_env) {
        return;
    }
    let arg = murdock_core::text::shell_arg(&id);
    println!("\nyour own place: `{CLI} artifact storage setup {arg}`");
    if goes::has_downloads(conn) {
        let turn = if on { "off" } else { "on" };
        println!("Downloads {turn}: `{CLI} artifact storage downloads {arg} {turn}`");
    }
}

fn adapter_says(a: &murdock_core::artifact_files::Adapter) {
    match a.hello() {
        Ok(h) => {
            println!("name     {}", h.name);
            println!("ops      {}", h.ops.join(" "));
            println!("serves   {}", if h.serves.is_empty() { "-".into() } else { h.serves.join(" ") });
            if !h.forges.is_empty() {
                println!("forges   {}", h.forges.join(" "));
            }
            if let Some(m) = h.max_bytes {
                println!("max      {m} bytes");
            }
            if h.can("whoami") {
                match a.whoami() {
                    Ok(i) => println!("acts as  {}", i.label()),
                    Err(e) => println!("acts as  ? ({e:#})"),
                }
                for site in a.blocked().unwrap_or_default() {
                    println!(
                        "blocked  {site}: files cannot be attached or read (`{CLI} artifact storage allow`)"
                    );
                }
            }
        }
        Err(e) => println!("not answering: {e:#}"),
    }
}

/// `artifact storage downloads CONNECTION on|off`: the tick of Settings › Artifacts.
fn turn_downloads(args: &[String]) -> Result<()> {
    use murdock_core::artifact_files::{browser, goes, setup};
    let (id, on) = match args {
        [id, turn] if turn == "on" => (id, true),
        [id, turn] if turn == "off" => (id, false),
        _ => bail!("usage: {CLI} artifact storage downloads CONNECTION on|off"),
    };
    let cfg = murdock_core::config::Config::load()?;
    let conn = setup::connection(&cfg, Some(id))?;
    if !goes::has_downloads(&conn) {
        bail!("`{id}` is on {}, which has no Downloads", conn.provider.label());
    }
    murdock_core::config::Config::write_downloads(&conn.id(), on)?;
    let cfg = murdock_core::config::Config::load()?;
    let conn = setup::connection(&cfg, Some(id))?;
    let repos = goes::repositories(&cfg, &conn);
    println!("`{id}`: {}", goes::look(&conn, browser::linked().as_ref(), &repos).says());
    if on {
        println!("{}", goes::WHO);
    }
    Ok(())
}

fn setup_storage(args: &[String]) -> Result<()> {
    use murdock_core::artifact_files::{browser, setup};
    safe::a_code_with_yes(args)?;
    let cfg = murdock_core::config::Config::load()?;
    let named: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let link = browser::linked();
    let change = match (args[0].as_str(), named.as_slice()) {
        ("setup", [] | [_]) => {
            let conn = setup::connection(&cfg, named.first().copied())?;
            let command = murdock_core::setup::command();
            print!("{}", setup::steps(&cfg, &conn, link.as_ref(), &command)?);
            return Ok(());
        }
        ("set", [id, run]) if !run.trim().is_empty() => {
            setup::set(&cfg, &setup::connection(&cfg, Some(id))?, link.as_ref(), run.trim())?
        }
        ("clear", [id]) => setup::clear(&cfg, &setup::connection(&cfg, Some(id))?, link.as_ref())?,
        _ => bail!(
            "usage: {CLI} artifact storage setup [CONNECTION] | set CONNECTION PROGRAM | clear CONNECTION"
        ),
    };
    let Some(change) = change else {
        println!("{}: nothing to change", named[0]);
        return Ok(());
    };
    let mut plan = safe::Plan::new();
    change.says.iter().for_each(|l| plan.say(l));
    let question = if args[0] == "set" { "Set it?" } else { "Take it away?" };
    if plan.ask(args, question)? {
        change.make()?;
        println!("\n{}", if args[0] == "set" { "Set." } else { "Taken away." });
    }
    Ok(())
}

/// What a file is put up for where no repository is named: the one here if it is read through `conn`,
/// else one picked for it, else none by name.
fn forge_on(
    cfg: &murdock_core::config::Config,
    conn: &murdock_core::config::Connection,
) -> Result<std::sync::Arc<dyn murdock_core::forge::Forge>> {
    use murdock_core::config::RepoRef;
    let reads = |r: &RepoRef| !r.is_local() && cfg.binding(r, None).is_ok_and(|c| c.id() == conn.id());
    let repo = murdock_core::session::current_repo()
        .into_iter()
        .chain(cfg.shown().map(|p| p.repo.clone()))
        .find(reads)
        .unwrap_or_else(|| RepoRef {
            provider: Some(conn.provider),
            workspace: conn.workspaces.first().cloned().unwrap_or_default(),
            repo: String::new(),
        });
    Ok(murdock_core::forge::registry::connect_with(conn, &repo)?)
}

pub(super) fn storage_cmd(args: &[String]) -> Result<()> {
    use murdock_core::{artifact_files, config::Config};
    if matches!(args.first().map(String::as_str), Some("setup" | "set" | "clear")) {
        return setup_storage(args);
    }
    if args.first().is_some_and(|a| a == "downloads") {
        return turn_downloads(&args[1..]);
    }
    let mut args = args.to_vec();
    let named = match args.iter().position(|a| a == "--connection") {
        Some(i) => {
            let name = args.get(i + 1).context("usage: --connection NAME")?.clone();
            args.drain(i..i + 2);
            Some(name)
        }
        None => None,
    };
    let here = if named.is_none() { Some(connect()?) } else { None };
    let cfg = Config::load()?;
    let conn = match &here {
        Some(s) => s.config.connection_of(&s.repo).map_err(|e| anyhow::anyhow!("{}", e.says(&s.repo)))?,
        None => artifact_files::setup::connection(&cfg, named.as_deref())?,
    };
    let adapter = artifact_files::for_connection(&conn);
    let forge = || here.as_ref().map(|s| s.forge.as_ref()).context("run this in the repository's folder");
    let any_forge = || here.as_ref().map_or_else(|| forge_on(&cfg, &conn), |s| Ok(s.forge.clone()));
    match args.first().map(String::as_str) {
        Some("status") | None => {
            let goes = match &here {
                Some(s) => {
                    s.forge.ask_where_files_go();
                    s.forge.files_go()
                }
                None => {
                    let repos = artifact_files::goes::repositories(&cfg, &conn);
                    artifact_files::goes::look(&conn, artifact_files::browser::linked().as_ref(), &repos)
                }
            };
            files_say(&conn, &goes, adapter, cfg.from_env(&conn));
        }
        Some("put") => {
            let file = args.get(1).context("usage: artifact storage put FILE")?;
            println!("{}", any_forge()?.upload_picture(std::path::Path::new(file))?);
        }
        Some("fetch") => {
            let url = args.get(1).context("usage: artifact storage fetch URL | NAME PR")?;
            if artifact_files::attached::is_name(url) {
                let pr = args.get(2).map(|n| n.trim_start_matches('#').parse());
                let pr = pr.context(
                    "an attachment is read from its pull request: artifact storage fetch NAME PR",
                )??;
                println!("{}", fetch_attachment(forge()?, &conn, pr, url)?.display());
                return Ok(());
            }
            let n = artifact_files::fetch_all(any_forge()?.as_ref(), &conn, [url.clone()]);
            let path = artifact_files::cached(url).context("it did not come")?;
            println!("{} ({} new)", path.display(), n);
        }
        Some("attachments") => {
            let pr = args.get(1).map(|n| n.trim_start_matches('#').parse::<u64>());
            let pr = pr.context("usage: artifact storage attachments PR")??;
            let all = forge()?.attached_files(pr)?;
            if all.is_empty() {
                println!("#{pr}: no attachments");
            }
            for f in all {
                let whose = match f.mine {
                    Some(true) => "yours",
                    Some(false) => "not yours",
                    None => "the host does not say whose",
                };
                println!("{}  ({whose})", f.name.as_deref().unwrap_or("(no name)"));
            }
        }
        Some("allow") => {
            let a = adapter.with_context(|| artifact_files::no_adapter(&conn))?;
            match a.blocked()?.is_empty() {
                true => println!("nothing to allow"),
                false => {
                    a.allow()?;
                    println!("a page is open where the adapter asks: press Allow there, then try again");
                }
            }
        }
        _ => bail!(
            "usage: {CLI} artifact storage [status] | put FILE | fetch URL | fetch NAME PR | attachments PR | allow | setup | set | clear | downloads"
        ),
    }
    Ok(())
}
