use std::collections::HashMap;

use anyhow::{Result, bail};

use super::{Report, guard_rebase, shared_branches, store::Store, sync};
use crate::forge::*;
use crate::git::Git;
use crate::git::journal::Recording;
use crate::git::undo::Pushed;

pub struct Rehearsal {
    pub report: Report,
    pub pushed: Vec<Pushed>,
    pub trunk: String,
    pub trunk_gains: usize,
}

pub fn rehearse_sync(git: &Git, forge: &dyn Forge) -> Result<Rehearsal> {
    guard_rebase(git)?;
    let trunk = git.trunk()?;
    let mut branches = Store::load(git)?.topological();
    branches.extend(forge.list_open_prs()?.into_iter().filter(|p| p.author_is_me).map(|p| p.source_branch));
    branches.push(trunk.clone());
    branches.sort();
    branches.dedup();
    let names: Vec<&str> = branches.iter().map(String::as_str).collect();
    let copy = git.copy(&names)?;
    let before = copy.git.tips();
    let mut report = sync(&Recording::unkept(copy.git.clone()), &Told(forge))?;
    for line in &mut report.done {
        *line = copy.named(line);
    }
    for left in &mut report.left {
        left.says = copy.named(&left.says);
    }
    if let Some(stop) = &mut report.stopped {
        stop.reason = copy.named(&stop.reason);
    }
    let pushed = copy.git.written_since(&before, &shared_branches(git))?.pushed;
    let trunk_gains = copy.git.subjects(&git.rev_parse(&trunk)?, &trunk)?.len();
    Ok(Rehearsal { report, pushed, trunk, trunk_gains })
}

struct Told<'a>(&'a dyn Forge);

impl Told<'_> {
    fn refuse<T>(&self, what: &str) -> Result<T> {
        bail!("a rehearsal sends the host nothing, and this would {what}")
    }
}

impl Forge for Told<'_> {
    fn kind(&self) -> ProviderKind {
        self.0.kind()
    }
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn me(&self) -> Option<Person> {
        self.0.me()
    }
    fn owner(&self) -> crate::review::private::Owner {
        self.0.owner()
    }
    fn bases_memo(&self) -> Option<&std::sync::Mutex<super::bases::Memo>> {
        self.0.bases_memo()
    }
    fn shared_branches(&self) -> Result<Vec<String>> {
        self.0.shared_branches()
    }
    fn deletes_merged_itself(&self) -> Result<bool> {
        self.0.deletes_merged_itself()
    }
    fn list_open_prs(&self) -> Result<Vec<PullRequest>> {
        self.0.list_open_prs()
    }
    fn pr_for_branch(&self, branch: &str) -> Result<Option<PullRequest>> {
        self.0.pr_for_branch(branch)
    }
    fn prs_for_branches(&self, branches: &[&str]) -> Result<HashMap<String, PullRequest>> {
        self.0.prs_for_branches(branches)
    }
    fn get_pr(&self, id: u64) -> Result<PullRequest> {
        self.0.get_pr(id)
    }
    fn comments(&self, id: u64) -> Result<Vec<Comment>> {
        self.0.comments(id)
    }
    fn commit_builds(&self, id: u64, sha: &str) -> Result<Vec<Build>> {
        self.0.commit_builds(id, sha)
    }
    fn built_before(&self, id: u64, sha: &str) -> Result<bool> {
        self.0.built_before(id, sha)
    }
    fn commits_of(&self, id: u64) -> Result<Vec<String>> {
        self.0.commits_of(id)
    }
    fn decline(&self, id: u64, _: Option<&str>) -> Result<PullRequest> {
        Ok(PullRequest { state: PrState::Declined, ..self.0.get_pr(id)? })
    }
    fn update_pr_destination(&self, id: u64, branch: &str) -> Result<PullRequest> {
        Ok(PullRequest { destination_branch: branch.to_string(), ..self.0.get_pr(id)? })
    }
    fn comment(&self, _: Posting, _: u64, _: &str, _: &CommentOn) -> Result<Comment> {
        self.refuse("write a comment")
    }
    fn create_pr(&self, _: &CreatePr) -> Result<PullRequest> {
        self.refuse("open a pull request")
    }
    fn approve(&self, _: u64, _: &str) -> Result<()> {
        self.refuse("approve")
    }
    fn unapprove(&self, _: u64) -> Result<()> {
        self.refuse("take an approval back")
    }
    fn request_changes(&self, _: u64, _: &str) -> Result<()> {
        self.refuse("request changes")
    }
    fn merge(&self, _: u64, _: &MergeRequest) -> Result<crate::forge::MergeAnswer> {
        self.refuse("merge")
    }
    fn update_pr_text(&self, _: u64, _: Option<&str>, _: Option<&str>) -> Result<PullRequest> {
        self.refuse("rewrite a pull request's text")
    }
}
