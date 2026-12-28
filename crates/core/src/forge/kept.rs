//! What a host last said of a repository's pull requests, on disk for a start that cannot reach it: the open
//! ones, those of the branches asked about, and each page that was read whole. `Cached` writes it with what it
//! reads, and nothing is planned or written from it (`docs/ui-flow.md`, "Offline"). It lies in the cache folder,
//! by whose token read it, so nobody else who signs in is shown it. No token is in it.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{Build, Capabilities, Comment, Forge, PrState, ProviderKind, PullRequest};
use crate::review::private::Owner;

/// Nobody goes on from what is older.
const FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The rows of a list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    /// When the host last said so, in Unix seconds.
    pub at: u64,
    pub open: Vec<PullRequest>,
    /// The newest pull request of each branch that was asked about and has none open.
    pub closed: BTreeMap<String, PullRequest>,
}

/// One pull request as its page read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub at: u64,
    pub pr: PullRequest,
    pub comments: Vec<Comment>,
    pub builds: Vec<Build>,
}

/// What is known to have merged, newest updated first. Every one that merged after `since` is among them, and all
/// there ever were where that is empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Merged {
    pub prs: Vec<PullRequest>,
    pub since: String,
}

impl Merged {
    /// `had`, with what the host answered since for the `asked` last updated. A merge moves that date, so an answer
    /// that goes back as far as the newest one known leaves none out between them.
    pub fn with(had: Option<Self>, read: Vec<PullRequest>, asked: usize) -> Self {
        let oldest = read.last().filter(|_| read.len() >= asked).map(|p| p.updated_on.clone());
        let Some(oldest) = oldest else { return Self { prs: slim(read), since: String::new() } };
        let had = had.unwrap_or(Self { prs: Vec::new(), since: oldest.clone() });
        let joins = had.prs.first().is_some_and(|newest| newest.updated_on >= oldest);
        let since = if joins { had.since.min(oldest) } else { oldest };
        let mut prs = slim(read);
        let ids: std::collections::HashSet<u64> = prs.iter().map(|p| p.id).collect();
        prs.extend(had.prs.into_iter().filter(|p| !ids.contains(&p.id)));
        Self { prs, since }
    }

    /// Whether every one that merged after `at` (Unix seconds) is among them.
    pub fn reaches(&self, at: i64) -> bool {
        self.since.is_empty() || self.since_secs().is_some_and(|since| since <= at)
    }

    /// How many it knows without a gap, back to `since`. Before that there may be more, which nobody was asked about.
    pub fn without_a_gap(&self) -> usize {
        self.prs.iter().filter(|p| p.updated_on >= self.since).count()
    }

    pub fn since_secs(&self) -> Option<i64> {
        chrono::DateTime::parse_from_rfc3339(&self.since).ok().map(|t| t.timestamp())
    }
}

fn slim(prs: Vec<PullRequest>) -> Vec<PullRequest> {
    let bare =
        |p| PullRequest { description: String::new(), description_raw: None, reviewers: Vec::new(), ..p };
    prs.into_iter().map(bare).collect()
}

/// The folder of one repository, as one account reads it.
#[derive(Debug, Clone)]
pub struct Shelf(PathBuf);

impl Shelf {
    pub fn of(owner: &Owner, repo: &str) -> Option<Self> {
        let all = crate::brand::cache_dir()?.join("last-read");
        Some(Self::under(&all, owner, repo))
    }

    fn under(all: &Path, owner: &Owner, repo: &str) -> Self {
        Self(all.join(owner.token_folder()).join(format!("{:016x}", crate::text::fnv(repo))))
    }

    fn rows_file(&self) -> PathBuf {
        self.0.join("list.json")
    }

    fn merged_file(&self) -> PathBuf {
        self.0.join("merged.json")
    }

    fn page_file(&self, id: u64) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    pub fn put_rows(&self, rows: &Rows) {
        put(&self.rows_file(), rows);
    }

    pub fn put_page(&self, page: &Page) {
        put(&self.page_file(page.pr.id), page);
    }

    pub fn put_merged(&self, merged: &Merged) {
        put(&self.merged_file(), merged);
    }

    pub fn merged(&self) -> Option<Merged> {
        get(&self.merged_file())
    }

    pub fn rows(&self) -> Option<Rows> {
        get(&self.rows_file())
    }

    pub fn page(&self, id: u64) -> Option<Page> {
        get(&self.page_file(id))
    }

    /// Lets go of what nobody read for a month, of every repository and account.
    pub fn tidy() {
        if let Some(all) = crate::brand::cache_dir() {
            tidy_in(&all.join("last-read"), SystemTime::now());
        }
    }
}

fn tidy_in(all: &Path, now: SystemTime) {
    let within = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    for owner in within(all) {
        for repo in within(&owner) {
            for file in within(&repo) {
                let written = file.metadata().and_then(|m| m.modified()).ok();
                if written.and_then(|at| now.duration_since(at).ok()).is_some_and(|age| age > FOR) {
                    let _ = std::fs::remove_file(file);
                }
            }
            let _ = std::fs::remove_dir(repo);
        }
        let _ = std::fs::remove_dir(owner);
    }
}

fn put(file: &Path, what: &impl Serialize) {
    let written = serde_json::to_string(what)
        .map_err(anyhow::Error::from)
        .and_then(|text| crate::remote::write_private(file, &text));
    if let Err(e) = written {
        tracing::warn!(target: "murdock::http", "not kept for a start without the host: {e:#}");
    }
}

fn get<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// Stands in for a host that did not answer, with what it last said, if that is kept. It takes no write.
#[derive(Debug, Default)]
pub struct Away {
    rows: Option<Rows>,
}

impl Away {
    pub fn of(forge: &dyn Forge) -> Self {
        Self { rows: forge.last_rows() }
    }

    /// When what it says was read.
    pub fn read_at(&self) -> Option<u64> {
        self.rows.as_ref().map(|r| r.at)
    }
}

fn away<T>() -> Result<T> {
    bail!("the host does not answer, and this needs it")
}

impl Forge for Away {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Local
    }
    fn is_away(&self) -> bool {
        true
    }
    fn owner(&self) -> Owner {
        Owner::local()
    }
    fn capabilities(&self) -> Capabilities {
        super::local::no_host_does()
    }
    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        Ok(self.rows.iter().flat_map(|r| r.open.iter().cloned()).collect())
    }
    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        let Some(rows) = &self.rows else { return Ok(None) };
        let open = rows.open.iter().find(|p| p.state == PrState::Open && p.is_of(branch));
        Ok(open.or_else(|| rows.closed.get(branch)).cloned())
    }
    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        Ok(branches.iter().filter_map(|b| Some((b.to_string(), self.pr_for_branch(b).ok()??))).collect())
    }
    super::local::refuse_all!(away);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(token: &str) -> Owner {
        Owner::of("https://api.github.com", None, token)
    }

    #[test]
    fn what_is_kept_is_only_for_who_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let mine = Shelf::under(dir.path(), &owner("first-token"), "acme/api");
        let rows = Rows { at: 7, ..Rows::default() };
        mine.put_rows(&rows);
        assert_eq!(mine.rows(), Some(rows));
        assert_eq!(Shelf::under(dir.path(), &owner("other-token"), "acme/api").rows(), None);
        assert_eq!(Shelf::under(dir.path(), &owner("first-token"), "acme/web").rows(), None);
        // Known by name later, or not: the same account's.
        let named = Owner::of("https://api.github.com", Some("ann"), "first-token");
        assert!(Shelf::under(dir.path(), &named, "acme/api").rows().is_some());
        assert!(!mine.0.to_string_lossy().contains("first-token"));
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_on_the_computer_reads_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::under(dir.path(), &owner("t"), "acme/api");
        shelf.put_rows(&Rows::default());
        let mode = std::fs::metadata(shelf.rows_file()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_month_old_goes_and_the_rest_stays() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::under(dir.path(), &owner("t"), "acme/api");
        shelf.put_rows(&Rows::default());
        let now = SystemTime::now();
        tidy_in(dir.path(), now);
        assert!(shelf.rows().is_some());
        tidy_in(dir.path(), now + FOR + Duration::from_secs(60));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_nothing_kept() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::under(dir.path(), &owner("t"), "acme/api");
        shelf.put_rows(&Rows::default());
        std::fs::write(shelf.rows_file(), "{\"at\": 3, \"open\":").unwrap();
        assert_eq!(shelf.rows(), None);
    }
}
