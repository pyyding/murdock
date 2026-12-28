//! The tags of a repository with the pull requests their commits came in with, and what two of them have apart.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};

use super::Session;
use crate::forge::filter::Filter;
use crate::forge::kept::Merged;
use crate::forge::{PrState, PullRequest};
use crate::git::tags::{Tag, Tagged};
use crate::git::{Commit, Git};
use crate::tags::{Brought, Came, Copies, Graph, apart, behind, landed};
use crate::trace::timed;

/// How many merged pull requests a look asks the host for, and how many once where it has to go back farther.
const LOOK: usize = 100;
const LOOK_FAR: usize = 1000;

/// More commits than this are counted and not named.
pub const NAMED: usize = 200;

/// A rebase puts all its commits there at once: within so many seconds.
const AT_ONCE: i64 = 60;

/// So many commits of one pull request are looked for.
const LONGEST: usize = 500;

#[derive(Default)]
pub(super) struct Kept {
    /// When origin last said its tags, and the host what merged.
    asked: Mutex<Option<Instant>>,
    asked_merged: Mutex<Option<Instant>>,
    read: Mutex<Option<Arc<Tags>>>,
}

/// The tags as they are here, with all that is needed to say what is apart between them.
pub struct Tags {
    /// Newest first.
    pub tags: Vec<Tag>,
    merged: Option<Merged>,
    trunk: Option<String>,
    graph: Graph,
    came: Came,
}

impl Tags {
    /// The pull request the commit of `tag` came in with, where that is certain.
    pub fn came_with(&self, tag: &Tag) -> Option<&PullRequest> {
        self.pr_of(&tag.commit)
    }

    pub fn pr_of(&self, commit: &str) -> Option<&PullRequest> {
        self.pr(self.came.of(&self.graph, commit)?)
    }

    pub fn tag(&self, name: &str) -> Option<&Tag> {
        self.tags.iter().find(|tag| tag.name == name)
    }

    /// Those looked for by name, or by the number or title of their pull request (their commit's where there is
    /// none), newest first.
    pub fn found<'a>(&'a self, f: &'a Filter) -> impl Iterator<Item = (&'a Tag, Option<&'a PullRequest>)> {
        self.tags.iter().map(|tag| (tag, self.came_with(tag))).filter(|(tag, pr)| {
            let title = pr.map_or(tag.subject.as_str(), |pr| pr.title.as_str());
            f.words_fit(pr.map(|pr| pr.id), &[&tag.name, title])
        })
    }

    fn pr(&self, at: usize) -> Option<&PullRequest> {
        self.merged.as_ref()?.prs.get(at)
    }

    /// `more` are commits besides those of tags and trunk that will be asked about.
    pub fn read(git: &Git, more: &[&str], merged: Option<Merged>) -> Result<Self> {
        Self::over(git, timed("tags", || git.tags())?, trunk(git), more, merged)
    }

    fn over(
        git: &Git,
        tags: Vec<Tag>,
        trunk: Option<String>,
        more: &[&str],
        merged: Option<Merged>,
    ) -> Result<Self> {
        let of_tags = tags.iter().map(|tag| tag.commit.as_str());
        let tips: Vec<&str> =
            trunk.as_deref().into_iter().chain(of_tags).chain(more.iter().copied()).collect();
        let graph = timed("commits of tags", || git.graph(&tips))?;
        let prs = merged.as_ref().map(|merged| merged.prs.as_slice()).unwrap_or_default();
        let copies = timed("rebased pull requests", || copies(git, &graph, trunk.as_deref(), prs));
        let copies = copies.unwrap_or_else(|e| {
            tracing::warn!(target: "murdock::git", "which commits were rebased in is not known: {e:#}");
            Copies::default()
        });
        let came = Came::read(&graph, trunk.as_deref(), &tips, prs, &copies);
        Ok(Self { tags, merged, trunk, graph, came })
    }
}

fn trunk(git: &Git) -> Option<String> {
    git.trunk().and_then(|trunk| git.rev_parse(&git.newest(&trunk))).ok()
}

/// The commits each pull request brought besides the one it landed as, where that one has a single parent: copies
/// of its own that a rebase made, or its own, as far as was noted here while it was open.
fn copies(git: &Git, graph: &Graph, trunk: Option<&str>, prs: &[PullRequest]) -> Result<Copies> {
    let landed = landed(graph, prs);
    let mut asked: Vec<(usize, u32, &str)> = Vec::new();
    for at in 0..graph.len() as u32 {
        let [under] = graph.parents(at) else { continue };
        let Some(pr) = landed[at as usize].filter(|_| landed[*under as usize].is_none()) else { continue };
        asked.extend(prs[pr as usize].source_commit.as_deref().map(|head| (pr as usize, at, head)));
    }
    let heads: Vec<&str> = asked.iter().map(|(.., head)| *head).collect();
    let here = git.here_among(&heads)?;
    // Down its line, as far as nothing else landed there.
    let down = |at: u32| {
        let next = |at: &u32| graph.parents(*at).first().copied().filter(|p| landed[*p as usize].is_none());
        std::iter::successors(Some(at), next).take(LONGEST)
    };
    let mut out = Copies::new();
    let mut rebased = Vec::new();
    for (pr, at, head) in asked {
        let Some(head) = here.get(head) else { continue };
        if head != graph.id(at) {
            rebased.push((pr, at, head.as_str()));
        } else if let Some(base) = git.noted_own(prs[pr].id, head)
            && let Some(over) = down(at).position(|at| graph.id(at) == base)
        {
            out.push((pr, down(at).take(over).map(|at| graph.id(at).to_string()).collect()));
        }
    }
    let Some(trunk) = trunk.filter(|_| !rebased.is_empty()) else { return Ok(out) };
    let heads: Vec<&str> = rebased.iter().map(|(.., head)| *head).collect();
    let own = git.written(&heads, trunk)?;
    let line = |head: &str| {
        let next = |c: &&crate::git::tags::Written| c.on.as_ref().and_then(|on| own.get(on));
        std::iter::successors(own.get(head), next).take(LONGEST).collect::<Vec<_>>()
    };
    let many: Vec<_> = rebased
        .into_iter()
        .map(|(pr, at, head)| (pr, at, line(head)))
        .filter(|(.., line)| line.len() > 1)
        .collect();
    let there: Vec<&str> =
        many.iter().flat_map(|(_, at, line)| down(*at).take(line.len()).map(|at| graph.id(at))).collect();
    if there.is_empty() {
        return Ok(out);
    }
    let there = git.written_each(&there)?;
    for (pr, at, line) in many {
        let Some(put) = there.get(graph.id(at)).map(|c| c.at) else { continue };
        let same = down(at).zip(line).map_while(|(at, own)| {
            let id = graph.id(at);
            there.get(id).filter(|c| c.by == own.by && (put - c.at).abs() <= AT_ONCE).map(|_| id.to_string())
        });
        out.push((pr, same.collect()));
    }
    Ok(out)
}

/// What a tag is compared with.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Other {
    Tag(String),
    Branch(String),
}

impl Other {
    pub fn name(&self) -> &str {
        match self {
            Self::Tag(name) | Self::Branch(name) => name,
        }
    }
}

pub struct TagDetail {
    pub tag: Tag,
    /// Nothing where it is only a name.
    pub tagged: Option<Tagged>,
    pub commit: Commit,
    pub pr: Option<PullRequest>,
    /// Nothing where no tag is behind it and none was chosen.
    pub apart: Option<Difference>,
    /// All it can be compared with: the other tags, then the branches, newest first.
    pub others: Vec<Other>,
}

/// A pull request that brought something a tag has and the other has not.
pub struct Brings {
    pub pr: PullRequest,
    /// All of it is in the tag.
    pub whole: bool,
    /// When the newest of its commits there was put there, in Unix seconds.
    pub at: i64,
}

/// What a tag has that `other` has not.
pub struct Difference {
    pub other: Other,
    /// Newest first.
    pub prs: Vec<Brings>,
    /// The commits that came in with none of them, newest first: the first [`NAMED`].
    pub alone: Vec<Commit>,
    pub alone_in_all: usize,
    /// How many commits `other` has that the tag has not.
    pub lacks: usize,
    /// What merged is known only from this moment on (Unix seconds; 0 where nothing is), and some of `alone` may be
    /// older.
    pub known_since: Option<i64>,
}

impl Session {
    /// The tags as they are here. It asks nobody.
    pub fn tags(&self) -> Result<Arc<Tags>> {
        self.tags_with(None)
    }

    fn tags_with(&self, more: Option<&str>) -> Result<Arc<Tags>> {
        let git = self.git()?;
        let tags = timed("tags", || git.tags())?;
        // Where there is no host, nothing ever merged on one.
        let none = || self.repo.is_local().then(|| Merged { prs: Vec::new(), since: String::new() });
        let merged = self.forge.last_merged().or_else(none);
        let trunk = trunk(git);
        let mut kept = self.tags.read.lock().unwrap_or_else(|e| e.into_inner());
        let same = |had: &&Arc<Tags>| {
            had.tags == tags
                && had.merged == merged
                && had.trunk == trunk
                && more.is_none_or(|id| had.graph.find(id).is_some())
        };
        if let Some(had) = kept.as_ref().filter(same) {
            return Ok(had.clone());
        }
        let more: Vec<&str> = more.into_iter().collect();
        let read = Arc::new(Tags::over(git, tags, trunk, &more, merged)?);
        *kept = Some(read.clone());
        Ok(read)
    }

    /// Has origin say its tags and the host what merged, unless each did `within` this long. What merged is read back
    /// to `from` (Unix seconds) as far as one longer look goes. What does not answer is said, and changes nothing.
    pub fn ask_tags(&self, within: Duration, from: Option<i64>) -> Result<()> {
        let cost = crate::trace::current();
        let (tags, merged) = std::thread::scope(|scope| {
            let tags = crate::work::spawn_scoped(scope, "tags", || {
                let _billed = cost.clone().map(crate::trace::attach);
                self.ask_origin_tags(within)
            });
            let merged = self.ask_merged(within, from);
            (tags.join().unwrap_or_else(|_| anyhow::bail!("the read panicked")), merged)
        });
        tags.context("origin's tags were not read")?;
        merged.context("what merged was not read")
    }

    /// Has origin alone say its tags, unless it did `within` this long.
    pub fn ask_origin_tags(&self, within: Duration) -> Result<()> {
        let git = self.git()?;
        let mut asked = self.tags.asked.lock().unwrap_or_else(|e| e.into_inner());
        if asked.is_some_and(|at| at.elapsed() < within) || !git.has_origin()? {
            return Ok(());
        }
        anyhow::ensure!(!git.is_shallow(), "this clone has only the newest part of the history");
        timed("tags of origin", || git.fetch_tags())?;
        *asked = Some(Instant::now());
        Ok(())
    }

    fn ask_merged(&self, within: Duration, from: Option<i64>) -> Result<()> {
        if self.local_only() {
            return Ok(());
        }
        let mut asked = self.tags.asked_merged.lock().unwrap_or_else(|e| e.into_inner());
        let mut merged = self.forge.last_merged();
        if merged.is_none() || asked.is_none_or(|at| at.elapsed() >= within) {
            merged = Some(self.forge.merged(LOOK)?);
            *asked = Some(Instant::now());
        }
        let short = |m: &Merged| m.without_a_gap() < LOOK_FAR && from.is_some_and(|from| !m.reaches(from));
        if merged.as_ref().is_some_and(short) {
            self.forge.merged(LOOK_FAR)?;
        }
        Ok(())
    }

    /// One tag, and what is different from `other`: from the nearest tag behind it where nothing was chosen. As it is
    /// known here, asking nobody.
    pub fn load_tag(&self, name: &str, other: Option<&Other>) -> Result<TagDetail> {
        let git = self.git()?;
        let branch = match other {
            Some(Other::Branch(branch)) => Some(git.rev_parse(&git.newest(branch))?),
            _ => None,
        };
        let all = self.tags_with(branch.as_deref())?;
        let tag = all.tag(name).with_context(|| format!("there is no tag {name} here"))?.clone();
        let other = other.cloned().or_else(|| Some(Other::Tag(all.behind(&tag)?.into())));
        let apart = other.map(|other| all.difference(git, &tag, other, branch)).transpose()?;
        let tags = all.tags.iter().filter(|t| t.name != tag.name).map(|t| Other::Tag(t.name.clone()));
        let branches = git.branches_by_date()?.into_iter().map(Other::Branch);
        Ok(TagDetail {
            others: tags.chain(branches).collect(),
            tagged: git.tagged(&tag)?,
            commit: git.commit_of(&tag.commit)?,
            pr: all.came_with(&tag).cloned(),
            apart,
            tag,
        })
    }

    /// The tags that have what `pr` merged as, by name, the oldest first.
    pub fn tags_of(&self, pr: &PullRequest) -> Result<Vec<String>> {
        let landed =
            pr.joined_by.as_ref().or(pr.merge_commit.as_ref()).filter(|_| pr.state == PrState::Merged);
        let git = self.git()?;
        match landed.filter(|id| git.has_commit(id)) {
            Some(id) => timed("tags of a pull request", || git.tags_holding(id)),
            None => Ok(Vec::new()),
        }
    }
}

impl Tags {
    /// The nearest tag behind `tag`, of the same sort of name if there is one.
    pub fn behind(&self, tag: &Tag) -> Option<&str> {
        let names: Vec<_> = self.tags.iter().map(|t| (t.name.as_str(), t.commit.as_str())).collect();
        behind(&self.graph, &tag.name, &tag.commit, &names)
    }

    /// What `tag` has that `other` has not, `branch` being where that is if it is one.
    pub fn difference(
        &self,
        git: &Git,
        tag: &Tag,
        other: Other,
        branch: Option<String>,
    ) -> Result<Difference> {
        let that = match branch {
            Some(id) => id,
            None => {
                let that = self.tag(other.name());
                that.with_context(|| format!("there is no tag {} here", other.name()))?.commit.clone()
            }
        };
        let apart = apart(&self.graph, &self.came, &tag.commit, &that);
        let first = &apart.alone[..apart.alone.len().min(NAMED)];
        let since = || {
            let ids: Vec<&str> = apart.alone.iter().map(String::as_str).collect();
            // What brought a commit merged after it was made.
            let oldest = git.written_each(&ids)?.values().map(|c| c.at).min().unwrap_or_default();
            Ok::<_, anyhow::Error>(match &self.merged {
                Some(merged) if merged.reaches(oldest) => None,
                Some(merged) => Some(merged.since_secs().unwrap_or_default()),
                None => Some(0),
            })
        };
        let newest: Vec<&str> = apart.brought.iter().map(|b| self.graph.id(b.newest)).collect();
        let put = if newest.is_empty() { Default::default() } else { git.written_each(&newest)? };
        let brings = |b: &Brought| {
            let at = put.get(self.graph.id(b.newest)).map_or(0, |c| c.at);
            Some(Brings { pr: self.pr(b.pr)?.clone(), whole: b.whole, at })
        };
        Ok(Difference {
            prs: apart.brought.iter().filter_map(brings).collect(),
            known_since: if apart.alone.is_empty() { None } else { since()? },
            alone: git.read_commits(first)?,
            alone_in_all: apart.alone.len(),
            lacks: apart.lacks,
            other,
        })
    }
}
