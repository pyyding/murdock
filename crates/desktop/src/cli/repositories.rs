use std::io::{BufRead as _, IsTerminal as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use murdock_core::brand::CLI;
use murdock_core::config::{self, Config, Connection, ProviderAuth, RepoRef, Unusable};
use murdock_core::forge::directory::{self, Asked, Meant, RepoSummary, whole};
use murdock_core::forge::registry::{self, ProviderInfo};
use murdock_core::forge::{ProviderKind, lately, probe::ProbeError};
use murdock_core::git::{Checkout, scan};
use murdock_core::secrets;
use murdock_core::session::offers::{self, Offer, Offers, Source};
use murdock_core::session::repositories::{self as here, Listed, Need, Place};
use murdock_core::text::{plural, shell_arg, shell_name};
use serde_json::{Value, json};

use super::Args;
use super::safe::{Misuse, typed};
use super::stack::print_json;

pub(super) fn repos_cmd(args: &Args) -> Result<()> {
    let json = args.on("--json");
    let id = args.val("--connection");
    match args.words()[..] {
        [] | ["list"] => list(json),
        ["search", ref words @ ..] => search(&words.join(" "), json),
        ["add", ref all @ ..] => add(all, id),
        ["hide" | "remove", name] => take_off(name),
        ["unhide", name] => put_back(name),
        [dir, ..] => under(dir, json),
    }
}

fn list(json: bool) -> Result<()> {
    let cfg = Config::load()?;
    let all = here::repositories(&cfg);
    if json {
        return print_json(&all.iter().map(|l| listed_json(l, &all)).collect::<Vec<_>>());
    }
    if all.is_empty() {
        println!("No repositories added.");
        match cfg.connections().is_empty() {
            true => {
                println!("{}, and `{CLI} repos add PATH` adds a clone with no account", connect_hint(None))
            }
            false => println!(
                "Find one with `{CLI} repos search NAME`, or add a clone with `{CLI} repos add PATH`"
            ),
        }
        return Ok(());
    }
    let wide = all.iter().map(|l| whole(&l.repo, names(&all)).chars().count()).max().unwrap_or(0);
    let mut hidden = false;
    for place in cfg.places() {
        let place = config::home_short(&place);
        println!(
            "clones in {place} join by themselves (`{CLI} repos hide {}` ends that)\n",
            shell_arg(&place)
        );
    }
    for l in &all {
        if l.place == Place::Hidden && !hidden {
            hidden = true;
            println!("\nhidden (`{CLI} repos unhide NAME` puts one back)");
        }
        let mut facts: Vec<String> = l.path.iter().map(|p| place_of(p, &l.checkouts)).collect();
        if l.place == Place::Found {
            facts.push(format!(
                "not added yet → {CLI} repos add {}",
                l.path.iter().map(|p| shell_arg(&p.display().to_string())).collect::<String>()
            ));
        }
        if l.place != Place::Hidden {
            facts.extend(l.needs.iter().map(|n| format!("{} → {}", says(n), run_for(n, &l.repo, &all))));
        }
        let host = l.repo.provider.map(|p| p.to_string()).unwrap_or_else(|| "?".into());
        let mut lead = format!("{:<wide$}  {host:<9}", whole(&l.repo, names(&all)));
        if facts.is_empty() {
            println!("{}", lead.trim_end());
        }
        for f in facts {
            println!("{lead}  {f}");
            lead = " ".repeat(wide + 11);
        }
    }
    Ok(())
}

fn place_of(path: &Path, checkouts: &[Checkout]) -> String {
    match checkouts.iter().filter(|c| c.path != path).count() {
        0 => path.display().to_string(),
        n => format!("{} + {n} other checkout{}", path.display(), plural(n)),
    }
}

fn names(all: &[Listed]) -> impl Iterator<Item = &RepoRef> + Clone {
    all.iter().map(|l| &l.repo)
}

fn says(need: &Need) -> String {
    match need {
        Need::Account(Some(kind)) => format!("no {} account", kind.label()),
        Need::Account(None) => "no account reads its host".into(),
        Need::WhichAccount(could) if let [one] = &could[..] => {
            format!("its clone's address does not say whether {one} reads it")
        }
        Need::WhichAccount(could) => format!("{} could each read it", could.join(" and ")),
        Need::Connection(id, Unusable::Gone) => format!("its connection “{id}” is not set up any more"),
        Need::Connection(id, Unusable::SignedOut) => format!("its connection “{id}” is signed out"),
        Need::Connection(id, Unusable::OtherHost) => format!("its connection “{id}” is on another host"),
        Need::Clone => "no clone".into(),
    }
}

fn run_for(need: &Need, repo: &RepoRef, all: &[Listed]) -> String {
    let name = whole(repo, names(all));
    match need {
        Need::Account(kind) => add_account(*kind),
        Need::WhichAccount(could) => {
            format!(
                "{CLI} repos add {name} --connection {}",
                could.first().map_or("CONNECTION".into(), |c| shell_name(c))
            )
        }
        Need::Connection(_, Unusable::OtherHost) => format!("{CLI} repos add {name} --connection CONNECTION"),
        Need::Connection(id, _) => {
            format!("{} --name {}", add_account(repo.provider), shell_name(id))
        }
        Need::Clone => format!("{CLI} clone {name}"),
    }
}

fn repo_json(repo: &RepoRef) -> serde_json::Map<String, Value> {
    let fields = json!({ "name": repo.full_name(), "provider": repo.provider, "repo": repo.repo,
        "workspace": (!repo.is_local()).then_some(&repo.workspace) });
    let Value::Object(fields) = fields else { unreachable!() };
    fields
}

fn listed_json(l: &Listed, all: &[Listed]) -> Value {
    let mut out = repo_json(&l.repo);
    let needs = l.needs.iter().map(|n| {
        let what = match n {
            Need::Account(_) => "account",
            Need::WhichAccount(_) | Need::Connection(..) => "connection",
            Need::Clone => "clone",
        };
        json!({ "what": what, "says": says(n), "run": run_for(n, &l.repo, all) })
    });
    let needs: Vec<Value> = needs.collect();
    out.insert("state".into(), json!(l.place));
    out.insert("connection".into(), json!(l.connection));
    out.insert("path".into(), json!(l.path));
    out.insert("checkouts".into(), json!(l.checkouts.iter().map(checkout_json).collect::<Vec<_>>()));
    out.insert("needs".into(), json!(needs));
    Value::Object(out)
}

fn checkout_json(c: &Checkout) -> Value {
    json!({ "path": c.path, "branch": c.branch, "worktree": c.worktree })
}

fn under(dir: &str, json: bool) -> Result<()> {
    let root = config::expand_home(Path::new(dir));
    if !root.is_dir() {
        bail!(Misuse(format!(
            "there is no folder {dir}, and no `{CLI} repos {dir}`\nnothing was run. `{CLI} repos --help` lists what there is"
        )));
    }
    let found = scan::scan(&root, 2);
    if json {
        let row = |c: &Checkout| {
            let (mut out, Value::Object(at)) = (repo_json(&c.repo), checkout_json(c)) else { unreachable!() };
            out.extend(at);
            Value::Object(out)
        };
        return print_json(&found.iter().map(row).collect::<Vec<_>>());
    }
    for c in &found {
        let kind = if c.worktree { "worktree" } else { "clone" };
        let branch = c.branch.as_deref().unwrap_or("(detached)");
        println!("{kind:<8} {:<28} {branch:<44} {}", c.repo.full_name(), c.path.display());
    }
    if found.is_empty() {
        println!("no clone or worktree under {}", root.display());
    }
    Ok(())
}

fn search(words: &str, json: bool) -> Result<()> {
    let cfg = Config::load()?;
    ensure!(!cfg.connections().is_empty(), "no account connected to search: {}", connect_hint(None));
    let found = directory::search(&cfg, words);
    for e in &found.errors {
        eprintln!("{e}");
    }
    let mut offers = Offers::default();
    if words.is_empty() {
        offers.add(Source::Lately, offers::worked_in(lately::lately(&cfg).repos));
    }
    offers.add(Source::Others, offers::listed(found.repos));
    let offers: Vec<&Offer> = offers.all().collect();
    let all = here::repositories(&cfg);
    let here = |r: &RepoRef| all.iter().find(|l| l.repo.same(r));
    if json {
        let row = |o: &&Offer| {
            let (mut out, at) = (repo_json(o.repo()), here(o.repo()));
            out.insert("connection".into(), json!(o.connection()));
            out.insert("connections".into(), json!(o.connections));
            out.insert("lately".into(), json!(o.lately.as_ref().map(crate::app::worked)));
            out.insert("state".into(), json!(at.map(|l| l.place)));
            out.insert("path".into(), json!(at.and_then(|l| l.path.as_ref())));
            Value::Object(out)
        };
        print_json(&offers.iter().map(row).collect::<Vec<_>>())?;
    } else {
        let names = || offers.iter().map(|o| o.repo());
        let wide = names().map(|r| whole(r, names()).chars().count()).max().unwrap_or(0);
        let through = |o: &Offer| o.connections.join(" or ");
        let said = |o: &Offer| o.lately.as_ref().map(crate::app::worked).unwrap_or_default();
        let say = offers.iter().map(|o| said(o).chars().count() + 2).filter(|n| *n > 2).max().unwrap_or(0);
        for o in &offers {
            let at = match here(o.repo()) {
                Some(Listed { path: Some(path), .. }) => path.display().to_string(),
                Some(_) => "added, no clone".into(),
                None => String::new(),
            };
            let row =
                format!("{:<wide$}  {:<12}  {:<say$}{at}", whole(o.repo(), names()), through(o), said(o));
            println!("{}", row.trim_end());
        }
        match offers.first() {
            Some(first) => println!("\n{CLI} clone {}", whole(first.repo(), names())),
            None if found.errors.is_empty() && words.is_empty() => println!("the hosts list no repositories"),
            None if found.errors.is_empty() => println!("no repository there has `{words}` in its name"),
            None => {}
        }
    }
    if found.more {
        eprintln!("there are more: write more of the name");
    }
    ensure!(!offers.is_empty() || found.errors.is_empty(), "no host answered the search");
    Ok(())
}

pub(super) fn connection<'a>(cfg: &Config, id: Option<&'a str>) -> Result<Option<&'a str>> {
    let Some(id) = id else { return Ok(None) };
    let all: Vec<String> = cfg.connections().iter().map(Connection::id).collect();
    match all.iter().any(|c| c == id) {
        true => Ok(Some(id)),
        false if all.is_empty() => bail!("no account is connected: {}", connect_hint(None)),
        false => bail!(Misuse(format!("no connection is called `{id}`: there is {}", all.join(", ")))),
    }
}

fn on_a_host(cfg: &Config, said: &str, asked: &Asked, id: Option<&str>) -> Result<(String, RepoSummary)> {
    ensure!(
        cfg.connections().iter().any(|c| asked.provider.is_none_or(|p| p == c.provider)),
        "no account reads it: {}",
        connect_hint(asked.provider)
    );
    let among = |of: &[RepoSummary]| {
        let line = |r: &RepoSummary| format!("\n  {}", whole(&r.repo, of.iter().map(|r| &r.repo)));
        of.iter().map(line).collect::<String>()
    };
    match directory::meant(cfg, asked, id) {
        Meant::One(id, r) => Ok((id, r)),
        Meant::Which(ids, r) => bail!(Misuse(format!(
            "{} each read {}\nnothing was changed. Say which is to: --connection {}",
            ids.join(" and "),
            r.repo.full_name(),
            shell_name(&ids[0])
        ))),
        Meant::Several { of, cut: false } => bail!(Misuse(format!(
            "`{said}` is more than one repository:{}\nnothing was changed. Write one of them whole",
            among(&of)
        ))),
        Meant::Several { of, cut: true } => bail!(Misuse(format!(
            "`{said}` may be more than one repository, and not every host said all it has. It found:{}\nnothing was changed. Write the one you mean whole",
            among(&of)
        ))),
        Meant::None { near, errors } => {
            let mut why = format!("no repository found for `{said}`");
            if !near.is_empty() {
                why += &format!(". These have it in their names:{}", among(&near));
            }
            for e in errors {
                why += &format!("\n{e}");
            }
            bail!(why)
        }
    }
}

fn one_here<'a>(all: &'a [Listed], said: &str) -> Result<Option<&'a Listed>> {
    let at = config::expand_home(Path::new(said));
    let at = at.canonicalize().ok();
    if let Some(l) =
        all.iter().find(|l| at.is_some() && l.path.as_ref().and_then(|p| p.canonicalize().ok()) == at)
    {
        return Ok(Some(l));
    }
    let Ok(asked) = Asked::parse(said) else { return Ok(None) };
    let could: Vec<&Listed> = all.iter().filter(|l| asked.is(&l.repo)).collect();
    match could.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        _ => {
            let line = |l: &&Listed| match &l.path {
                Some(path) if l.repo.is_local() => format!("\n  {}", path.display()),
                _ => format!("\n  {}", whole(&l.repo, names(all))),
            };
            bail!(Misuse(format!(
                "`{said}` is more than one repository:{}\nnothing was changed. Write one of them whole",
                could.iter().map(line).collect::<String>()
            )))
        }
    }
}

/// What a word given to `add` turns out to be.
enum Wanted {
    Checkout(PathBuf),
    /// A folder of clones.
    Place(PathBuf),
    There(Listed),
    /// Off the list, or found and not added yet.
    Back(Listed),
    /// To read from its host: the connection, and the repository.
    OnHost(String, RepoRef),
}

/// Every word is understood before anything is added.
fn add(all: &[&str], id: Option<&str>) -> Result<()> {
    let cfg = Config::load()?;
    let id = connection(&cfg, id)?;
    let known = here::repositories(&cfg);
    let mut wanted = Vec::new();
    for said in all {
        wanted.push(meant_by(&cfg, &known, said, id).with_context(|| match all.len() {
            1 => format!("`{said}` was not added"),
            _ => format!("nothing was added, because of `{said}`"),
        })?);
    }
    let on_host = wanted.iter().filter_map(|w| match w {
        Wanted::OnHost(id, repo) => Some((id.clone(), repo.clone())),
        _ => None,
    });
    let mut opened = crate::session::open_repositories(on_host.collect())?.into_iter();
    let (mut added, mut failed) = (Vec::new(), 0);
    for w in wanted {
        let (name, got) = match w {
            Wanted::There(l) => {
                println!("{} is added already", l.repo.full_name());
                continue;
            }
            Wanted::Checkout(path) => {
                let got = here::add_checkout(&path, id).and_then(|repo| tell_added(&repo).map(|()| repo));
                (path.display().to_string(), got)
            }
            Wanted::Place(path) => {
                match here::add_place(&path) {
                    Ok(got) => {
                        println!("clones in {} join the list by themselves", config::home_short(&path));
                        got.left_out().iter().for_each(|says| println!("  {says}"));
                        added.extend(got.repos);
                    }
                    Err(e) if all.len() == 1 => return Err(e),
                    Err(e) => {
                        failed += 1;
                        eprintln!("{} was not added: {e:#}", path.display());
                    }
                }
                continue;
            }
            Wanted::Back(l) => (l.repo.full_name(), back(&l).map(|()| l.repo)),
            Wanted::OnHost(_, repo) => {
                let got = opened.next().context("it was not opened")?;
                (repo.full_name(), got.and_then(|_| tell_added(&repo)).map(|()| repo))
            }
        };
        match got {
            Ok(repo) => added.push(repo),
            Err(e) if all.len() == 1 => return Err(e),
            Err(e) => {
                failed += 1;
                eprintln!("{name} was not added: {e:#}");
            }
        }
    }
    super::packs::after_adding(&added);
    ensure!(failed == 0, "{failed} of {} not added", all.len());
    Ok(())
}

fn meant_by(cfg: &Config, known: &[Listed], said: &str, id: Option<&str>) -> Result<Wanted> {
    let path = config::expand_home(Path::new(said));
    let clone = || scan::checkout_at(&path).is_some_and(|c| c.path == path);
    if said.starts_with(['.', '/', '~']) || (path.is_dir() && clone()) {
        if here::is_place(&path) {
            ensure!(
                id.is_none(),
                Misuse("a folder of clones takes no --connection: each clone says its own host".into())
            );
            return Ok(Wanted::Place(here::whole_path(&path)?));
        }
        murdock_core::git::Git::open(&path)?;
        return Ok(Wanted::Checkout(path));
    }
    let repo = match one_here(known, said)? {
        Some(l) if id.is_none() && l.place == Place::Added => return Ok(Wanted::There(l.clone())),
        Some(l) if id.is_none() => return Ok(Wanted::Back(l.clone())),
        Some(l) => Asked::parse(&whole(&l.repo, names(known)))?,
        None => Asked::parse(said).map_err(|e| Misuse(e.to_string()))?,
    };
    let (id, summary) = on_a_host(cfg, said, &repo, id)?;
    Ok(Wanted::OnHost(id, summary.repo))
}

fn tell_added(repo: &RepoRef) -> Result<()> {
    let all = here::repositories(&Config::load()?);
    let l = all.iter().find(|l| l.repo.same(repo)).context("it was added and is not on the list")?;
    let at = l.path.as_ref().map(|p| format!(" · {}", p.display())).unwrap_or_default();
    println!("added {}{at}", l.repo.full_name());
    for n in &l.needs {
        println!("  {} → {}", says(n), run_for(n, &l.repo, &all));
    }
    Ok(())
}

fn listed_as<'a>(all: &'a [Listed], said: &str) -> Result<&'a Listed> {
    one_here(all, said)?.with_context(|| format!("no repository here is `{said}`; `{CLI} repos` lists them"))
}

fn take_off(said: &str) -> Result<()> {
    let cfg = Config::load()?;
    let place = here::whole_path(Path::new(said)).ok().filter(|f| cfg.places().contains(f));
    let named = !said.starts_with(['.', '/', '~']) && one_here(&here::repositories(&cfg), said)?.is_some();
    if let Some(folder) = place.filter(|_| !named) {
        Config::write_place(&folder, false)?;
        println!("what is cloned in {said} from now on is not added; the repositories on the list stay");
        return Ok(());
    }
    let all = here::repositories(&cfg);
    let l = listed_as(&all, said)?;
    let name = whole(&l.repo, names(&all));
    match (l.place, &l.path) {
        (Place::Hidden, _) => {
            println!("{name} is off the list already");
            return Ok(());
        }
        (Place::Found, Some(path)) => drop(here::add_checkout(path, None)?),
        _ => {}
    }
    Config::hide_repo(&l.repo)?;
    match &l.path {
        Some(path) => println!("{name} is off the list; its folder stays: {}", path.display()),
        None => println!("{name} is off the list; `{CLI} repos add {name}` brings it back"),
    }
    Ok(())
}

fn put_back(said: &str) -> Result<()> {
    let all = here::repositories(&Config::load()?);
    let l = listed_as(&all, said)?;
    back(l)?;
    if l.place != Place::Added {
        super::packs::after_adding(std::slice::from_ref(&l.repo));
    }
    Ok(())
}

fn back(l: &Listed) -> Result<()> {
    match (l.place, &l.path) {
        (Place::Added, _) => println!("{} is on the list already", l.repo.full_name()),
        (Place::Found, Some(path)) => return tell_added(&here::add_checkout(path, None)?),
        _ => {
            Config::show_repo(&l.repo)?;
            println!("{} is on the list again", l.repo.full_name());
        }
    }
    Ok(())
}

pub(super) fn clone_cmd(args: &Args) -> Result<()> {
    let (said, id) = (args.need(0)?, args.val("--connection"));
    let into =
        args.word(1).map(|dir| std::path::absolute(config::expand_home(Path::new(dir)))).transpose()?;
    let cfg = Config::load()?;
    let id = connection(&cfg, id)?;
    let asked = Asked::parse(said).map_err(|e| Misuse(e.to_string()))?;
    let all = here::repositories(&cfg);
    let asked = match one_here(&all, said)? {
        Some(l) if l.repo.is_local() => bail!("{} is a repository of this computer", l.repo.full_name()),
        Some(l) => match &l.path {
            Some(path) => return cloned_already(&l.repo, path, into.as_deref(), id),
            None => Asked::parse(&whole(&l.repo, names(&all)))?,
        },
        None => asked,
    };
    let (id, summary) = on_a_host(&cfg, said, &asked, id)?;
    let conn = cfg.connection(&id).context("the connection is gone")?;
    if let Some(path) = here::cloned_at(&cfg, &summary.repo, &conn) {
        return cloned_already(&summary.repo, &path, into.as_deref(), Some(&id));
    }
    let beside = || cfg.folder_for(&summary.repo).map(|folder| folder.join(&summary.repo.repo));
    let dest = match into.or_else(beside) {
        Some(dest) => dest,
        None => bail!(Misuse(format!(
            "say where to: {CLI} clone {said} DIR\nnothing was cloned. The next one of {} goes beside it",
            summary.repo.workspace
        ))),
    };
    eprintln!("cloning {} into {}…", summary.repo.full_name(), dest.display());
    let dest = directory::clone_into(&conn, &summary, dest)?;
    println!("{} cloned into {}", summary.repo.full_name(), dest.display());
    super::packs::after_adding(&[summary.repo]);
    Ok(())
}

fn cloned_already(repo: &RepoRef, path: &Path, into: Option<&Path>, id: Option<&str>) -> Result<()> {
    let name = repo.full_name();
    if let Some(into) = into
        && into.canonicalize().ok() != path.canonicalize().ok()
    {
        bail!(
            "{name} is cloned already, in {}. `git worktree add` makes a second folder of it",
            path.display()
        );
    }
    here::add_checkout(path, id)?;
    println!("{name} is cloned already, in {}", path.display());
    super::packs::after_adding(std::slice::from_ref(repo));
    Ok(())
}

fn add_account(kind: Option<ProviderKind>) -> String {
    format!("{CLI} auth add {}", kind.map_or("HOST".to_string(), |k| k.to_string()))
}

pub(super) fn connect_hint(kind: Option<ProviderKind>) -> String {
    format!("`{}` connects one, as Settings in the app does", add_account(kind))
}

pub(super) fn renew_hint(conn: &Connection) -> String {
    format!("`{CLI} auth add {}`", named(conn))
}

fn named(conn: &Connection) -> String {
    match &conn.name {
        Some(name) => format!("{} --name {}", conn.provider, shell_name(name)),
        None => conn.provider.to_string(),
    }
}

pub(super) fn auth_add(args: &Args) -> Result<()> {
    let [name, email, file] = ["--name", "--email", "--token-file"].map(|f| args.val(f));
    let workspaces: Vec<String> = args.vals("--workspace").map(String::from).collect();
    let kind = ProviderKind::ALL.into_iter().find(|k| args.word(0) == Some(&*k.to_string()));
    let kind = kind.ok_or_else(|| {
        Misuse(format!(
            "usage: {CLI} auth add github|bitbucket|gitlab\n`{CLI} auth add --help` says the rest"
        ))
    })?;
    let (info, cfg) = (registry::info(kind), Config::load()?);
    let mut conn = account(&cfg, kind, name)?;
    let had_token = conn.auth.has_token();
    for w in &workspaces {
        if !conn.workspaces.iter().any(|had| had.eq_ignore_ascii_case(w)) {
            conn.workspaces.push(w.clone());
        }
    }
    if let Some(email) = email {
        conn.auth.email = Some(email.to_string());
    }
    let at_terminal = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let only_settings = had_token && file.is_none() && (email.is_some() || !workspaces.is_empty());
    let token = match file {
        _ if only_settings => None,
        Some("-") => Some(std::io::read_to_string(std::io::stdin()).context("reading the token from stdin")?),
        Some(path) => {
            let path = config::expand_home(Path::new(path));
            Some(std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?)
        }
        None if at_terminal => None,
        None => bail!(Misuse(format!(
            "a token is needed, and nobody is at a terminal to type it.\n{}\nPut it in a file and run this again with --token-file FILE",
            token_page(info)
        ))),
    };
    if info.needs_email && conn.auth.email.as_deref().is_none_or(str::is_empty) {
        if !at_terminal {
            bail!(Misuse(format!(
                "{} signs in with the account's email too: add --email ADDRESS",
                info.label
            )));
        }
        conn.auth.email = Some(typed(&format!("{} account email: ", info.label))?);
    }
    let token = match token {
        None if only_settings => None,
        None => {
            eprintln!("{}", token_page(info));
            Some(typed_unseen("Token: ")?)
        }
        given => given,
    };
    if let Some(token) = token {
        let token = token.trim();
        ensure!(!token.is_empty(), "there is no token in it: nothing was changed");
        conn.auth.token = Some(token.to_string());
    }
    let saved = Config::connection_ids()?.contains(&conn.id()).then(|| conn.id());
    let connected =
        here::connect_account(&conn, saved.as_deref(), crate::session::current_repo()).map_err(|e| {
            let detail = e.detail().map(|d| format!("\n{d}")).unwrap_or_default();
            let page = match e {
                ProbeError::Unanswered { .. } => String::new(),
                _ => format!("\n{}", token_page(info)),
            };
            anyhow::anyhow!("{e}: nothing was saved{detail}{page}")
        })?;
    let who = &connected.identity;
    println!("{}: signed in to {} as {}", connected.connection.id(), info.label, who.name);
    println!("  token       in {}", secrets::store());
    match (&who.workspaces[..], &who.workspaces_note) {
        ([], Some(why)) if conn.workspaces.is_empty() => println!(
            "  workspaces  this token cannot list them ({why}): name one with `{CLI} auth add {} --workspace NAME`",
            named(&conn)
        ),
        ([], _) if conn.workspaces.is_empty() => {}
        (seen, _) => {
            let mut all = conn.workspaces.clone();
            all.extend(seen.iter().filter(|s| !conn.workspaces.contains(s)).cloned());
            println!("  workspaces  {}", all.join(", "));
        }
    }
    if let Some(tracker) = &connected.tracker {
        println!("  tasks       {tracker}");
    }
    if !had_token {
        println!("\n`{CLI} repos search NAME` finds a repository, `{CLI} clone NAME` gets it");
    }
    Ok(())
}

fn account(cfg: &Config, kind: ProviderKind, name: Option<&str>) -> Result<Connection> {
    if name.is_some_and(|n| n.trim().is_empty()) {
        bail!(Misuse("--name needs a name".to_string()));
    }
    let id = name.map_or(kind.to_string(), str::to_string);
    let all: Vec<Connection> = cfg.connections().into_iter().chain(cfg.connections.iter().cloned()).collect();
    if let Some(had) = all.iter().find(|c| c.id() == id) {
        if had.provider != kind {
            bail!(Misuse(format!(
                "{id} is a {} account: give this one another --name",
                had.provider.label()
            )));
        }
        return Ok(had.clone());
    }
    if let Some(had) = all.iter().find(|c| c.provider == kind).filter(|_| name.is_none()) {
        bail!(Misuse(format!(
            "there is a {} account here, {}. For a new token: {}. For a second account, give it another --name",
            kind.label(),
            had.id(),
            renew_hint(had)
        )));
    }
    Ok(Connection {
        name: name.map(str::to_string),
        provider: kind,
        auth: ProviderAuth::default(),
        workspaces: Vec::new(),
        tracker: None,
        artifacts: None,
        downloads: None,
    })
}

fn token_page(info: &ProviderInfo) -> String {
    let mut out = format!("Make a token at {}\n{}", info.token_url, info.token_steps());
    if let Some(note) = info.scope_note() {
        out += &format!("\n{note}");
    }
    if info.kind == ProviderKind::GitLab {
        out += &format!("\n{}", info.scope_search());
    }
    out
}

#[cfg(unix)]
fn typed_unseen(prompt: &str) -> Result<String> {
    struct Shown(libc::termios);
    impl Drop for Shown {
        fn drop(&mut self) {
            unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.0) };
            eprintln!();
        }
    }
    const CTRL_C: u8 = 3;
    let mut was = std::mem::MaybeUninit::<libc::termios>::uninit();
    ensure!(unsafe { libc::tcgetattr(0, was.as_mut_ptr()) } == 0, "this terminal cannot hide what is typed");
    let was = unsafe { was.assume_init() };
    let mut unseen = was;
    // Ctrl-C comes as a character that ends the line, or it would leave the terminal unseen.
    unseen.c_lflag &= !(libc::ECHO | libc::ISIG);
    unseen.c_cc[libc::VEOL] = CTRL_C;
    let shown = Shown(was);
    ensure!(
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &unseen) } == 0,
        "this terminal cannot hide what is typed"
    );
    eprint!("{prompt}");
    // One read is one line of a terminal; reading on to a newline would wait for one after Ctrl-C.
    let line = std::io::stdin().lock().fill_buf().map(<[u8]>::to_vec);
    drop(shown);
    let line = String::from_utf8(line?).context("that is not text")?;
    ensure!(!line.as_bytes().contains(&CTRL_C), "stopped: nothing was changed");
    Ok(line.trim().to_string())
}

#[cfg(not(unix))]
fn typed_unseen(_: &str) -> Result<String> {
    bail!("this terminal cannot hide what is typed: use --token-file FILE")
}
