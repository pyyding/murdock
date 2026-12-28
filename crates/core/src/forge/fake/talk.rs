use super::FakeForge;
use crate::forge::{Build, Comment, CreatePr, Forge, InlineAnchor, MergeRequest, PrState, Reviewer};

#[derive(serde::Deserialize)]
struct Talk {
    #[serde(default)]
    alone: bool,
    #[serde(default)]
    prs: Vec<Told>,
    #[serde(default)]
    comments: Vec<Said>,
    /// A teammate's artifacts, playing GitHub.
    #[serde(default)]
    artifacts: Vec<Shared>,
}

#[derive(serde::Deserialize)]
struct Shared {
    branch: String,
    author: String,
    name: String,
    body: String,
}

#[derive(serde::Deserialize)]
struct Told {
    branch: String,
    title: String,
    #[serde(default)]
    description: String,
    author: Option<String>,
    #[serde(default)]
    reviewers: Vec<Reviewer>,
    #[serde(default)]
    at: String,
    into: Option<String>,
    #[serde(default)]
    draft: bool,
    state: Option<PrState>,
    head: Option<String>,
    #[serde(default)]
    builds: Vec<Build>,
    waits_at: Option<String>,
    /// It is merged, and this is the commit it landed as.
    merged_as: Option<String>,
}

#[derive(serde::Deserialize)]
struct Said {
    branch: String,
    author: Option<String>,
    at: String,
    body: String,
    inline: Option<InlineAnchor>,
    reply_to: Option<u64>,
    #[serde(default)]
    resolved: bool,
}

fn read(file: &std::path::Path) -> anyhow::Result<Talk> {
    Ok(serde_json::from_slice(&std::fs::read(file)?)?)
}

pub(super) fn alone(file: &std::path::Path) -> bool {
    read(file).is_ok_and(|t| t.alone)
}

impl FakeForge {
    pub(super) fn told(self, file: std::path::PathBuf) -> Self {
        let talk = read(&file).unwrap_or_else(|e| panic!("{}: {e:#}", file.display()));
        for t in &talk.prs {
            let id = self
                .create_pr(&CreatePr {
                    source_branch: t.branch.clone(),
                    destination_branch: t.into.clone().unwrap_or_else(|| "main".into()),
                    title: t.title.clone(),
                    description: t.description.clone(),
                    draft: t.draft,
                    stays: false,
                })
                .expect("a fresh branch")
                .id;
            if let Some(author) = &t.author {
                self.set_author(&t.branch, author);
            }
            let mut s = self.state.lock().unwrap();
            let me = s.me.clone();
            let p = s.prs.iter_mut().find(|p| p.id == id).expect("just made");
            (p.created_on, p.updated_on) = (t.at.clone(), t.at.clone());
            p.reviewer_is_me = t.reviewers.iter().any(|r| r.is_me);
            p.approvals = t.reviewers.iter().filter(|r| r.approved).count() as u64;
            p.reviewers = t.reviewers.clone();
            if let (None, Some(me)) = (&t.author, me) {
                p.author = me;
            }
            p.source_commit = t.head.clone();
            p.state = t.state.unwrap_or(PrState::Open);
            if let Some(merge) = &t.merged_as {
                (p.state, p.merge_commit) = (PrState::Merged, Some(merge.clone()));
            }
            let into = p.destination_branch.clone();
            s.builds.insert(id, t.builds.clone());
            if let Some(head) = &t.waits_at {
                let req = MergeRequest { head: Some(head.clone()), ..MergeRequest::default() };
                s.scheduled.insert(id, (into, req));
            }
        }
        for a in &talk.artifacts {
            let id = self.pr(&a.branch).id;
            self.artifact_as(&a.author, id, &a.name, &a.body);
        }
        let mut s = self.state.lock().unwrap();
        s.talk = Some((file, 0));
        catch_up(&mut s);
        drop(s);
        self
    }
}

pub(super) fn catch_up(s: &mut super::State) {
    let Some((file, had)) = s.talk.clone() else { return };
    let Ok(talk) = read(&file) else { return };
    let me = s.me.clone().unwrap_or_else(|| "me".into());
    let place = |i: usize| talk.comments[..=i].iter().filter(|c| c.branch == talk.comments[i].branch).count();
    for (i, c) in talk.comments.iter().enumerate().skip(had) {
        let Some(id) = s.prs.iter().find(|p| p.source_branch == c.branch).map(|p| p.id) else { continue };
        s.comments.push(Comment {
            id: super::comment_id(id, super::FIRST_TALK_COMMENT + place(i) as u64),
            author: c.author.clone().unwrap_or_else(|| me.clone()),
            author_is_me: c.author.is_none(),
            body: c.body.clone(),
            created_on: c.at.clone(),
            parent: c.reply_to.map(|nth| super::comment_id(id, super::FIRST_TALK_COMMENT + nth)),
            inline: c.inline.clone(),
            resolved: c.resolved,
            ..Default::default()
        });
        if let Some(p) = s.prs.iter_mut().find(|p| p.id == id) {
            p.comment_count += 1;
        }
    }
    s.talk = Some((file, talk.comments.len()));
}
