use anyhow::{Context as _, Result, bail};
use murdock_core::brand::{CLI, NAME};
use murdock_core::git::journal::{self, Recording};
use murdock_core::stack::hop::Step;

mod artifacts;
mod assets;
mod browser;
mod change;
mod doctor;
mod feedback;
mod help;
mod host;
mod link;
mod packs;
mod repositories;
pub(crate) mod safe;
pub(crate) mod setup;
mod spec;
mod stack;
mod t3;
mod tags;
mod teach;
#[cfg(test)]
mod tests;
mod update;
mod workspace;

pub(crate) use change::{ChangeAt, change_of, wants};
pub(crate) use packs::flag;

use assets::asset_cmd;
use browser::browser_cmd;
use change::{browse_cmd, check_cmd, diff, highlight_cmd};
use doctor::doctor_cmd;
use help::{complete_cmd, completions_cmd, help_cmd};
use host::{builds, comments, issues, members, pr_cmd, prs, threads_cmd};
use packs::packs_cmd;
use repositories::{clone_cmd, repos_cmd};
use stack::{
    branches, clean_up_cmd, create_cmd, decline, delete_cmd, fold_cmd, land_cmd, local_cmd, merge_cmd,
    pull_cmd, rename_cmd, restack_cmd, stack_cmd, status, step_cmd, submit, sync_cmd, track_cmd, untrack_cmd,
};
use t3::t3_cmd;
use workspace::{auth_cmd, history, open_cmd, secrets_cmd, usage_cmd};

enum Writes {
    Never,
    Always(&'static str),
    /// By what follows the pull request: a form of it that only prints writes nothing.
    Pr,
    Unless(&'static str),
    /// `artifact`, whose `storage` writes the settings.
    Artifact,
    On(&'static str, &'static [&'static str]),
}

impl Writes {
    fn of(&self, args: &[String]) -> Option<&'static str> {
        let sub = args.first().map(String::as_str);
        match *self {
            Writes::Never => None,
            Writes::Always(what) => Some(what),
            Writes::Pr => {
                let prints = match args.get(1..).unwrap_or_default() {
                    [] => sub != Some("new"),
                    [one] => matches!(
                        one.as_str(),
                        "show" | "--json" | "checks" | "commits" | "title" | "description" | "reviewers"
                    ),
                    [reads, ..] => matches!(reads.as_str(), "show" | "commits"),
                };
                (!prints).then_some("pr")
            }
            Writes::Unless(what) => {
                (!matches!(sub, None | Some("list" | "show" | "--json" | "--print"))).then_some(what)
            }
            Writes::Artifact => match (sub, args.get(1).map(String::as_str)) {
                (Some("storage"), Some("set" | "clear" | "downloads")) => Some("config"),
                (Some("add" | "remove"), _) => Some("artifacts"),
                _ => None,
            },
            Writes::On(what, subs) => sub.filter(|s| subs.contains(s)).map(|_| what),
        }
    }
}

struct Command {
    name: &'static str,
    run: Run,
    writes: Writes,
}

enum Run {
    Plain(fn(&[String]) -> Result<()>),
    /// Given the checkout it runs in, where it runs in one, as what is written down (`journal::recorded`).
    Moves(fn(Option<&Recording>, &[String]) -> Result<()>),
}

fn first(args: &[String]) -> Option<&str> {
    args.first().map(String::as_str)
}

const fn cmd(name: &'static str, run: fn(&[String]) -> Result<()>, writes: Writes) -> Command {
    Command { name, run: Run::Plain(run), writes }
}

const fn moves(
    name: &'static str,
    run: fn(Option<&Recording>, &[String]) -> Result<()>,
    writes: Writes,
) -> Command {
    Command { name, run: Run::Moves(run), writes }
}

const STACK: Writes = Writes::Always("stack");

static COMMANDS: &[Command] = &[
    cmd("refresh", refresh, Writes::Never),
    cmd("version", version, Writes::Never),
    cmd("update", update::update_cmd, Writes::Never),
    cmd("feedback", feedback::feedback_cmd, Writes::Never),
    cmd("help", help_cmd, Writes::Never),
    cmd("prs", prs, Writes::Never),
    cmd("tags", tags::tags_cmd, Writes::Never),
    cmd("diff", diff, Writes::Never),
    cmd("highlight", highlight_cmd, Writes::Never),
    cmd("browse", browse_cmd, Writes::Never),
    cmd("intel", crate::intel::run, Writes::Never),
    cmd("frameworks", crate::intel::frameworks, Writes::Never),
    cmd("reach", crate::reach::run, Writes::Never),
    cmd(
        "packs",
        packs,
        Writes::On("packs", &["add", "fetch", "install", "remove", "use", "pin", "update", "retry", "try"]),
    ),
    cmd("check", check_cmd, Writes::Never),
    cmd("comments", comments, Writes::Never),
    cmd("threads", threads_cmd, Writes::On("pr", &["reply"])),
    cmd("t3", t3_cmd, Writes::Never),
    cmd("builds", builds, Writes::Never),
    cmd("issues", issues, Writes::Never),
    cmd("members", members, Writes::On("config", &["default"])),
    moves("push", submit, STACK),
    cmd("pr", pr_cmd, Writes::Pr),
    cmd("browser", browser_cmd, Writes::Never),
    cmd("asset", asset_cmd, Writes::Unless("assets")),
    cmd("artifact", artifacts::artifact_cmd, Writes::Artifact),
    moves("decline", decline, STACK),
    cmd("status", status, Writes::Never),
    cmd("branches", branches, Writes::Never),
    moves("track", track_cmd, STACK),
    moves("untrack", untrack_cmd, STACK),
    cmd("stack", stack_cmd, Writes::Never),
    cmd("local", local_cmd, Writes::Never),
    moves("create", create_cmd, STACK),
    moves("up", |rec, a| step_cmd(Step::Up, rec, a), STACK),
    moves("down", |rec, a| step_cmd(Step::Down, rec, a), STACK),
    moves("top", |rec, a| step_cmd(Step::Top, rec, a), STACK),
    moves("bottom", |rec, a| step_cmd(Step::Bottom, rec, a), STACK),
    moves("pull", pull_cmd, STACK),
    moves("delete", delete_cmd, STACK),
    moves("rename", rename_cmd, STACK),
    cmd("undo", safe::undo_cmd, STACK),
    cmd("doctor", doctor_cmd, Writes::Never),
    cmd("completions", completions_cmd, Writes::Never),
    cmd("lab", lab, Writes::Never),
    moves("restack", restack_cmd, STACK),
    moves("fold", fold_cmd, STACK),
    cmd("sync", sync_cmd, STACK),
    moves("merge", merge_cmd, STACK),
    moves("land", land_cmd, STACK),
    moves("clean-up", clean_up_cmd, STACK),
    cmd("history", history, Writes::Never),
    cmd("usage", usage_cmd, Writes::Never),
    cmd("theme", theme_cmd, Writes::On("theme", &["set", "clear"])),
    cmd("auth", auth_cmd, Writes::On("config", &["add", "forget"])),
    cmd("secrets", secrets_cmd, Writes::Never),
    cmd("repos", repos_cmd, Writes::On("config", &["add", "hide", "remove", "show"])),
    cmd("clone", clone_cmd, Writes::Always("config")),
    cmd("open", open_cmd, Writes::Never),
    cmd("link", link::link_cmd, Writes::Never),
    cmd("rules", setup::rules_cmd, Writes::Never),
    cmd("setup", setup::setup_cmd, Writes::On("config", &["apply", "clear", "share", "unshare"])),
    cmd("serve", crate::remote_cli::serve, Writes::Never),
    cmd("machines", crate::remote_cli::machines, Writes::Never),
    cmd("remote", crate::remote_cli::remote, Writes::Never),
];

pub fn run(name: &str, args: &[String]) -> Result<()> {
    if name == "complete" {
        return complete_cmd(args);
    }
    let Some(spec) = spec::find(name) else { bail!(safe::Misuse(help::unknown(name))) };
    let path = spec.path(args);
    if spec.name() != "help" && spec::wants_help(path[path.len() - 1], args) {
        print!("{}", help::page(&path));
        return Ok(());
    }
    let args = spec::checked(&path, args).map_err(safe::Misuse)?;
    let (args, codes) = spec::codes_of(path[path.len() - 1], args);
    let args = &args;
    let command = COMMANDS.iter().find(|c| c.name == spec.name()).context("a command with nothing to run")?;
    let _ = journal::SAYS.set(|said| eprintln!("{said}"));
    if !matches!(command.name, "undo" | "serve" | "lab") {
        safe::name_cut_off();
    }
    let out = safe::given(codes, || match command.run {
        Run::Plain(run) => run(args),
        Run::Moves(run) => safe::moving(looks(command.name, args), |rec| run(rec, args)),
    });
    if out.is_ok()
        && !looks(command.name, args)
        && let Some(what) = command.writes.of(args)
    {
        tell_app(what, std::env::current_dir().ok().as_deref());
    }
    out
}

/// Whether a command that moves branches only looks, as it was typed.
fn looks(name: &str, args: &[String]) -> bool {
    args.iter().any(|a| a == "--dry-run" || a == "--explain")
        || (name == "merge" && first(args) == Some("setup"))
}

fn lab(_: &[String]) -> Result<()> {
    crate::run_lab();
    Ok(())
}

fn refresh(args: &[String]) -> Result<()> {
    let what = first(args).unwrap_or("all");
    #[cfg(unix)]
    if crate::send_url(&murdock_core::link::sync_url(what)) {
        println!("{NAME} reads {what} again");
        return Ok(());
    }
    println!("no {NAME} window is running here");
    Ok(())
}

fn theme_cmd(args: &[String]) -> Result<()> {
    use crate::theme::{self, user};
    use murdock_core::config::Config;
    let dir = user::dir().context("no config directory for theme files")?;
    let current =
        Config::load().ok().and_then(|c| c.ui.theme).unwrap_or_else(|| theme::THEMES[0].id.to_string());
    let there = |id: &str| {
        user::reload();
        theme::all().any(|t| t.id == id)
    };
    match first(args) {
        None | Some("show" | "list") => {
            match there(&current) {
                true => println!("theme  {current}"),
                false => {
                    println!("theme  {current}, which is not there: Paper, or GitHub Dark on a dark system")
                }
            }
            println!("files  {}", dir.display());
            for t in theme::THEMES.iter() {
                println!("  {} {:<16} built-in  {}", if t.id == current { "*" } else { " " }, t.id, t.name);
            }
            user::with_entries(|entries| {
                for e in entries {
                    let mark = if e.id == current { "*" } else { " " };
                    match &e.theme {
                        Ok(n) => println!(
                            "  {mark} {:<16} file      {}  ({})",
                            e.id,
                            n.name,
                            n.file.unwrap_or_default()
                        ),
                        Err(why) => println!("  {mark} {:<16} BROKEN    {why}", e.id),
                    }
                }
            });
            Ok(())
        }
        Some("set") => {
            let id = args.get(1).context("usage: theme set ID")?;
            if !there(id) {
                bail!("no theme `{id}`: `{CLI} theme` lists them");
            }
            let path = Config::write_theme(id)?;
            println!("theme {id} (in {})", path.display());
            Ok(())
        }
        Some("clear") => {
            Config::write_theme(theme::THEMES[0].id)?;
            println!("theme {}", theme::THEMES[0].id);
            Ok(())
        }
        Some("new") => {
            let id = args.get(1).context("usage: theme new ID [--dark|--light]")?;
            user::may_be_named(id)?;
            let dark = !args.iter().any(|a| a == "--light");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{id}.json"));
            if path.exists() {
                bail!("{} already exists", path.display());
            }
            let (canvas, accent) = if dark { ("#1a1b26", "#7aa2f7") } else { ("#fbfaf7", "#3b6fd6") };
            let body = serde_json::json!({
                "name": id,
                "appearance": if dark { "dark" } else { "light" },
                "canvas": canvas,
                "accent": accent,
                "motion_ms": 300,
                "colors": {},
            });
            let tmp = dir.join(format!(".{id}.json.tmp"));
            std::fs::write(&tmp, serde_json::to_string_pretty(&body)? + "\n")?;
            std::fs::rename(&tmp, &path)?;
            println!("{}", path.display());
            println!("pick it with `{CLI} theme set {id}`; every save is on screen a moment later");
            Ok(())
        }
        Some("roles") => {
            for r in user::role_names() {
                println!("{r}");
            }
            Ok(())
        }
        Some("check") => {
            let id = args.get(1).cloned().unwrap_or(current);
            user::reload();
            let named = theme::all().find(|t| t.id == id).with_context(|| format!("no theme {id}"))?;
            let short = theme::contrast::check(named.palette);
            if short.is_empty() {
                println!("{id}: every colour reads on every code surface");
                return Ok(());
            }
            println!(
                "{id}: {} colour/surface pairs under their floor (painted moved in lightness until they read)",
                short.len()
            );
            for s in short {
                println!("  {:<12} on {:<22} {:>5.2}  floor {}", s.token, s.surface, s.ratio, s.floor);
            }
            println!(
                "\nfix it in the theme's `code` colours to keep the hue you chose; `{CLI} theme roles` lists them"
            );
            Ok(())
        }
        Some(other) => bail!("unknown `theme {other}`; try show, set ID, clear, new ID, roles, check [ID]"),
    }
}

/// `--check` is what a build is held to before it is shipped and before the updater swaps it in:
/// it starts, and it may run the machine code its grammars are compiled to, which a macOS
/// signature without the right entitlements forbids.
fn version(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "--about") {
        println!("{}", murdock_core::about::text(&crate::BUILD.facts()));
        return Ok(());
    }
    if args.iter().any(|a| a == "--licences") {
        let file = murdock_core::update::notices()
            .context("a release carries its licences, and this is your own build")?;
        print!("{}", std::fs::read_to_string(&file).with_context(|| file.display().to_string())?);
        return Ok(());
    }
    println!("{CLI} {}", crate::version());
    if args.iter().any(|a| a == "--check") {
        let lang =
            murdock_core::intel::lang::Lang::named("rust").context("no grammar for Rust in this build")?;
        let lines = murdock_core::highlight::highlight(lang, "fn main() {}\n");
        anyhow::ensure!(
            lines.iter().any(|l| !l.spans.is_empty()),
            "the language packs do not run in this build"
        );
        println!("ok: the language packs run");
    }
    Ok(())
}

fn packs(args: &[String]) -> Result<()> {
    packs_cmd(
        args,
        &murdock_core::intel::pack::installed_dir().context("no config directory to install packs into")?,
    )
}

/// `at`: the folder of the repository it was written for.
pub(crate) fn tell_app(what: &str, at: Option<&std::path::Path>) {
    #[cfg(unix)]
    if crate::send_url(&murdock_core::link::wrote_url(what, at)) {
        tracing::debug!(target: "murdock::ui", what, "told the window to read again");
    }
    #[cfg(not(unix))]
    let _ = (what, at);
}
