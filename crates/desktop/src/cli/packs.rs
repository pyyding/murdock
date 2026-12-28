use super::safe::{self, Misuse, Plan};
use crate::settings::exact_click;
use anyhow::{Context, Result, bail, ensure};
use murdock_core::brand::NAME;
use murdock_core::cli;
use murdock_core::config::{Config, RepoRef};
use murdock_core::intel::exact;
use murdock_core::intel::lang::{self, Lang};
use murdock_core::intel::listed::Latest;
use murdock_core::intel::pack::{self, Origin};
use murdock_core::intel::pack_source::{self as source, Ask, Fetched};
use murdock_core::intel::ready::{self, Look, Pace, Ready, Shelf, State, Told, Wanted};
use murdock_core::intel::taught;
use murdock_core::text::plural;
use std::path::Path;

const USAGE: &str = concat!(
    "usage: ",
    cli!(),
    " packs [list] | status [--json] | fetch [--json] | add NAME|URL [--rev TAG] [--ext a,b] [--name N] [--wasm NAME] [--expect SHA256] [--yes] | \
     install DIR [--yes] | remove NAME[@VERSION] | use NAME VERSION|--default | \
     pin NAME VERSION|--none | update [NAME] [--yes] | retry NAME | sign DIR --number N --key FILE | allow | forget | \
     teach NAME [--json] | try NAME [--in DIR] [--tree FILE] [--json]"
);

pub(crate) fn flag<'a>(args: &'a [String], f: &str) -> Option<&'a str> {
    args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// The words that are no flag, nor the value of one in `valued`.
pub(super) fn plain<'a>(args: &'a [String], valued: &[&str]) -> Vec<&'a str> {
    let mut words = args.iter().map(String::as_str);
    let mut out = Vec::new();
    while let Some(word) = words.next() {
        if valued.contains(&word) {
            words.next();
        } else if !word.starts_with("--") {
            out.push(word);
        }
    }
    out
}

fn yes(args: &[String]) -> bool {
    args.iter().any(|a| a == "--yes")
}

fn project() -> Option<std::path::PathBuf> {
    let here = std::env::current_dir().ok()?;
    murdock_core::git::Git::open(&here).ok().map(|g| g.root().to_path_buf())
}

pub(super) fn packs_cmd(args: &[String], dir: &Path) -> Result<()> {
    match args.first().map(String::as_str) {
        None | Some("list") => list(dir),
        Some("status") => {
            let wanted = Wanted::of(&Config::load()?);
            say(&ready::read(&wanted, &shelf()?), args)
        }
        Some("fetch") => {
            ensure!(
                ready::may_download(),
                "this run is made up, so nothing is downloaded: name a server in {}",
                source::HOST_ENV
            );
            let wanted = Wanted { auto: true, ..Wanted::of(&Config::load()?) };
            let after = fetch(&wanted, Pace::Now)?;
            say(&after, args)?;
            ensure!(after.complete(), "not everything came");
            Ok(())
        }
        Some("add") => {
            let what = args.get(1).filter(|a| !a.starts_with("--")).context(USAGE)?;
            let ask = Ask {
                what: what.clone(),
                rev: flag(args, "--rev").map(str::to_string),
                extensions: flag(args, "--ext")
                    .map(|e| e.split(',').map(|x| x.trim().trim_start_matches('.').to_string()).collect())
                    .unwrap_or_default(),
                name: flag(args, "--name").map(str::to_string),
                wasm: flag(args, "--wasm").map(str::to_string),
            };
            murdock_core::trace::Flow::run("packs-add", what, || {
                if let Some(version) = source::from_app(&ask, dir)? {
                    println!("{what} {version} is in the app and reads its files: nothing was fetched");
                    return Ok(());
                }
                let fetched = source::fetch(&ask, &source::http_get)?;
                let mut said = Plan::new();
                show(&mut said, &fetched, source::known(what).is_some() && ask.rev.is_none());
                trust(said, &fetched, args, dir)
            })
        }
        Some("install") => {
            let from = args.get(1).context(USAGE)?;
            let from = Path::new(from);
            murdock_core::trace::Flow::run("packs-install", from.display(), || {
                let found = pack::read_dir(from, Origin::Installed(from.to_path_buf()))?;
                found.validate().with_context(|| format!("{} does not load", found.manifest.name))?;
                let fetched = Fetched { pack: found, known: false, at: from.display().to_string() };
                let mut said = Plan::new();
                show(&mut said, &fetched, false);
                trust(said, &fetched, args, dir)
            })
        }
        Some("remove") => {
            let spec = args.get(1).context(USAGE)?;
            let name = spec.strip_suffix("@taught").unwrap_or(spec);
            let languages = taught::folder().filter(|all| taught::is_taught(name, all, dir));
            if let Some(languages) = languages {
                murdock_core::trace::Flow::run("packs-remove", spec, || {
                    taught::remove(name, &languages, dir)
                })?;
                // Named for a language that a pack reads, which is what is meant to go.
                match Lang::named(name).filter(|lang| !lang.pack().is_taught()) {
                    Some(_) => println!("removed your own tool for {name}"),
                    None => println!("removed {name}, which was taught here"),
                }
                let folder = languages.join(name);
                println!(
                    "what you wrote stays in {}; `{} packs try {name}` takes it up again",
                    folder.display(),
                    cli!()
                );
                let is_installed = Lang::every()
                    .iter()
                    .any(|lang| lang.name() == name && matches!(lang.pack().origin, Origin::Installed(_)));
                if is_installed && pack::remove(name, dir).is_ok() {
                    println!("removed the pack {name}");
                }
                return Ok(());
            }
            let removed = murdock_core::trace::Flow::run("packs-remove", spec, || pack::remove(spec, dir))?;
            println!("removed {}", removed.join(", "));
            let (name, _) = pack::split_key(spec)?;
            if pack::is_inside(name) {
                lang::reload();
                match Lang::named(name).map(|lang| lang.pack()) {
                    Some(p) => println!("{name} {} reads its files now", p.manifest.version),
                    None => println!("its files are plain until `{} packs add {name}`", cli!()),
                }
            }
            Ok(())
        }
        Some("use") => {
            let name = args.get(1).context(USAGE)?;
            let version = args.get(2).context(USAGE)?;
            if version == "--default" {
                pack::set_use(name, None, dir)?;
                println!("{name}: the newest installed version (or the bundled one) reads it");
                return Ok(());
            }
            if Lang::version(name, version).is_none() {
                bail!(
                    "{name} {version} is not on this machine; `{} packs add {name} --rev TAG` first",
                    cli!()
                );
            }
            pack::set_use(name, Some(version), dir)?;
            println!("{name} {version} reads {name} files wherever a project does not pin another");
            Ok(())
        }
        Some("pin") => {
            let name = args.get(1).context(USAGE)?;
            let version = args.get(2).context(USAGE)?;
            let root = project().context("run this inside a checkout: a pin is the project's")?;
            let version = (version != "--none").then_some(version.as_str());
            lang::set_pin(&root, name, version)?;
            match version {
                Some(v) => {
                    println!("{}: {name} = {v}", lang::pins_file(&root).display());
                    if Lang::version(name, v).is_none() {
                        println!(
                            "this machine does not have {name} {v} yet: `{} packs add {name} --rev TAG`",
                            cli!()
                        );
                    }
                }
                None => println!("{}: {name} no longer pinned", lang::pins_file(&root).display()),
            }
            Ok(())
        }
        Some("update") => update(args, dir),
        Some("retry") => {
            let name = args.get(1).context(USAGE)?;
            match pack::retry(name, dir)? {
                0 => println!("{name} was not put away as hung"),
                n => println!("{name}: {n} hung version{} will be read again", plural(n)),
            }
            Ok(())
        }
        Some("sign") => {
            let dir = args.get(1).filter(|a| !a.starts_with("--")).context(USAGE)?;
            let number = flag(args, "--number").context(USAGE)?.parse().context("--number is a number")?;
            let key = flag(args, "--key").context(USAGE)?;
            let seed = std::fs::read_to_string(key).with_context(|| key.to_string())?;
            let latest = Latest::write(Path::new(dir), number, &seed)?;
            println!("{dir}/latest.toml names list {} ({})", latest.number, &latest.sha256[..12]);
            Ok(())
        }
        Some("teach") => super::teach::teach(args, project().as_deref()),
        Some("try") => super::teach::attempt(args, dir),
        Some("allow") => allow(args),
        Some("forget") => forget(args),
        Some(other) => bail!("unknown `packs {other}`; {USAGE}"),
    }
}

/// The checkout here, and the repository it is of: a yes is for one.
fn here(args: &[String]) -> Result<(std::path::PathBuf, exact::Repository)> {
    if let Some(more) = args.get(1).filter(|a| !a.starts_with('-')) {
        bail!(Misuse(format!("a yes is for all tools of a repository, so `{more}` is not needed")));
    }
    let root = project().context("run this inside a checkout: a yes is for one repository")?;
    let repository = exact::repository_of(&root).context("this is no repository")?;
    Ok((root, repository))
}

/// A person's yes to the languages' own tools in this repository. Only the code of what was printed is one: whoever
/// types a bare `--yes` was not told what may run.
fn allow(args: &[String]) -> Result<()> {
    let (root, repository) = here(args)?;
    let name = repository.name();
    let mine = exact::mine_in(&root);
    if exact::may_listed(&root) && mine.iter().all(|(_, may)| *may) {
        let already = format!("{} is on in {name} already", exact_click());
        if safe::must_ask() {
            bail!(Misuse(already));
        }
        println!("{already}");
        return bring(&root);
    }
    let mut said = Plan::new();
    let all = exact::repositories_at(&root);
    let names: Vec<String> = all.iter().map(exact::Repository::name).collect();
    said.say(format!("{}, for {}", exact_click(), murdock_core::text::some(&names, usize::MAX)));
    for one in &all {
        said.say(format!("clone    {}", one.clone.display()));
        if let Some(origin) = &one.origin {
            said.say(format!("from     {}", murdock_core::text::without_secrets(origin)));
        }
    }
    said.say(exact::asks("A language’s own tool says exactly where a name is declared.", &names[1..], None));
    let mine: Vec<exact::Mine> = mine.into_iter().map(|(mine, _)| mine).collect();
    for one in &mine {
        said.say(format!(
            "For {} it is from your own settings: you or your agent wrote that, and {NAME} did not check it. Your yes is for \
             all of this:",
            ready::written(&one.language),
        ));
        for (what, is) in one.says() {
            said.say(format!("  {what} {is}"));
        }
        said.say(format!("  as written now: {}", &one.row[..12]));
    }
    if !said.ask_by_code(args, "Use them here?")? {
        return Ok(());
    }
    exact::allow_mine(&root, &names[1..], &mine)?;
    println!("{} is on in {name}", exact_click());
    bring(&root)
}

fn bring(root: &Path) -> Result<()> {
    if !ready::may_download() {
        println!("this run is made up, so nothing is fetched");
        return Ok(());
    }
    let after = fetch(&Wanted { yeses: exact::repositories_at(root), ..Wanted::default() }, Pace::Now)?;
    let failed = after.tools.iter().filter_map(|tool| match &tool.state {
        State::Failed { why, .. } => Some(format!("{}’s: {why}", tool.title)),
        _ => None,
    });
    let failed: Vec<String> = failed.collect();
    for tool in &after.tools {
        if let State::Lacks { why } = &tool.state {
            println!("{why}");
        }
    }
    ensure!(failed.is_empty(), "not all came: {} → {} packs fetch", failed.join(", "), cli!());
    Ok(())
}

fn forget(args: &[String]) -> Result<()> {
    let (_, repository) = here(args)?;
    let name = repository.name();
    exact::take_back(&repository)?;
    println!("{} is off in {name}, and the window does not ask about it there", exact_click());
    Ok(())
}

fn shelf() -> Result<Shelf> {
    Shelf::here().context("no config directory to install packs into")
}

fn fetch(wanted: &Wanted, pace: Pace) -> Result<Ready> {
    let shelf = shelf()?;
    ready::catch_up(wanted, &shelf, &ready::Online, pace, &|told| match told {
        Told::Fetching(name) => eprintln!("fetching {name}…"),
        Told::Tool { title, now: State::Fetching } => eprintln!("fetching {title}’s own tool…"),
        Told::Listed => eprintln!("the list of languages is a newer one now"),
        Told::Tool { .. } | Told::Landed(_) | Told::Failed { .. } | Told::Looked(_) => {}
    });
    Ok(ready::read(wanted, &shelf))
}

/// What the repositories just added are written in, fetched as the window would. They are added either way.
pub(super) fn after_adding(repos: &[RepoRef]) {
    let wanted = Config::load().map(|cfg| Wanted::of(&cfg));
    let Ok(mut wanted) = wanted else { return };
    wanted.repositories.retain(|r| repos.iter().any(|repo| r.name == repo.full_name()));
    if repos.is_empty() || !wanted.auto || !ready::may_download() {
        return;
    }
    match fetch(&wanted, Pace::WhenDue) {
        Ok(after) => {
            for l in after.languages {
                if let State::Failed { why, .. } = l.state {
                    println!("  {} stays plain for now: {why} → {} packs fetch", l.name, cli!());
                }
            }
        }
        Err(e) => println!("  the languages were not looked for: {e:#}"),
    }
}

fn say(ready: &Ready, args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "--json") {
        return super::stack::print_json(ready);
    }
    let of = |files: usize, repositories: &[String]| {
        let place = match repositories {
            [] => "an open change".to_string(),
            [first, second, third, rest @ ..] if !rest.is_empty() => {
                format!("{first}, {second}, {third} and {} more", rest.len())
            }
            all => all.join(", "),
        };
        format!("{files} file{} in {place}", plural(files))
    };
    let known = || ready.repositories.iter().filter_map(|r| Some((r.repository.as_str(), r.says.as_ref()?)));
    let wide = known().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
    for (name, says) in known() {
        println!("{name:<wide$}  {says}");
    }
    if wide > 0 {
        println!();
    }
    if let Some(ready::TheList { number, state }) = &ready.list {
        let has = match number {
            0 => "none here yet".to_string(),
            n => format!("number {n}"),
        };
        match state {
            State::Failed { why, .. } => println!("{:<10} the list of languages, {has}: {why}", "failed"),
            State::Fetching => println!("{:<10} the list of languages, {has}", "fetching"),
            _ => {
                println!("{:<10} the list of languages, {has}", if *number > 0 { "here" } else { "missing" })
            }
        }
    }
    for l in &ready.languages {
        let (state, more) = match &l.state {
            State::Here => ("here", String::new()),
            State::Fetching => ("fetching", String::new()),
            State::Missing if ready.auto => ("missing", format!(" → {} packs fetch", cli!())),
            State::Missing => ("missing", format!(" → {} packs add {}", cli!(), l.name)),
            State::KeptOut { why } => ("kept out", format!("\n{:<23}{why}", "")),
            State::Lacks { why } => ("missing", format!("\n{:<23}{why}", "")),
            State::Failed { why, .. } => ("failed", format!("\n{:<23}{why} → {} packs fetch", "", cli!())),
        };
        println!("{state:<10} {:<12} {}{more}", l.name, of(l.files, &l.repositories));
    }
    for tool in &ready.tools {
        let why = |why: &str| format!("\n{:<23}{why}", "");
        let fetch = format!(" → {} packs fetch", cli!());
        let (state, more) = match &tool.state {
            State::Here => ("here", tool.trouble.as_deref().map(why).unwrap_or_default()),
            State::Fetching => ("fetching", String::new()),
            State::Lacks { why } => ("off", format!("\n{:<23}{why}", "")),
            State::Missing | State::KeptOut { .. } => ("missing", fetch),
            State::Failed { why: said, .. } => ("failed", why(said) + &fetch),
        };
        let what = format!("{} {}, which says where a name is declared:", tool.title, tool.version);
        println!("{state:<10} {what} {}{more}", of(tool.files, &tool.repositories));
    }
    for repository in &ready.elsewhere {
        let (name, at) = (repository.name(), repository.folder().display());
        println!(
            "{:<10} {} has your yes for {name}, which no repository above shows: {at}",
            "yes",
            exact_click()
        );
    }
    for p in &ready.without {
        println!("{:<10} {:<12} {}", "no parser", p.name, of(p.files, &p.repositories));
    }
    for r in &ready.repositories {
        match &r.look {
            Look::Known { .. } => {}
            Look::Looking => {
                println!("{:<10} {}: not looked at yet → {} packs fetch", "not known", r.repository, cli!())
            }
            Look::Unknown { why, .. } => {
                println!("{:<10} {}: {why} → {} packs fetch", "not known", r.repository, cli!())
            }
        }
    }
    for p in &ready.pins {
        println!(
            "{:<10} {:<12} {} asks for {} → {} packs add {} --rev TAG",
            "missing",
            p.language,
            p.repository,
            p.version,
            cli!(),
            p.language
        );
    }
    if ready.repositories.is_empty() {
        println!("no repository is picked: `{} repos add NAME|PATH`", cli!());
    }
    Ok(())
}

fn show(said: &mut Plan, fetched: &Fetched, pinned: bool) {
    let found = &fetched.pack;
    let m = &found.manifest;
    said.say(format!("pack     {} {}", m.name, m.version));
    let claims: Vec<String> = m.extensions.iter().map(|e| lang::shown(e)).collect();
    let nothing = || "no file by its name: it is read inside others".to_string();
    said.say(format!("claims   {}", if claims.is_empty() { nothing() } else { claims.join(" ") }));
    if let Some(git) = m.source.get("git") {
        said.say(format!("from     {git} at {}", fetched.at));
    }
    said.say(format!(
        "reads    colours{}",
        if found.tags.is_some() { " and declarations" } else { ", no declarations (no tags.scm)" }
    ));
    said.say(format!("sha256   {}", found.digest));
    if m.source.contains_key("git") {
        said.say(format!(
            "source   {}",
            if pinned {
                "known: every file matched the catalog's pin"
            } else if fetched.known {
                "known repository, at a release the catalog does not pin"
            } else {
                "UNKNOWN: not in Murdock's catalog; read the repository before you trust it"
            }
        ));
    }
    if let Some(other) = Lang::named(&m.name).filter(|o| o.pack().digest != found.digest) {
        let o = other.pack();
        said.say(format!(
            "replaces {} {} as the version read (it stays installed: `packs use`)",
            o.manifest.name, o.manifest.version
        ));
    }
}

fn trust(mut said: Plan, fetched: &Fetched, args: &[String], dir: &Path) -> Result<()> {
    let found = &fetched.pack;
    found.validate().with_context(|| format!("{} does not load", found.manifest.name))?;
    if let Some(want) = flag(args, "--expect")
        && want != found.digest
    {
        bail!("the pack hashes to {} now, not the {want} expected; nothing was installed", found.digest);
    }
    if !yes(args) {
        said.say("\nThe parser is WebAssembly and runs sandboxed; it can still mis-parse.");
        if flag(args, "--expect").is_none() {
            said.say(format!("--expect {} trusts exactly these bytes", found.digest));
        }
    }
    if !said.ask(args, "Trust and install it?")? {
        return Ok(());
    }
    pack::install(found, dir)?;
    println!("installed {} into {}", found.key(), dir.join(found.key()).display());
    Ok(())
}

fn list(dir: &Path) -> Result<()> {
    let all = Lang::all();
    let root = project();
    let pins = root.as_deref().map(lang::project_pins);
    for lang in Lang::every() {
        let p = lang.pack();
        let m = &p.manifest;
        let active = all.contains(&lang);
        let pinned = pins.as_ref().and_then(|p| p.uses.get(&m.name)).is_some_and(|v| v == &m.version);
        let state = if p.is_hung() {
            "HUNG".to_string()
        } else {
            match p.origin {
                // Tried before a release. To load them all takes long.
                Origin::Bundled => "in the app".to_string(),
                _ => p.validate().map_or_else(|e| format!("NOT LOADED: {e:#}"), |()| "ok".to_string()),
            }
        };
        let mark = match (active, pinned) {
            (_, true) => "pinned here",
            (true, false) => "read",
            (false, false) => "installed, not read",
        };
        println!(
            "{:<12} {:<10} {:<8} {:<20} highlights{} {:<14} {}",
            m.name,
            m.version,
            &p.digest[..8],
            mark,
            if p.highlights.is_empty() && p.words.is_none() { " ✗" } else { " ✓" },
            if lang.declares() { "declarations ✓" } else { "declarations —" },
            state
        );
        println!(
            "             {}  ·  {}{}",
            m.extensions.iter().map(|e| lang::shown(e)).collect::<Vec<_>>().join(" "),
            if p.is_taught() { "taught on this computer".to_string() } else { p.origin.label() },
            if m.indexed { "  ·  indexed" } else { "" }
        );
    }
    for (what, why) in pack::refused() {
        println!("{what:<12} NOT LOADED: {why}");
    }
    for row in taught::folder().map(|all| taught::all(&all, dir)).unwrap_or_default() {
        match row.stands {
            taught::Stands::Read => {}
            taught::Stands::Other { why } => {
                println!("{:<12} read as it was when it passed. Its files changed since: {why}", row.name)
            }
            taught::Stands::NotRead { why } => println!("{:<12} NOT READ: {why}", row.name),
        }
        let Some(taught::Tool { runs, why }) = row.tool else { continue };
        if let Some(runs) = runs {
            println!(
                "{:<12} its own tool, by you: {runs}. It runs where you said yes: `{} packs allow`",
                row.name,
                cli!()
            );
        }
        if let Some(why) = why {
            println!("{:<12} ITS TOOL IS NOT USED as it is written now: {why}", row.name);
        }
    }
    if let Some(root) = &root {
        for unmet in lang::unmet_pins(root) {
            println!(
                "{:<12} {:<10} pinned by {} and not on this machine: `{} packs add {} --rev TAG`",
                unmet.name,
                unmet.version,
                lang::pins_file(root).display(),
                cli!(),
                unmet.name
            );
        }
    }
    let more: Vec<String> = source::catalog()
        .iter()
        .filter(|e| Lang::named(&e.name).is_none())
        .map(|e| format!("{} {}", e.name, e.version()))
        .collect();
    if !more.is_empty() {
        println!("\nin the catalog, not added: {} (`{} packs add NAME`)", more.join(", "), cli!());
    }
    let listed = source::every().filter(|e| e.listed.is_some() && Lang::named(&e.name).is_none()).count();
    if listed > 0 {
        println!(
            "\nand {listed} more in the list of languages, each fetched where a repository has files in it"
        );
    }
    println!("installed packs live in {} (trusted.toml)", dir.display());
    Ok(())
}

fn update(args: &[String], dir: &Path) -> Result<()> {
    let only = args.get(1).filter(|a| !a.starts_with("--")).map(String::as_str);
    let installed: Vec<(String, String, Option<String>)> = Lang::all()
        .into_iter()
        .map(|l| l.pack())
        .filter(|p| matches!(p.origin, Origin::Installed(_)))
        .filter(|p| only.is_none_or(|n| n == p.manifest.name))
        .map(|p| (p.manifest.name.clone(), p.manifest.version.clone(), p.manifest.source.get("git").cloned()))
        .collect();
    if installed.is_empty() {
        println!("no installed pack{} to update", only.map(|n| format!(" named {n}")).unwrap_or_default());
        return Ok(());
    }
    let (said, found, unasked) = newer(&installed, &source::http_get)?;
    if found.is_empty() {
        return nothing_newer(unasked);
    }
    if !said.ask(args, "Trust and install them?")? {
        return Ok(());
    }
    for (update, fetched) in found {
        murdock_core::trace::Flow::run("packs-update", &update.name, || pack::install(&fetched.pack, dir))?;
        println!("installed {}; {} {} stays installed", fetched.pack.key(), update.name, update.from);
    }
    Ok(())
}

fn nothing_newer(unasked: usize) -> Result<()> {
    ensure!(
        unasked == 0,
        "whether {unasked} installed pack{} is the newest there is, is not known",
        plural(unasked)
    );
    println!("every installed pack is the newest there is");
    Ok(())
}

/// What is newer, and of how many packs it could not be asked.
type Newer = (Plan, Vec<(source::Update, Fetched)>, usize);

fn newer(installed: &[(String, String, Option<String>)], get: source::Get) -> Result<Newer> {
    let (mut said, mut found, mut unasked) = (Plan::new(), Vec::new(), 0);
    for update in source::updates(installed, get) {
        let update = match update {
            Ok(u) => u,
            Err(e) => {
                said.aside(format!("{e:#}"));
                unasked += 1;
                continue;
            }
        };
        said.say(format!("{}  {} → {}", update.name, update.from, update.to));
        let fetched = source::fetch(&update.ask, get)?;
        show(&mut said, &fetched, update.ask.rev.is_none());
        found.push((update, fetched));
    }
    Ok((said, found, unasked))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_bytes_under_the_same_release_are_another_plan() {
        let code = |tag: &str, colours: &str| {
            let get = |url: &str| -> Result<Option<Vec<u8>>> {
                let says = match url {
                    u if u.contains("/releases/") && u.contains("api.") => format!(
                        r#"{{"tag_name":"{tag}","assets":[{{"name":"tree-sitter-x.wasm","browser_download_url":"u"}}]}}"#
                    ),
                    u if u.contains("/commits/") => format!(r#"{{"sha":"{}"}}"#, "a".repeat(40)),
                    u if u.ends_with(".wasm") => "wasm".to_string(),
                    u if u.ends_with("tree-sitter.json") => {
                        r#"{"grammars":[{"name":"x","file-types":["x"]}]}"#.to_string()
                    }
                    u if u.ends_with("highlights.scm") => colours.to_string(),
                    _ => return Ok(None),
                };
                Ok(Some(says.into_bytes()))
            };
            let had =
                [("x".to_string(), "0.1.0".to_string(), Some("https://github.com/o/tree-sitter-x".into()))];
            let (said, found, _) = newer(&had, &get).unwrap();
            assert_eq!(found.len(), 1);
            said.code("")
        };
        assert_eq!(code("v0.2.0", "(a) @b"), code("v0.2.0", "(a) @b"));
        assert_ne!(code("v0.2.0", "(a) @b"), code("v0.2.0", "(a) @c"));
        assert_ne!(code("v0.2.0", "(a) @b"), code("v0.3.0", "(a) @b"));
    }

    #[test]
    fn a_pack_that_could_not_be_asked_about_is_not_the_newest() {
        let had =
            [("x".to_string(), "0.1.0".to_string(), Some("https://github.com/o/tree-sitter-x".to_string()))];
        let away = |_: &str| -> Result<Option<Vec<u8>>> { bail!("no network") };
        let old = |_: &str| Ok(Some(br#"{"tag_name":"v0.1.0","assets":[]}"#.to_vec()));
        for (get, is_known) in [(&away as source::Get, false), (&old, true)] {
            let (_, found, unasked) = newer(&had, get).unwrap();
            assert!(found.is_empty());
            assert_eq!(nothing_newer(unasked).is_ok(), is_known);
        }
    }
}
