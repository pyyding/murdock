//! The person's own setup, for a tool that builds the project as they do: the environment of their login shell, and
//! whether a toolchain of theirs is there. The shell is asked once while the app runs, and not before it is needed: after
//! a yes to a tool (`Shelf::theirs`), or for a click that is about to fetch a library's code (`ask_the_shell`), as only
//! there may stand which names are private. It is asked in their home folder, never in a project. What it says has their
//! secrets in it, so it is kept in memory alone.
//!
//! No program that lies in a checkout is taken: a pull request could have brought it. Those are the checkouts this app
//! knows. A folder above that git keeps is no sign of one, as Homebrew's, nvm's and asdf's are such folders too.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::session::Leash;
use crate::config::Config;

/// What programs are started with.
pub type Env = BTreeMap<OsString, OsString>;

/// How long a shell may take, the first time it is asked and the next.
const SLOWEST: [Duration; 3] = [Duration::from_secs(10), Duration::from_secs(5), Duration::from_secs(5)];
/// How long a toolchain may take to say its version. One that is started the first time is slow.
const ANSWERS: Duration = Duration::from_secs(20);
/// Somebody who puts a toolchain here is not told for longer that it is missing.
const STALE: Duration = Duration::from_secs(60);
/// Stands before and after what is read: a shell greets.
const MARK: &str = "--- the environment ---";
/// What a shell cannot find out by itself. Not all of ours: the app may have been started in a project that sets its own.
const SESSION: [&str; 16] = [
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    // no folder: handed on as it is.
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_AUTH_SOCK",
    "__CF_USER_TEXT_ENCODING",
    "SYSTEMROOT",
];

/// A toolchain that a tool cannot do without, and that is the person's.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    pub title: String,
    pub program: String,
    /// What it is asked in the project. Its name alone may lead to a program that would fetch it. With nothing, it is not
    /// started, and being there is enough.
    pub args: Vec<String>,
    /// So that it fetches nothing when it is asked.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// What it is asked beside that, where only `names` counts of what it prints: a project may be wrong in other ways.
    #[serde(default)]
    pub project: Vec<String>,
    /// Finds the version a project asks for in what it prints where that is not here, as a group.
    #[serde(default)]
    pub names: Option<String>,
    #[serde(default)]
    pub kept: Option<Kept>,
    /// What it has to have beside what a project asks for: the tool itself runs on it.
    #[serde(default)]
    pub also: Option<Also>,
}

/// Asked with `args`, the program prints the folder of the version it would run for the project, where that is on the
/// computer: a build of the person's own has fetched it. `program` is the one in it. The variables `as_theirs` are as the
/// person has them, and not what stops it from fetching.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    pub args: Vec<String>,
    pub program: String,
    #[serde(default)]
    pub as_theirs: Vec<String>,
}

/// `says`: a pattern that is in what the program prints when it is asked with `args`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Also {
    pub title: String,
    pub args: Vec<String>,
    pub says: String,
}

struct Asked {
    at: Instant,
    env: Arc<Env>,
    /// Nothing came back from the shell, and it is this app's own environment.
    is_silent: bool,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);
/// What the last of its answers said. It stands while the shell is asked again, and nobody waits for it.
static SAID: Mutex<Shell> = Mutex::new(Shell::NotAsked);

/// A new yes asks the shell again.
pub(super) fn forget() {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The toolchain's program, or in words why there is none.
pub type Found = Result<PathBuf, String>;

/// The person's environment for the project at `root`, with no program of a checkout in it. Asks their shell where that
/// was not done yet, or, with `again`, not for a while. Slow: call it off the window's thread, after the yes.
pub fn theirs(root: &Path, again: bool) -> Env {
    let env = asked(|a| again && a.at.elapsed() >= STALE);
    without_checkouts(&env, &checkouts(root))
}

/// What the shell said. It is asked where nobody did, or where that `is_old`.
fn asked(is_old: impl Fn(&Asked) -> bool) -> Arc<Env> {
    // Whoever comes meanwhile waits for the one answer.
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = asked.as_ref().filter(|a| !is_old(a)) {
        return known.env.clone();
    }
    let said = of_their_shell();
    let is_silent = said.is_none();
    let env = Arc::new(said.unwrap_or_else(|| std::env::vars_os().collect()));
    *SAID.lock().unwrap_or_else(|e| e.into_inner()) = match is_silent {
        true => Shell::Silent,
        false => {
            let text = |s: &OsString| s.to_str().map(str::to_string);
            Shell::Said(env.iter().filter_map(|(name, value)| Some((text(name)?, text(value)?))).collect())
        }
    };
    *asked = Some(Asked { at: Instant::now(), env: env.clone(), is_silent });
    env
}

/// What is known of the variables of a new terminal of the person's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Shell {
    #[default]
    NotAsked,
    /// It gave no answer, so what it would say is not known.
    Silent,
    Said(BTreeMap<String, String>),
}

/// What their login shell said, where anybody asked it. This asks nobody, and waits for nobody who does.
pub fn shell_said() -> Shell {
    SAID.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Asks their login shell where nobody did yet, for a click that is about to fetch. Slow: call it off the window's thread.
pub fn ask_the_shell() {
    asked(|_| false);
}

/// Every checkout this app knows, that of `root` among them, as the disk has them.
pub(super) fn checkouts(root: &Path) -> Vec<PathBuf> {
    let mut known = vec![root.to_path_buf()];
    if let Ok(cfg) = Config::load() {
        for listed in crate::session::repositories::repositories(&cfg) {
            known.extend(listed.path.into_iter().chain(listed.checkouts.into_iter().map(|c| c.path)));
        }
        known.extend(cfg.runs_tools_in.iter().filter_map(|yes| yes.a_checkout(&cfg.runs_tools_in)));
    }
    known.sort();
    known.dedup();
    let mut all = Vec::new();
    for at in known {
        if let Some(repository) = super::repository_of(&at) {
            all.push(repository.folder().to_path_buf());
            all.extend(crate::git::scan::folders_of(&repository.clone));
        }
        all.push(at);
    }
    all.sort();
    all.dedup();
    all.into_iter().filter_map(|at| at.canonicalize().ok()).collect()
}

pub(super) fn is_in(path: &Path, checkouts: &[PathBuf]) -> bool {
    let at = path.canonicalize();
    checkouts.iter().any(|c| path.starts_with(c) || at.as_ref().is_ok_and(|at| at.starts_with(c)))
}

fn without_checkouts(env: &Env, checkouts: &[PathBuf]) -> Env {
    let mut env = env.clone();
    // Where the shell was, and what this app is told by its own.
    env.retain(|name, value| {
        let name = name.to_string_lossy();
        !matches!(&*name, "PWD" | "OLDPWD" | "SHLVL" | "_")
            && !name.starts_with(crate::env_var!(""))
            && (name == "PATH" || !Path::new(value).is_absolute() || !is_in(Path::new(value), checkouts))
    });
    if let Some(path) = env.remove(OsStr::new("PATH")) {
        let stay = std::env::split_paths(&path).filter(|p| p.is_absolute() && !is_in(p, checkouts));
        // An empty one would be the folder a program is in.
        if let Some(path) = std::env::join_paths(stay).ok().filter(|path| !path.is_empty()) {
            env.insert("PATH".into(), path);
        }
    }
    env
}

/// The program `name` of `env`, unless it leads into a checkout.
fn program(name: &str, env: &Env, checkouts: &[PathBuf]) -> Option<PathBuf> {
    let path = env.get(OsStr::new("PATH"))?;
    let mut all = std::env::split_paths(path).filter(|p| p.is_absolute()).map(|p| p.join(name));
    all.find(|at| can_run(at) && !is_in(at, checkouts))
}

/// The program `name` of this app's own environment, unless it lies in a checkout.
pub(in crate::intel) fn program_here(name: &str, root: &Path) -> Option<PathBuf> {
    program(name, &std::env::vars_os().collect(), &checkouts(root))
}

pub(super) fn can_run(at: &Path) -> bool {
    let is_program =
        |m: &std::fs::Metadata| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
    std::fs::metadata(at).is_ok_and(|m| m.is_file() && is_program(&m))
}

/// What is said where there is none at all.
pub fn not_here(title: &str) -> String {
    format!("{title} is not on this computer")
}

/// Where the toolchain is that can be used in the project at `root`.
pub fn found(needs: &Needs, env: &Env, root: &Path) -> Found {
    let title = &needs.title;
    let is_silent = || ASKED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| a.is_silent);
    let none = || match is_silent() {
        true => format!("Your login shell did not answer, so {title} was not found"),
        false => not_here(title),
    };
    let checkouts = checkouts(root);
    let mut at = program(&needs.program, env, &checkouts).ok_or_else(none)?;
    let asked = |at: &Path, args: &[String]| {
        let mut cmd = Command::new(at);
        cmd.args(args).current_dir(root).env_clear().envs(env).envs(&needs.env);
        cmd
    };
    if let Some(kept) = &needs.kept {
        let mut cmd = asked(&at, &kept.args);
        for name in &kept.as_theirs {
            match env.get(OsStr::new(name)) {
                Some(is) => cmd.env(name, is),
                None => cmd.env_remove(name),
            };
        }
        let folder = said(cmd, ANSWERS, None).filter(|(well, _)| *well).map(|(_, text)| text);
        let its = folder.map(|folder| Path::new(folder.trim()).join(&kept.program));
        let is_another = |its: &PathBuf| its.canonicalize().ok() != at.canonicalize().ok();
        if let Some(its) =
            its.filter(|its| its.is_absolute() && can_run(its) && !is_in(its, &checkouts) && is_another(its))
        {
            at = its;
        }
    }
    let ask = |args: &[String]| said(asked(&at, args), ANSWERS, None);
    let finds = |pattern: &str, text: &str| -> Option<String> {
        let found = regex::Regex::new(pattern).ok()?.captures(text)?;
        Some(found.iter().skip(1).flatten().next().or(found.get(0))?.as_str().to_string())
    };
    // A name that leads to nothing yet, as rustup's do with no toolchain, or a version that is not here.
    let (is_there, text) = match needs.args.is_empty() {
        true => (true, String::new()),
        false => ask(&needs.args).unwrap_or_default(),
    };
    let asks_for = |text: &str| needs.names.as_ref().and_then(|names| finds(names, text));
    let version = match is_there && !needs.project.is_empty() {
        true => ask(&needs.project).and_then(|(well, text)| asks_for(&text).filter(|_| !well)),
        false => asks_for(&text).filter(|_| !is_there),
    };
    if !is_there || version.is_some() {
        let version = version.map(|version| format!(", {version},")).unwrap_or_default();
        return Err(format!("The {title} this project asks for{version} is not on this computer"));
    }
    if let Some(also) = &needs.also
        && !ask(&also.args).is_some_and(|(well, text)| well && finds(&also.says, &text).is_some())
    {
        return Err(not_here(&also.title));
    }
    Ok(at)
}

/// Puts the folder of a toolchain first in the `PATH`, unless it is in it.
pub(super) fn first_in_path(toolchain: &Path, env: &mut Env) {
    let Some(folder) = toolchain.parent().map(Path::to_path_buf) else { return };
    let path = env.get(OsStr::new("PATH")).cloned().unwrap_or_default();
    let all: Vec<PathBuf> = std::env::split_paths(&path).filter(|p| p.is_absolute()).collect();
    if !all.contains(&folder)
        && let Ok(path) = std::env::join_paths(std::iter::once(folder).chain(all))
    {
        env.insert("PATH".into(), path);
    }
}

/// Whether it ended well, and what it prints. Nothing where it was too slow, with all it started ended. `until`: it is
/// read no further than the second of these, since what a shell started may hold on to its output. Without it, what the
/// program complains of is there too.
pub(crate) fn said(mut cmd: Command, limit: Duration, until: Option<&str>) -> Option<(bool, String)> {
    let (mut out, into) = std::io::pipe().ok()?;
    let errors = if until.is_none() { Stdio::from(into.try_clone().ok()?) } else { Stdio::null() };
    cmd.stdin(Stdio::null()).stdout(into).stderr(errors);
    super::family::dies_with_us(&mut cmd);
    // SAFETY: between fork and exec, one plain call. A session of its own has no terminal to take from the person's.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut cmd, || {
            if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
        });
    }
    let child = cmd.spawn().ok()?;
    // It holds on to its end of the pipe.
    drop(cmd);
    let (to, from) = std::sync::mpsc::channel();
    let until = until.map(|mark| mark.as_bytes().to_vec());
    let reads = crate::work::try_spawn("exact-setup", move || {
        let (mut all, mut part) = (Vec::new(), [0; 8192]);
        let is_whole = |all: &[u8]| {
            let mark = until.as_deref()?;
            let at =
                |from: usize| all[from..].windows(mark.len()).position(|w| w == mark).map(|at| from + at);
            at(at(0)? + mark.len())
        };
        while all.len() < 4 * 1024 * 1024 && is_whole(&all).is_none() {
            match out.read(&mut part) {
                Ok(n) if n > 0 => all.extend_from_slice(&part[..n]),
                _ => break,
            }
        }
        let _ = to.send(all);
    });
    let leash = Leash::new(Box::new(|| true));
    leash.hold(child);
    let end = Instant::now() + limit;
    let text = reads.is_ok().then(|| from.recv_timeout(limit).ok()).flatten();
    let status = loop {
        match leash.status() {
            Some(Ok(Some(status))) => break Some(status),
            Some(Ok(None)) if text.is_some() && Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => break None,
        }
    };
    match (status, text) {
        (Some(status), Some(text)) => Some((status.success(), String::from_utf8_lossy(&text).into_owned())),
        _ => {
            leash.end();
            None
        }
    }
}

/// The environment a new terminal of theirs has, where a shell says one.
fn of_their_shell() -> Option<Env> {
    let (shell, home) = (their_shell()?, crate::brand::home()?);
    // Many put their toolchains only where a shell that a person types into reads it.
    let ways: [&[&str]; 3] = [&["-l", "-i", "-c"], &["-l", "-c"], &["-c"]];
    let print = format!("echo '{MARK}'; /usr/bin/env -0 2>/dev/null || /usr/bin/env; echo; echo '{MARK}'");
    // Quoted once more, as every shell reads it: fish and csh have a grammar of their own.
    let print = format!("/bin/sh -c {}", crate::text::shell_arg(&print));
    for (way, limit) in ways.iter().zip(SLOWEST) {
        let mut cmd = Command::new(&shell);
        cmd.args(*way).arg(&print).current_dir(&home).env_clear();
        cmd.envs(SESSION.iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
        // no folder: this is what `brand` said.
        cmd.env("HOME", &home)
            .env("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
            .env("TERM", "dumb");
        if let Some((_, text)) = said(cmd, limit, Some(MARK))
            && let Some(env) = read(&text)
        {
            return Some(env);
        }
    }
    tracing::warn!(target: "murdock::intel", "{} did not say its environment", shell.display());
    None
}

fn read(text: &str) -> Option<Env> {
    let (_, text) = text.split_once(MARK)?;
    let (text, _) = text.split_once(MARK)?;
    // An older `env` ends each with a line's end.
    let by = if text.contains('\0') { '\0' } else { '\n' };
    let pairs = text.split(by).filter_map(|pair| pair.trim_start_matches('\n').split_once('='));
    let env: Env = pairs.map(|(name, value)| (name.into(), value.into())).collect();
    env.contains_key(OsStr::new("PATH")).then_some(env)
}

fn their_shell() -> Option<PathBuf> {
    let named = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .or_else(|| crate::brand::of_account(|person| person.pw_shell));
    named.filter(|shell| shell.is_absolute() && can_run(shell))
}

/// The folder a variable of theirs names, where it is one and in no checkout.
pub(super) fn folder(name: &str, env: &Env, root: &Path) -> Option<PathBuf> {
    let at = PathBuf::from(env.get(OsStr::new(name))?);
    (at.is_absolute() && at.is_dir() && !is_in(&at, &checkouts(root))).then_some(at)
}
