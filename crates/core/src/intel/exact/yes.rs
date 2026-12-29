//! What a person said yes to: that the languages' own tools run for one repository on this computer, whichever they are,
//! now and later. It is kept in the app's own settings, and is of the clone, by its folder and by where it came from, so
//! that another that takes its place there has to be asked for again. The worktrees of a clone are the same repository.
//!
//! What builds a project reads the folders above it too: Cargo's settings, `go.work`, `Directory.Build.props`. So where a
//! checkout lies in another repository's, a tool runs there only while both have a yes.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::mine::Mine;
use super::tool::{Server, alone_in, servers};
use crate::brand::NAME;
use crate::config::Config;
use crate::git::scan;

/// What a tool may do after a yes.
const DOES: &str = "code as you, with your files and sign-ins, now and in later pull requests";
const WRITES: &str = "It may write files into the project.";

/// What a person says yes to, under `what`: what the tool is good for, in a sentence about one. `around`: the
/// repositories that the project lies in, by name, for which it is a yes too. `mine`: it is a row of the person's own, which
/// stands under it (`Mine::says`), so that nothing in it is taken for a word of this.
pub fn asks(what: &str, around: &[String], mine: Option<&Mine>) -> String {
    let too = match around {
        [] => String::new(),
        all => {
            let names = crate::text::some(all, usize::MAX);
            format!(
                " The project lies in {names}, whose settings then count too, so your yes is for {names} as well."
            )
        }
    };
    match mine {
        None => format!(
            "{what} It may run this project’s {DOES}. {WRITES}{too} Your yes counts for every language of the project, \
             with the tools you have on this computer and those {NAME} fetches. Only say yes for code you trust."
        ),
        Some(_) => format!(
            "{what} It is from your own settings: you or your agent wrote that, and {NAME} did not check it. It may run this \
             project’s {DOES}. {WRITES}{too} Your yes is for the tool as it stands below, and for the tools of the project’s other \
             languages, those you have on this computer and those {NAME} fetches. Only say yes for a tool and code you trust."
        ),
    }
}

/// The same in short: what it runs, for how long, and for whom. `what` is what the yes is for, as a sentence begins with it.
pub fn asks_in_short(what: &str, around: &[String]) -> String {
    let too = match around {
        [] => String::new(),
        all => {
            format!(
                " The project lies in {0}, so your yes is for {0} as well.",
                crate::text::some(all, usize::MAX)
            )
        }
    };
    format!(
        "{what} can run the project’s code on your computer, also from later pull requests. It may download a tool and write files into the project.{too} Only for projects you trust."
    )
}

/// The same over a list of repositories with a switch each, which is `called` that.
pub fn asks_where_on(called: &str) -> String {
    format!(
        "{called} asks the language’s own tool where a name is declared. Where you turn it on, that is the tool you have \
         on this computer, or one that {NAME} fetches, for every language in the project, and it may run that project’s {DOES}. {WRITES}"
    )
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Repository {
    /// The folder git keeps it in.
    pub clone: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

impl Repository {
    /// The checkout it has beside its folder, or that folder.
    pub fn folder(&self) -> &Path {
        match self.clone.file_name() {
            Some(name) if name == ".git" => self.clone.parent().unwrap_or(&self.clone),
            _ => &self.clone,
        }
    }

    /// One of its checkouts that is there, where a tool may run by `yeses` if there is such a one.
    pub fn a_checkout(&self, yeses: &[Repository]) -> Option<PathBuf> {
        let mut all = scan::folders_of(&self.clone);
        all.retain(|at| repository_of(at).as_ref() == Some(self));
        let may = all.iter().position(|at| may_by(at, yeses));
        (!all.is_empty()).then(|| all.swap_remove(may.unwrap_or(0)))
    }

    /// What a person calls it.
    pub fn name(&self) -> String {
        let folder = self.folder();
        folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
    }
}

/// The repository whose checkout `root` is.
pub fn repository_of(root: &Path) -> Option<Repository> {
    let (clone, origin) = scan::clone_of(root)?;
    Some(Repository { clone, origin })
}

/// The repository whose checkout `root` is, and then each one whose checkout has it in it.
pub fn repositories_at(root: &Path) -> Vec<Repository> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut all = Vec::new();
    for repository in root.ancestors().filter_map(repository_of) {
        if !all.contains(&repository) {
            all.push(repository);
        }
    }
    all
}

/// The names of those that `root` lies in, beside its own.
pub fn around(root: &Path) -> Vec<String> {
    repositories_at(root).iter().skip(1).map(Repository::name).collect()
}

/// Whether a person said yes for the repository at `root`, and for each one it lies in.
pub fn may(root: &Path) -> bool {
    may_by(root, &allowed())
}

/// The same, where these are all the yeses.
pub fn may_by(root: &Path, yeses: &[Repository]) -> bool {
    let all = repositories_at(root);
    !yeses.is_empty() && !all.is_empty() && all.iter().all(|repository| yeses.contains(repository))
}

/// Kept among the yeses to a person's own rows, it says that the yes was given under the words of `asks`: for the tools on
/// their computer too. No language has that name.
const LISTED: &str = "*";
const LISTED_KEY: &str = "* on this computer";

/// The repositories a person said yes for.
pub fn allowed() -> Vec<Repository> {
    Config::load().map(|cfg| given(&cfg)).unwrap_or_default()
}

/// The same, as these settings have them. An entry without its mark is no yes: nobody knows what it was said to.
pub(crate) fn given(cfg: &Config) -> Vec<Repository> {
    let is_marked = |at: &Repository| {
        let mut rows = cfg.runs_own_tools.iter().filter(|rows| rows.repository == *at);
        rows.any(|rows| rows.tools.iter().any(|tool| tool == LISTED_KEY))
    };
    cfg.runs_tools_in.iter().filter(|at| is_marked(at)).cloned().collect()
}

/// Keeps a person's yes, for the repository at `root` and each one it lies in. Only what they pressed or typed under the
/// names of all of them may call it. `around`: the names that stood there beside its own.
pub fn allow(root: &Path, around: &[String]) -> Result<Repository> {
    let all = repositories_at(root);
    // A folder above may have become a repository since.
    if let Some(new) = all.iter().skip(1).map(Repository::name).find(|name| !around.contains(name)) {
        bail!("the project lies in {new} now, which you were not asked about. Close this and look again");
    }
    for repository in &all {
        Config::write_runs_own_tool(repository, Some((LISTED, LISTED_KEY)))?;
    }
    for repository in &all {
        Config::write_runs_no_tools_in(repository, false)?;
    }
    // Its own is last: until then nothing runs.
    all.iter().rev().try_for_each(|repository| Config::write_runs_tools_in(repository, true).map(drop))?;
    let repository =
        all.into_iter().next().with_context(|| format!("{} is no repository", root.display()))?;
    super::setup::forget();
    super::stood::forget(&repository.clone);
    if let Some(ours) = super::ours() {
        ours.try_again(&repository);
    }
    Ok(repository)
}

/// How often the question comes by itself for a repository, where nobody answers it.
const ASKED: usize = 2;

/// Keeps a person's no: the question does not come by itself there again. A yes that was given goes on.
pub fn not_now(root: &Path) -> Result<()> {
    let repository = repository_of(root).with_context(|| format!("{} is no repository", root.display()))?;
    Config::write_runs_no_tools_in(&repository, true).map(drop)
}

/// Whether a person may be asked by themselves for the project at `root`: they said neither yes nor no there or for what
/// it lies in, and did not leave the question unanswered as often as it comes.
pub fn is_open(root: &Path) -> bool {
    let Ok(cfg) = Config::load() else { return false };
    let all = repositories_at(root);
    let is_no = |repository: &Repository| cfg.runs_no_tools_in.contains(repository);
    let Some(own) = all.first() else { return false };
    !may_by(root, &given(&cfg)) && !all.iter().any(is_no) && times_asked(own) < ASKED
}

/// The question was up for the project at `root`, and a person had the time to read it.
pub fn was_asked(root: &Path) -> Result<()> {
    let Some(own) = repository_of(root) else { return Ok(()) };
    let file = asked_file(&own).context("no cache folder")?;
    crate::remote::write_private(&file, &(times_asked(&own) + 1).to_string())
}

fn times_asked(repository: &Repository) -> usize {
    let read = asked_file(repository).and_then(|file| std::fs::read_to_string(file).ok());
    read.and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

fn asked_file(repository: &Repository) -> Option<PathBuf> {
    let origin = repository.origin.as_deref().unwrap_or_default();
    let is = [repository.clone.as_os_str().as_encoded_bytes(), b"\0", origin.as_bytes()].concat();
    let name = crate::text::sha256(is);
    Some(crate::brand::cache_dir()?.join("exact").join("asked").join(&name[..16]))
}

/// Takes a yes back, and ends every tool there and in what lies in it. With the last one goes all that was fetched and kept.
/// It is a no as well: nobody who took it back is asked for it by themselves.
pub fn take_back(repository: &Repository) -> Result<()> {
    Config::write_runs_no_tools_in(repository, true)?;
    Config::write_runs_tools_in(repository, false)?;
    Config::write_runs_own_tool(repository, None)?;
    if let Some(ours) = super::ours() {
        ours.look_for_a_no();
    }
    super::stood::forget(&repository.clone);
    clear_all();
    Ok(())
}

/// The folders of all that is fetched and kept for a tool. What is fetched for one of the person's own is `mine::others`'.
pub(super) fn kept_of(server: &Server) -> Vec<PathBuf> {
    let (Some(tools), Some(cache)) = (super::tools_dir(), crate::brand::cache_dir()) else {
        return Vec::new();
    };
    let cache = cache.join("exact");
    let mut all = vec![
        cache.join("home").join(&server.name),
        cache.join("read").join(&server.name),
        cache.join("projects").join(format!("{}-{}", server.name, server.version)),
    ];
    all.extend(server.mine.is_none().then(|| server.folder(&tools)));
    all
}

/// The same for every tool there is.
pub(crate) fn clear_all() {
    clear(servers());
    clear(&super::mine::servers());
    clear(&super::listed::every());
}

/// Takes away what was fetched and kept, where no repository has a yes. Another program may still be at it, so everyone
/// who ends or fetches a tool calls this after, and so does the next look at what is missing.
pub(crate) fn clear(servers: &[Server]) {
    let Some(tools) = super::tools_dir() else { return };
    let is_unwanted = || Config::load().is_ok_and(|cfg| given(&cfg).is_empty());
    for server in servers {
        let mut folders = kept_of(server);
        // A tool of the person's own is fetched by a try, and not when it is missed.
        folders.retain(|folder| server.mine.is_none() || !folder.starts_with(&tools));
        let is_there = folders.iter().any(|f| f.exists()) || super::tool::has_left(&tools, server.held_as());
        if !is_there || !is_unwanted() {
            continue;
        }
        let _ = std::fs::create_dir_all(&tools);
        // Whoever fetches it now looks once more when it is done.
        let Ok(_alone) = alone_in(&tools, server.held_as(), false) else { continue };
        // The yes may have come back since.
        for folder in folders.iter().filter(|f| f.exists() && is_unwanted()) {
            let _ = std::fs::remove_file(server.built(&tools));
            if let Err(e) = super::tool::remove_all(folder) {
                tracing::info!(target: "murdock::intel", "{} stays for now: {e}", folder.display());
            }
        }
    }
}
