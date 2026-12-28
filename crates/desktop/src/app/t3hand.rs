use super::{Load, Main, tabs::DetailKey};
use crate::change::{Change, Thread};
use crate::off::Off;
use gpui::Context;
use murdock_core::brand::CLI;
use murdock_core::t3::Unsent;

impl super::state::Agents {
    pub(in crate::app) fn resolving(&self, target: &str) -> bool {
        self.resolving.iter().any(|t| t == target)
    }
}

impl super::state::OnScreen {
    /// What the commands call the open change.
    pub(super) fn change_target(&self) -> Option<String> {
        target_of(self.detail()?, self.detail_key.as_ref()?)
    }
}

fn target_of(state: &Load<Change>, key: &DetailKey) -> Option<String> {
    match (state, key) {
        (Load::Ready(_), DetailKey::Pr { id, .. }) => Some(format!("pull-request:{id}")),
        (Load::Ready(c), DetailKey::Draft { branch, .. }) => {
            Some(match c.local.as_ref().and_then(|l| l.parent.as_ref()) {
                Some(parent) => format!("{parent}...{branch}"),
                None => branch.clone(),
            })
        }
        (Load::Ready(_), DetailKey::Commit { sha, .. }) => Some(sha.clone()),
        _ => None,
    }
}

impl Main {
    pub(super) fn front_thread(&self) -> Option<murdock_core::t3::Thread> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let repo = self.reading.detail_repo()?;
        self.t3_thread(repo, c.branch()?).cloned()
    }

    fn hand_to_thread(&mut self, thread: String, message: String, what: String, cx: &mut Context<Self>) {
        tracing::info!(target: "murdock::ui", %thread, %what, "hand to the T3 thread");
        self.note(format!("Sending {what} to the T3 thread that built this…"));
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let sent = cx.background_executor().off(move || murdock_core::t3::send(&thread, &message)).await;
            this.update(cx, |this, cx| {
                match sent {
                    Ok(()) => this.answer(format!("Sent {what} to the T3 thread that built this")),
                    Err(Unsent::Refused(e)) => this.fail(format!("{what}: T3 did not take it: {e:#}")),
                    Err(Unsent::Unsure(e)) => this
                        .fail(format!("{what}: look in the thread that built this, it may have it: {e:#}")),
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn comment_to_thread(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(t3) = self.front_thread() else { return };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let all = crate::change::threads(c);
        let Some(thread) = all.iter().find(|t| t.comments.iter().any(|b| b.id == id)) else { return };
        let message = comment_brief(c, thread);
        self.hand_to_thread(t3.id, message, "the comment".into(), cx);
    }

    pub(super) fn build_to_thread(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t3) = self.front_thread() else { return };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(b) = c.builds.get(i) else { return };
        let message = build_brief(c, b);
        self.hand_to_thread(t3.id, message, format!("the failed build {}", b.name), cx);
    }

    /// Hands a conflicted branch to the T3 thread that made it, through `t3 resolve`, which waits
    /// for the thread's turn and prints its reply.
    pub(super) fn resolve_in_t3(&mut self, target: String, cx: &mut Context<Self>) {
        let Some(root) = self.detail_session().and_then(|s| s.git.as_ref().map(|g| g.root().to_path_buf()))
        else {
            return;
        };
        if self.agents.resolving(&target) {
            return;
        }
        tracing::info!(target: "murdock::ui", %target, "resolve in T3");
        self.note("Resolve in T3: handing the conflict to the thread that made the branch…");
        self.agents.resolving.push(target.clone());
        let (tell, said) = async_channel::bounded(1);
        let of = target.clone();
        murdock_core::work::spawn("resolve-in-t3", move || {
            let me = murdock_core::brand::program().unwrap_or_else(|| murdock_core::brand::CLI.into());
            let ran = std::process::Command::new(me).args(["t3", "resolve", &of]).current_dir(&root).output();
            let result = match ran {
                Ok(o) if o.status.success() => {
                    Ok(String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or_default().to_string())
                }
                Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                Err(e) => Err(format!("{e:#}")),
            };
            let _ = tell.send_blocking(result);
        });
        crate::frames::notify(cx);
        cx.spawn(async move |this, cx| {
            let ended = said.recv().await;
            this.update(cx, |this, cx| {
                this.agents.resolving.retain(|t| *t != target);
                match ended {
                    Ok(Ok(line)) => this.answer(format!("Resolve in T3: {line}")),
                    Ok(Err(why)) => this.fail(format!("Resolve in T3: {why}")),
                    Err(_) => this.fail("Resolve in T3: it ended without an answer".to_string()),
                }
                this.reload_detail(cx);
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }
}

fn change_of(c: &Change) -> String {
    match &c.pr {
        Some(pr) => format!("pull request #{} (`{}`)", pr.id, pr.source_branch),
        None => format!("branch `{}`", c.branch().unwrap_or_default()),
    }
}

pub(super) fn comment_brief(c: &Change, thread: &Thread) -> String {
    let reply = match (&c.pr, thread.comments.first()) {
        (Some(pr), Some(first)) => {
            format!(" (`{CLI} threads reply {} {} TEXT` would post it)", pr.id, first.id)
        }
        _ => String::new(),
    };
    format!(
        "A comment on {}, for you to answer:\n\n{}\nChange the code where it asks for a change, run \
         the checks, and commit; do not push. End with the reply it should get{reply}, and do not post it \
         until I say so.",
        change_of(c),
        super::menu::quoted(c, thread.id, true),
    )
}

pub(super) fn build_brief(c: &Change, b: &murdock_core::forge::Build) -> String {
    let link = b.url.as_deref().map_or(String::new(), |u| format!(" ({u})"));
    let says = b.description.as_deref().map_or(String::new(), |d| format!(": {d}"));
    let builds = c.pr.as_ref().map_or(String::new(), |p| {
        format!(" `{CLI} builds {} \"{}\" --log --tests` prints its steps, the failed steps' logs and failed tests.", p.id, b.name)
    });
    format!(
        "CI build `{}` {} on {}{says}{link}.{builds}\n\nFind why from its log (reproduce it locally \
         where you can), fix it on this branch, run the same checks here, and \
         commit; do not push. End with what failed, what you changed, and what you ran.",
        b.name,
        b.state.label().to_lowercase(),
        change_of(c),
    )
}
