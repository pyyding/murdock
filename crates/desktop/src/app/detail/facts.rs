use super::rail::{blocked, numbered, unmerged};
use super::read::READY;
use crate::rule::{Parts, Ruled as _, Side};
use crate::select;
use crate::typo::{Role, Size, Typeset};
use gpui::prelude::*;
use std::cmp::Reverse;

use crate::app::offer;
use crate::app::strip::{Keep, Part};
use crate::change::{NotPushed, PushView};
use crate::{
    app::{
        Load, Main, Reading,
        list::{commit_count, uncommitted},
        menu::{Entry, MenuAct, MenuFor},
        ops::{Review, StackOp},
        plural,
        tabs::DetailKey,
    },
    change::Change,
    icon::Icon,
    theme::{Theme, mono},
    ui::{BRANCH_W, Button, ButtonStyle, Pill, Tips, Tone, button, control, hover_card, meta, pill},
};
use gpui::{AnyElement, ClickEvent, Context, Div, SharedString, Stateful, div, px};
use murdock_core::brand::NAME;
use murdock_core::forge::access::Action;
use murdock_core::{
    forge::{PrState, PullRequest},
    git::Unfinished,
    review::ahead::Ahead,
    stack::{
        BranchInfo, BranchState, Op,
        offers::{self, First},
        rewritten_with,
    },
};

/// `new` are the titles of the commits a push brings besides, where it rewrites.
fn not_pushed(ahead: &Ahead, new: &[String]) -> Pill {
    let n = ahead.lines;
    let what = if n == 0 { "not pushed".to_string() } else { format!("{n} line{} not pushed", plural(n)) };
    let label = match ahead.rewritten {
        true => format!("{}, {what}", rewritten_with(new)),
        false => what,
    };
    let mut why = match ahead.rewritten {
        true => {
            "This is the branch here, rewritten since it was pushed (a restack or an amend): \
                 the marked lines are what the host has not got, and Push replaces what it has"
        }
        false => {
            "This is the branch here, with commits made since the push: the marked lines are \
                  what Push sends, and what reviewers do not see until then"
        }
    }
    .to_string();
    if ahead.rewritten {
        why.push_str(&news(new));
    }
    pill(label, Tone::Warning).tooltip(why)
}

/// What a push of a rewritten branch brings that the host has in no form.
fn news(new: &[String]) -> String {
    if new.is_empty() { String::new() } else { format!("\n\nNew: {}", new.join(" · ")) }
}

pub fn counts(t: &Theme, added: usize, removed: usize) -> Div {
    both(t, div().child(format!("+{added}")), div().child(format!("−{removed}")))
}

fn both(t: &Theme, added: impl IntoElement, removed: impl IntoElement) -> Div {
    div()
        .flex()
        .gap_1()
        .font_family(mono())
        .type_size(Size::Meta)
        .whitespace_nowrap()
        .child(div().text_color(t.created).child(added))
        .child(div().text_color(t.deleted).child(removed))
}

#[derive(Default)]
struct Buttons {
    primary: Vec<Part>,
    secondary: Vec<Part>,
    acts: usize,
    #[cfg(test)]
    named: Vec<String>,
}

impl Buttons {
    /// What the change waits for. The first of them stays longest in a narrow window.
    fn act(&mut self, button: Button) {
        self.act_or_menu(button, false);
    }

    /// The same, but where the menu has it already nothing stands in for it there.
    fn act_or_menu(&mut self, mut button: Button, in_menu: bool) {
        self.name(&button);
        let instead = button.stand().filter(|_| !in_menu).map(Entry::instead);
        self.act_drawn(button, instead);
    }

    /// Which button it is, for a test to ask which is first.
    fn name(&mut self, _button: &Button) {
        #[cfg(test)]
        self.named.extend(_button.name());
    }

    /// One the menu has under these, or already.
    fn act_drawn(&mut self, el: impl IntoElement, instead: impl IntoIterator<Item = Entry>) {
        self.acts += 1;
        self.primary.push(Part::new(Keep::Act(Reverse(self.acts)), el).instead(instead));
    }

    /// Before the others, and it stays longer than they do.
    fn act_first(&mut self, button: Button) {
        self.primary.insert(0, Part::of(Keep::Act(Reverse(0)), button));
    }

    /// Words beside them, which the page says too.
    fn says(&mut self, el: impl IntoElement) {
        self.primary.push(Part::new(Keep::Spare, el));
    }

    fn second(&mut self, keep: Keep, button: Button) {
        self.secondary.push(Part::of(keep, button));
    }
}

struct BitsCtx<'a> {
    repo: usize,
    on_trunk: bool,
    local_repo: bool,
    no_origin: bool,
    /// Whether it has a pull request, and so whose it is, is not known.
    not_known: bool,
    host: String,
    /// Whether the rows say the branch waits for a push.
    rows_unpushed: bool,
    /// What that push brings besides, where it rewrites.
    new: &'a [String],
    first: Option<First>,
    /// A push on its way for the branch, laid over what the refs say.
    push: PushView<'a>,
}

pub struct ChangeBits {
    pub facts: Div,
    pub(in crate::app) actions: Vec<Part>,
    #[cfg(test)]
    named: Vec<String>,
}

impl Main {
    /// The branches a push of the stack up to `top` sends that have an open pull request, none
    /// where it forces one.
    pub(in crate::app) fn stack_going(&self, repo: usize, top: &str) -> Vec<String> {
        let Some(infos) = self.home.branches(repo) else { return Vec::new() };
        // A forced push is never guessed (`docs/optimistic.md`, rule 4).
        let Some(push) = offers::stack_push(&infos, top).filter(|p| !p.forced) else { return Vec::new() };
        let open = |b: &String| infos.iter().any(|i| i.branch == *b && i.pr.is_some());
        push.going.into_iter().filter(open).collect()
    }

    /// The row of the page's branch, as the page says it: where the page has read of commits that are not pushed and
    /// the rows have not yet, its buttons go by the page, whose head says so beside them.
    pub(in crate::app) fn row_of_page(&self, repo: usize, d: &Change) -> Option<BranchInfo> {
        let mut info = self.info_of(repo, d.branch()?)?.clone();
        let mine = info.facts.local
            && info.pr.as_ref().is_some_and(|p| p.author_is_me && p.state == PrState::Open)
            && !info.facts.remote_changed
            && info.facts.behind_origin == 0;
        if let (true, false, NotPushed::Lines(ahead)) =
            (mine, info.facts.unpushed, d.not_pushed(&self.push_view(repo, d)))
        {
            info.facts.unpushed = true;
            info.facts.ahead =
                d.commits.iter().filter(|r| d.commit_unpushed(r, &PushView::default())).count().max(1);
            info.facts.rewrites = ahead.rewritten;
            murdock_core::stack::restate(&mut info);
        }
        Some(info)
    }

    /// What the page puts first, which the phone's puts first too.
    fn first_of_page(&self, repo: usize, d: &Change, row: Option<&BranchInfo>) -> Option<First> {
        let unasked = d.pr.as_ref().is_some_and(|p| !self.still_to_ask(repo, p.id).is_empty());
        let Some(info) = row else { return offers::first_of(d.pr.as_ref()?, unasked) };
        offers::first(&self.branches_of(repo), info, self.repos.local_only(repo), unasked)
    }

    /// Every branch of `repo` as the list draws it, or as it was read where the list leaves the repository out.
    pub(in crate::app) fn branches_of(&self, repo: usize) -> Vec<&BranchInfo> {
        let shown = self.home.branches(repo).unwrap_or_default();
        let read = || self.repos.get(repo).and_then(|r| r.read.ready());
        if shown.is_empty() { read().into_iter().flatten().collect() } else { shown }
    }

    fn unpushed(&self, repo: usize, d: &Change) -> bool {
        self.row_of_page(repo, d).is_some_and(|i| i.state.unsent().is_some())
    }

    /// The button of a page whose branch waits for a restack: Restack, or the way to the lowest under it, where a
    /// restack starts.
    fn restack_button(
        &self,
        repo: usize,
        branch: &str,
        tip: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Button {
        let Some(low) = offers::restacks_from(&self.branches_of(repo), branch).cloned() else {
            let branch = branch.to_string();
            return button("restack", "Restack").icon(Icon::Refresh).primary().small().tooltip(tip).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.stack_op(repo, StackOp::Update(branch.clone()), cx)
                }),
            );
        };
        let name = low.pr.as_ref().map_or(low.branch.clone(), |pr| format!("#{}", pr.id));
        let page = DetailKey::of_info(repo, &low);
        button("restack-below", format!("Open {name}"))
            .primary()
            .small()
            .max_w(BRANCH_W)
            .tooltip(format!("{name}, under this one, needs a restack first. Start there"))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(page.clone(), cx)))
    }

    /// `behind`: origin has all that is here, and more.
    fn pull_button(&self, repo: usize, branch: &str, behind: bool, cx: &mut Context<Self>) -> Button {
        let branch = branch.to_string();
        button("pull", "Pull")
            .icon(Icon::Pull)
            .primary()
            .small()
            .pressed(self.turn_of(repo, &branch).is_some())
            .tooltip(match behind {
                true => "Bring origin's commits here",
                false => "Bring theirs here beside my commits, then Push",
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.stack_op(repo, StackOp::Pull(branch.clone()), cx)
            }))
    }

    /// For one that left the branch it was stacked on: a restack would not know which commits are its own.
    fn retrack_button(&self, repo: usize, info: &BranchInfo, cx: &mut Context<Self>) -> Option<Button> {
        let onto = info.parent.as_ref().filter(|_| info.state == BranchState::Diverged)?;
        let info = info.clone();
        Some(
            button("retrack", info.action_label(self.sync_how(repo))?)
                .icon(Icon::Branch)
                .primary()
                .small()
                .pressed(self.turn_of(repo, &info.branch).is_some())
                .tooltip(format!(
                    "Take it as stacked on {onto} from where it is now. Pick another branch with Switch target"
                ))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.act(repo, info.clone(), cx))),
        )
    }

    /// The ways on for one whose parent is gone: put on another, and for a local pull request also no longer one.
    fn parent_gone_buttons(&self, repo: usize, info: &BranchInfo, cx: &mut Context<Self>) -> Vec<Button> {
        let BranchState::ParentGone { onto, .. } = &info.state else { return Vec::new() };
        let Some(gone) = &info.facts.parent_gone else { return Vec::new() };
        let busy = self.turn_of(repo, &info.branch).is_some();
        let put = info.clone();
        let mut out = vec![
            button("put-on", format!("Put on {onto}"))
                .icon(Icon::Branch)
                .when(gone.landed, |b| b.primary())
                .when(!gone.landed, |b| b.outlined())
                .small()
                .max_w(BRANCH_W)
                .pressed(busy)
                .tooltip(match gone.landed {
                    true => format!("{onto} has all it was built on, so only its own commits go there"),
                    false => "What it does is shown first. Pick another branch with Switch target".into(),
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.act(repo, put.clone(), cx))),
        ];
        let above = offers::untracked_with(&self.branches_of(repo), &info.branch);
        if let Some(above) = above.filter(|_| info.pr.as_ref().is_none_or(|p| p.state != PrState::Open)) {
            let branch = info.branch.clone();
            let also = match above.len() {
                0 => String::new(),
                n => format!(", and of {n} above it"),
            };
            out.push(
                button("untrack", "Remove local pull request")
                    .icon(Icon::Delete)
                    .outlined()
                    .small()
                    .pressed(busy)
                    .tooltip(format!(
                        "Removes its title and description here{also}. The branch and its commits stay"
                    ))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let (branch, above) = (branch.clone(), above.clone());
                        this.stack_op(repo, StackOp::Untrack { branch, above }, cx)
                    })),
            );
        }
        out
    }

    pub(in crate::app) fn stack_push_pick(
        &self,
        repo: usize,
        branch: &str,
    ) -> Option<super::super::split::Pick> {
        let push = offers::stack_push(&self.branches_of(repo), branch)?;
        let names = push.going.join(", ");
        let opened = match push.opens {
            0 => String::new(),
            n => format!(
                "; opens {n} pull request{}, each onto the branch under it",
                murdock_core::text::plural(n)
            ),
        };
        let (label, top) = (push.label(), push.top);
        Some(super::super::split::Pick::new(
            label,
            format!("Every branch of the stack with something to send, up to {top}: {names}{opened}"),
            Icon::Push,
            move |this, _, cx| {
                this.propose(repo, super::super::flowcard::Work::PushStack { top: top.clone() }, cx)
            },
        ))
    }

    /// Whether what is on the page is the repository's trunk, which has no commits of its own to land.
    pub(in crate::app) fn is_trunk(&self, repo: usize, c: &Change) -> bool {
        let local = c.local.as_ref().zip(self.repos.get(repo).and_then(|r| r.branch.as_ref()));
        local.is_some_and(|(l, st)| l.branch == st.trunk)
    }

    /// The way to what is not committed, which is in no diff here and no commit.
    fn uncommitted_way(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let branch = c.branch().filter(|_| c.uncommitted > 0)?.to_string();
        let key = DetailKey::Uncommitted { repo: self.reading.detail_repo()?, branch };
        let says = uncommitted(c.uncommitted);
        let row = super::side::Line::new(says.clone()).pressed(t, "code-uncommitted", says);
        let row = row
            .tip("Read work not included in this diff")
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(key.clone(), cx)));
        Some(row.into_any_element())
    }

    /// How much it changes and where, each line the way into the code.
    pub(in crate::app) fn code_group(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        use super::side::{Line, side_group_with};
        let uncommitted = self.uncommitted_way(c, t, cx);
        if c.files == 0 {
            return uncommitted.map(|way| side_group_with(t, "Code", None).child(way));
        }
        let row = |id: SharedString, label: SharedString, added: usize, removed: usize, files: usize| {
            Line::new(label.clone())
                .trail(
                    div().flex().gap_3().child(counts(t, added, removed)).child(
                        div()
                            // grid: the files column, wide enough for "999 files".
                            .w(px(60.))
                            .text_right()
                            .text_color(t.text_muted)
                            .child(format!("{files} file{}", plural(files))),
                    ),
                )
                .pressed(t, id, label)
        };
        let label = |s: &str| div().pt_2().typeset(t, Role::Meta).child(select::label(s.to_string()));
        let view = button("view-code", "View code")
            .small()
            .tone(Tone::Accent)
            .tooltip("Read the diff, and comment on its lines")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reading.open_files(cx)));
        // The whole change first, its counts in the column every row below keeps them in.
        let all = row("all-changes".into(), "All changes".into(), c.added, c.removed, c.files)
            .tip("Read the diff, and comment on its lines")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reading.open_files(cx)));
        let mut group = side_group_with(t, "Code", Some(super::hung(view))).child(all).children(uncommitted);

        if let Some(of) = self.reading.detail_key.clone().filter(|_| c.kind.is_none() && c.kinds.len() > 1) {
            group = group.child(label("By kind")).children(c.kinds.iter().copied().map(|(kind, n)| {
                let key = DetailKey::kind_of(&of, kind);
                row(kind.key().into(), kind.label().into(), n.added, n.removed, n.files).on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.go_in_place(key.clone(), cx)),
                )
            }));
        }

        if let Some(section) = self.reading.detail_view.ide.section() {
            let mut areas: Vec<(String, usize, usize, usize)> = Vec::new();
            for f in &section.files {
                let parts: Vec<&str> = f.path.split('/').collect();
                let area = match parts.len() {
                    0 | 1 => "(top level)".to_string(),
                    2 => parts[0].to_string(),
                    _ => format!("{}/{}", parts[0], parts[1]),
                };
                match areas.iter_mut().find(|a| a.0 == area) {
                    Some(a) => {
                        a.1 += f.added;
                        a.2 += f.removed;
                        a.3 += 1;
                    }
                    None => areas.push((area, f.added, f.removed, 1)),
                }
            }
            areas.sort_by_key(|a| std::cmp::Reverse(a.1 + a.2));
            let more = areas.len().saturating_sub(6);
            group = group.child(label("Where")).children(areas.into_iter().take(6).map(|(area, a, r, n)| {
                row(format!("area-{area}").into(), area.into(), a, r, n)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.reading.open_files(cx)))
            }));
            if more > 0 {
                group = group.child(
                    div()
                        .py_1()
                        .typeset(t, Role::Meta)
                        .child(select::label(format!("and {more} more area{}", plural(more)))),
                );
            }
        }
        Some(group)
    }

    pub(in crate::app) fn change_bits(&self, d: &Change, t: &Theme, cx: &mut Context<Self>) -> ChangeBits {
        let session = self.detail_session();
        let repo = self.reading.detail_repo().unwrap_or(0);
        let host =
            session.as_ref().map(|s| s.forge.kind().label().to_string()).unwrap_or_else(|| "the host".into());
        let on_trunk = self.is_trunk(repo, d);
        let local_repo = self.repos.get(repo).is_some_and(|r| r.session.local_only());
        let not_known = d.pr.is_none() && d.branch().is_some_and(|b| self.pr_not_known(repo, b));
        let no_origin = self.repos.no_origin(repo);
        let push = self.push_view(repo, d);
        let rows_unpushed = self.unpushed(repo, d);
        let row = self.row_of_page(repo, d);
        let new = row.as_ref().map(|r| r.facts.new.as_slice()).unwrap_or_default();
        let first = self.first_of_page(repo, d, row.as_ref());
        let ctx = BitsCtx {
            repo,
            on_trunk,
            local_repo,
            no_origin,
            not_known,
            host,
            rows_unpushed,
            push,
            new,
            first,
        };
        let at = self.crumb_at(d.pr.as_ref().map(|p| p.id));
        let mut meta_row = self.reading.bits_headline(at, &ctx, d, t, cx);

        let mut bar = Buttons::default();
        if d.pr.as_ref().is_some_and(|pr| pr.draft) {
            bar.says(
                pill("draft", Tone::Neutral)
                    .icon(Icon::PrDraft)
                    .tooltip("Marked on the host as not ready for review"),
            );
        }
        if let Some(el) = self.hop_back_button(repo, d, cx) {
            bar.second(Keep::Second, el);
        }
        if ctx.no_origin && d.local.is_some() {
            let add = button("add-origin", "Add origin…")
                .small()
                .outlined()
                .tooltip("In Settings: where this repository is pushed to. Nothing is pushed by it")
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.open_origin_form(repo, window, cx)
                }));
            bar.act(add);
        }
        meta_row = self.bits_trunk(meta_row, &mut bar, &ctx, d, cx);
        meta_row = self.bits_branch(meta_row, &mut bar, &ctx, d, t, cx);
        meta_row = self.bits_request(meta_row, &mut bar, &ctx, d, t, cx);
        self.bits_tail(&mut bar, &ctx, d, cx);
        ChangeBits {
            facts: meta_row,
            actions: bar.primary.into_iter().chain(bar.secondary).collect(),
            #[cfg(test)]
            named: bar.named,
        }
    }

    fn bits_trunk(
        &self,
        mut meta_row: Div,
        bar: &mut Buttons,
        ctx: &BitsCtx,
        d: &Change,
        cx: &mut Context<Self>,
    ) -> Div {
        let repo = ctx.repo;
        let on_trunk = ctx.on_trunk;
        let local_repo = ctx.local_repo;
        if on_trunk && !local_repo {
            let n = d.commits.len();
            meta_row = meta_row.child(pill(if n == 0 { "up to date" } else { "not pushed" }, Tone::Neutral));
            if let Some(branch) = d.local.as_ref().filter(|_| n > 0).map(|l| l.branch.clone()) {
                bar.act(
                    button("push-trunk", "Push")
                        .icon(Icon::Push)
                        .primary()
                        .small()
                        .tooltip(format!(
                            "Send these commits to origin/{branch}. A plain push: if origin has \
                             moved, pull it first — trunk is never written over"
                        ))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.stack_op(repo, StackOp::PushTrunk(branch.clone()), cx)
                        })),
                );
            }
        }
        meta_row
    }

    fn bits_branch(
        &self,
        mut meta_row: Div,
        bar: &mut Buttons,
        ctx: &BitsCtx,
        d: &Change,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let repo = ctx.repo;
        let on_trunk = ctx.on_trunk;
        let local_repo = ctx.local_repo;
        let host = &ctx.host;
        if let Some(l) = &d.local.as_ref().filter(|_| !on_trunk) {
            if l.parent.is_none() {
                meta_row = meta_row.child(pill("no destination chosen", Tone::Neutral));
            }
            let row = self.info_of(repo, &l.branch).map(|i| &i.state);
            if l.needs_restack || row == Some(&BranchState::NeedsUpdate) {
                meta_row = meta_row.child(pill("needs restack", Tone::Warning));
            }
            if let Some(st) = self
                .repos
                .get(repo)
                .and_then(|r| r.branch.as_ref())
                .filter(|st| st.branch == l.branch && st.dirty > 0)
            {
                meta_row = meta_row.child(meta(t, format!("{} · not in this diff", uncommitted(st.dirty))));
            }
            // What is gone is no target. The ⋯ menu has Switch target.
            let gone = matches!(row, Some(BranchState::ParentGone { .. }));
            if let Some(parent) = l.parent.as_ref().filter(|_| !gone) {
                let branch = l.branch.clone();
                bar.second(
                    Keep::Second,
                    button("stack-on", format!("onto {parent}"))
                        .small()
                        .max_w(BRANCH_W)
                        .mono()
                        .tooltip(
                            "Destination · click to pick another: the branches this one was \
                             cut from, trunk, and my other branches",
                        )
                        .raises()
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.stack_on_menu(repo, &branch, window, cx)
                        })),
                );
            }
            let branch = l.branch.clone();
            let finish = self.info_of(repo, &l.branch).cloned();
            let lands_on = finish.as_ref().and_then(|i| i.lands_on.clone());
            let landed = finish.as_ref().is_some_and(|i| i.facts.landed && i.state == BranchState::Merged);
            if l.branch.starts_with("origin/") {
                meta_row = meta_row.child(
                    pill("only on origin", Tone::Info)
                        .tooltip("This clone has no branch of that name; check it out to work on it"),
                );
            } else if landed && let Some(info) = finish {
                let trunk = self.repos.trunk_of(repo).unwrap_or_default();
                meta_row = meta_row.child(pill(format!("merged into {trunk}"), Tone::Success).read());
                bar.act(
                    button("delete-branch", "Delete branch")
                        .icon(Icon::Delete)
                        .primary()
                        .small()
                        .tooltip(format!(
                            "{trunk} already has everything on {branch}: delete the branch, and the worktree \
                             holding it if nothing in it is uncommitted"
                        ))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.delete_branch(repo, &info, info.branch.clone(), cx)
                        })),
                );
            } else if let Some(trunk) = lands_on {
                bar.act(
                    button("land", murdock_core::stack::land_label(&trunk))
                        .icon(Icon::Merge)
                        .primary()
                        .small()
                        .tooltip(format!(
                            "Put {branch} on {trunk} — rebased first if {trunk} has moved — and push {trunk}, \
                             with no pull request. A plain push: {trunk} is never written over. The branch and \
                             its clean worktree go after; Create PR is in the ⋯ menu"
                        ))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.stack_op(repo, StackOp::Land(branch.clone()), cx)
                        })),
                );
            } else {
                let info = self.info_of(repo, &l.branch).filter(|_| !ctx.not_known);
                // It moves first: a push sends it as it is.
                let moves = info.is_some_and(|i| i.state == BranchState::NeedsUpdate);
                let mut left: Vec<Button> =
                    info.and_then(|i| self.retrack_button(repo, i, cx)).into_iter().collect();
                let gone = info.map(|i| self.parent_gone_buttons(repo, i, cx)).unwrap_or_default();
                let nowhere = !gone.is_empty();
                left.extend(gone);
                let first = moves || !left.is_empty();
                if let Some(parent) = l.parent.as_ref().filter(|_| moves) {
                    match self.repos.rebase_here(repo).filter(|_| self.moves_here(repo, &l.branch)) {
                        Some(says) => {
                            let begun = pill(Unfinished::Rebase.short(), Tone::Warning).read();
                            meta_row = meta_row.child(begun.tooltip(says));
                        }
                        None => {
                            let tip = format!("{parent} moved: put this branch on where it is now");
                            let restack = self.restack_button(repo, &l.branch, tip, cx);
                            let menu = self.menu_items(MenuFor::Change);
                            let in_menu = menu.iter().any(|(_, a)| matches!(a, MenuAct::Restack { .. }));
                            bar.act_or_menu(restack, in_menu);
                        }
                    }
                }
                left.into_iter().for_each(|b| bar.act(b));
                match (&l.parent, offers::wait_below(&self.branches_of(repo), &l.branch)) {
                    // What puts that right is over the list: another try asks nobody.
                    _ if ctx.not_known && local_repo => {}
                    _ if ctx.not_known => bar.act(
                        button("ask-again", "Retry")
                            .icon(Icon::Refresh)
                            .small()
                            .tooltip("Ask the host again whether it has a pull request")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_again(cx))),
                    ),
                    _ if matches!(row, Some(BranchState::Conflict | BranchState::Merged)) => {}
                    (None, _) if self.info_of(repo, &l.branch).is_none() => bar.act(
                        button("new-pr", "Create PR")
                            .icon(Icon::PrLocal)
                            .primary()
                            .small()
                            .max_w(BRANCH_W)
                            .pressed(self.turn_of(repo, &l.branch).is_some())
                            .tooltip(format!("Pick {branch}'s destination; a branch here stays local"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.new_pr_read(repo, branch.clone(), window, cx)
                            })),
                    ),
                    (None, _) => {
                        let info = self.info_of(repo, &l.branch);
                        let onto: Vec<String> = info.map(|i| i.destinations.clone()).unwrap_or_default();
                        let on_host = info.is_some_and(|i| offer::opens_on_host(i, local_repo));
                        let busy = self.turn_of(repo, &l.branch).is_some();
                        let new = offer::new_pr_button("new-pr", &l.branch, &onto, on_host, busy).primary();
                        let new = if on_host { self.push_drawn(new, repo, &l.branch) } else { new };
                        bar.act(new.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.new_pr_for(repo, &branch, &onto, on_host, window, cx)
                        })))
                    }
                    // A push would open it onto what is gone.
                    (Some(_), _) if local_repo || nowhere => {}
                    (Some(_), _) if matches!(ctx.first, Some(First::Own(Op::Pull { .. }))) => {
                        let behind = matches!(row, Some(BranchState::Behind { .. }));
                        bar.act(self.pull_button(repo, &l.branch, behind, cx));
                    }
                    (Some(_), Some(wait)) => {
                        if matches!(wait, offers::Wait::NotPushed(_))
                            && let Some(pick) = self.stack_push_pick(repo, &l.branch)
                        {
                            let run = pick.run.clone();
                            let push = button("push-stack", pick.label)
                                .icon(Icon::Push)
                                .when(!first, |b| b.primary())
                                .small()
                                .tooltip(pick.says);
                            bar.act(self.push_drawn(push, repo, &l.branch).on_click(
                                cx.listener(move |this, _: &ClickEvent, window, cx| run(this, window, cx)),
                            ));
                        }
                        let stuck = wait.branch().to_string();
                        meta_row = meta_row.child(
                            pill(format!("waits for {stuck}"), Tone::Warning)
                                .read()
                                .max_w(BRANCH_W)
                                .tooltip(wait.why()),
                        );
                        let open = stuck.clone();
                        bar.second(
                            Keep::Second,
                            button("open-stuck", format!("Open {stuck}"))
                                .small()
                                .max_w(BRANCH_W)
                                .tooltip(wait.hint())
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    let key = match this.info_of(repo, &open) {
                                        Some(info) => DetailKey::of_info(repo, info),
                                        None => DetailKey::Draft { repo, branch: open.clone() },
                                    };
                                    this.go_in_place(key, cx)
                                })),
                        );
                    }
                    (Some(parent), None) => {
                        let also = self.push_also_updates(repo, &l.branch);
                        let mut says =
                            format!("Push {} to {host} and open its pull request onto {parent}", l.branch);
                        if !also.is_empty() {
                            says.push_str(&format!(
                                ". {} below it has commits origin does not have yet; they go up with it",
                                also.join(" and ")
                            ));
                            meta_row = meta_row.child(
                                pill(format!("push also updates {}", also.join(", ")), Tone::Info).read(),
                            );
                        }
                        let picks = self.stack_push_pick(repo, &l.branch).into_iter().collect();
                        let main = button("push-local", "Push & create PR")
                            .icon(Icon::Push)
                            .when(!first, |b| b.primary())
                            .small()
                            .tooltip(says)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                let parent = this.info_of(repo, &branch).and_then(|i| i.parent.clone());
                                this.submit_local(repo, (branch.clone(), parent), false, cx)
                            }));
                        let main = self.push_drawn(main, repo, &l.branch);
                        let pushing = self.turn_of(repo, &l.branch).is_some();
                        bar.name(&main);
                        let (el, instead) = self.split("push-local-split", main, picks, pushing, cx);
                        bar.act_drawn(el, instead);
                    }
                }
            }
        }
        meta_row
    }

    fn bits_request(
        &self,
        mut meta_row: Div,
        bar: &mut Buttons,
        ctx: &BitsCtx,
        d: &Change,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let repo = ctx.repo;
        if let Some(pr) = &d.pr {
            let row = self.row_of_page(repo, d);
            let info = row.as_ref();
            let state = info.map(|i| i.state.clone());
            let forced = info.is_some_and(|i| i.facts.rewrites);
            let label = info.and_then(|i| i.action_label(self.sync_how(repo)));
            let branch = pr.source_branch.clone();
            let in_menu = |is: &dyn Fn(&MenuAct) -> bool| {
                self.menu_items(MenuFor::Change).iter().any(|(_, act)| is(act))
            };
            let open = pr.state == PrState::Open;
            let parent_landed = open
                .then(|| self.info_of(repo, &pr.destination_branch))
                .flatten()
                .filter(|_| {
                    let own = info.map(|i| &i.state);
                    !matches!(own, Some(BranchState::Conflict | BranchState::ParentGone { .. }))
                })
                .filter(|p| offers::went_in(p))
                .map(|p| p.branch.clone());
            // Marking a draft ready waits for nothing, so what else it waits for stands second there, where Merge would.
            // Whether it is a draft its page may know before its row does.
            let late_draft = pr.draft && matches!(state, Some(BranchState::Outdated { .. }));
            // Where its parent moved as it merged, the way on is first.
            let push_second =
                late_draft || parent_landed.is_some() && info.is_some_and(|i| i.moved_on().is_some());
            let mut second = None;
            match state {
                Some(state) if let Some(ahead) = state.unsent() => {
                    let also = self.push_also_updates(repo, &branch);
                    let mut says = match forced {
                        true => format!(
                            "Force push: origin/{branch} is not in this branch's history any more, so what it \
                             holds is replaced by these commits (with a lease, so nobody else's push is lost)"
                        ),
                        false => "Push the new commits".to_string(),
                    };
                    if !also.is_empty() {
                        says.push_str(&format!(
                            ". {} below has commits origin does not have yet; they go up with it",
                            also.join(" and ")
                        ));
                        meta_row = meta_row
                            .child(pill(format!("push also updates {}", also.join(", ")), Tone::Info).read());
                    }
                    if forced {
                        says.push_str(&news(ctx.new));
                    }
                    let takes = d.words.as_ref().and_then(|w| w.goes());
                    if let Some(what) = &takes {
                        says.push_str(&format!(". The new {what} goes out with it"));
                    }
                    let takes = takes.map(|what| match what.contains(" and ") {
                        true => " + new text".to_string(),
                        false => format!(" + {what}"),
                    });
                    let picks = self.stack_push_pick(repo, &branch).into_iter().collect();
                    let pushing = self.turn_of(repo, &branch).is_some();
                    let main = button(
                        "push",
                        match forced {
                            true => "Force push".to_string(),
                            false => match (label, &takes) {
                                (_, Some(_)) => "Push".to_string(),
                                (Some(label), None) => label,
                                (None, None) => format!("Push {}", commit_count(ahead)),
                            },
                        } + &takes.unwrap_or_default(),
                    )
                    .icon(Icon::Push)
                    .when(!push_second, |b| b.primary())
                    .small()
                    .tooltip(says)
                    .on_click(cx.listener({
                        let branch = branch.clone();
                        move |this, _: &ClickEvent, _, cx| {
                            this.submit_local(repo, (branch.clone(), None), false, cx)
                        }
                    }));
                    let main = self.push_drawn(main, repo, &branch);
                    if push_second {
                        second = Some((main, picks));
                    } else {
                        bar.name(&main);
                        let (el, instead) = self.split("push-split", main, picks, pushing, cx);
                        bar.act_drawn(el, instead);
                    }
                }
                Some(state @ (BranchState::RemoteChanged | BranchState::Behind { .. })) => {
                    let behind = matches!(state, BranchState::Behind { .. });
                    let only = info.map(|i| i.origin_only.as_slice()).unwrap_or_default();
                    let mut authors: Vec<&str> = Vec::new();
                    for c in only {
                        if !authors.contains(&c.author.as_str()) {
                            authors.push(&c.author);
                        }
                    }
                    let said = match (only.len(), authors.as_slice()) {
                        (0, _) => "origin has commits not here".to_string(),
                        (n, [one]) => format!("origin has {} not here · {one}", commit_count(n)),
                        (n, _) => {
                            format!("origin has {} not here · {} authors", commit_count(n), authors.len())
                        }
                    };
                    let listed = only
                        .iter()
                        .map(|c| {
                            format!(
                                "{} {} · {} · {}",
                                c.short(),
                                c.message.subject,
                                c.author,
                                crate::when::ago(&c.date)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let mut p = pill(said, Tone::Warning).read();
                    if !listed.is_empty() {
                        p = p.tooltip(match behind {
                            true => format!("{listed}\n\nPull brings these here; Force push drops them from origin"),
                            false => format!(
                                "Not pushed from this repository:\n{listed}\n\nPull brings these here and keeps my \
                                 commits; Force push drops them from origin"
                            ),
                        });
                    }
                    meta_row = meta_row.child(p);
                    bar.act(self.pull_button(repo, &branch, behind, cx));
                    let over = button("push-over", "Force push")
                        .icon(Icon::Push)
                        .small()
                        .tooltip(format!("Replace what origin/{branch} holds with my commits"));
                    bar.second(
                        Keep::Second,
                        self.push_drawn(over, repo, &branch).on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.stack_op(repo, StackOp::PushOver(branch.clone()), cx)
                            },
                        )),
                    );
                }
                Some(BranchState::ParentGone { .. }) => {
                    let buttons = info.map(|i| self.parent_gone_buttons(repo, i, cx));
                    buttons.into_iter().flatten().for_each(|b| bar.act(b));
                }
                _ => {}
            }
            let id = pr.id;
            if !open {
                let tone = if pr.state == PrState::Merged { Tone::Success } else { Tone::Neutral };
                let said = match pr.state {
                    PrState::Merged => "merged",
                    PrState::Declined | PrState::Superseded | PrState::Open | PrState::Unknown => "declined",
                };
                meta_row = meta_row.child(pill(said, tone));
            }
            let review = |r: Review, tone: Tone, style: ButtonStyle, tooltip: &'static str| {
                button(r.label(), if r == Review::Approve { "Approve" } else { "Unapprove" })
                    .room_for(["Approve", "Unapprove"])
                    .style(style)
                    .small()
                    .tone(tone)
                    .tooltip(tooltip)
                    .disabled_because(self.repos.denied(repo, Action::Approve))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| match r {
                        Review::Approve => this.approve_or_open(window, cx),
                        _ => this.review(repo, id, r, cx),
                    }))
            };
            let theirs = open && !pr.author_is_me;
            if theirs && pr.approved_by_me() {
                bar.act(review(Review::Unapprove, Tone::Neutral, ButtonStyle::Ghost, "Withdraw my approval"));
            } else if theirs {
                bar.act(review(
                    Review::Approve,
                    Tone::Accent,
                    ButtonStyle::Outlined,
                    "Approve the pull request",
                ));
            }
            if let Some(el) = self.submit_review_button(d, cx) {
                bar.act_first(el);
            }
            let previewing = self.running.merge.as_ref().is_some_and(|m| m.repo == repo && m.id == id);
            let read_problem = self.repos.get(repo).and_then(|r| match &r.read.state {
                Load::Failed(error) => Some(format!("Branch status failed: {error}")),
                Load::Loading => Some("Checking branch status".to_string()),
                Load::Ready(_) if r.read.reading == Reading::OutdatedByWrite => {
                    Some("Refreshing branch status after a change".to_string())
                }
                Load::Ready(_) => None,
            });
            let stuck = info.filter(|_| open).and_then(|i| {
                // The line under the title says a conflict (`verdict_of`), and the chip before what is not here.
                let said = matches!(
                    i.state,
                    BranchState::Unpushed { .. }
                        | BranchState::Unmergeable { .. }
                        | BranchState::RemoteChanged
                        | BranchState::Behind { .. }
                );
                Some((i.branch.clone(), said, blocked(&i.state, (&i.branch, &pr.destination_branch))?))
            });
            let waits = info.and_then(|i| unmerged(&i.state, (&i.branch, &pr.destination_branch)));
            let outdated = open && matches!(info.map(|i| &i.state), Some(BranchState::Outdated { .. }));
            let below = open.then(|| self.info_of(repo, &pr.destination_branch)).flatten();
            let declined = below.filter(|p| p.state == BranchState::Declined).and_then(|p| p.pr.as_ref());
            if let Some(on) = declined {
                meta_row =
                    meta_row.child(pill(format!("#{} was declined", on.id), Tone::Warning).read().tooltip(
                        format!("This goes to {}, whose pull request was declined", on.source_branch),
                    ));
            }
            if let Some(words) = self.run_head(repo, id, t) {
                bar.says(words);
                self.stop_button(repo, cx).into_iter().for_each(|stop| bar.act(stop));
            }
            // Each of these rebases, and git has one unfinished here.
            let moves = parent_landed.is_some()
                || outdated
                || stuck.as_ref().is_some_and(|(_, _, b)| b.restack.is_some());
            let rebasing =
                self.repos.rebase_here(repo).filter(|_| moves && self.moves_here(repo, &pr.source_branch));
            let sent = self.merging(repo, id);
            if sent {
                let says = div().typeset(t, Role::Small).text_color(t.text_muted).whitespace_nowrap();
                bar.says(says.child(crate::select::label("Merging…")));
            }
            let merging = sent || self.cards.run_of(repo, id).is_some_and(|r| r.going());
            if open && !merging {
                let mut merge_reason = None;
                let late = late_draft && read_problem.is_none() && parent_landed.is_none();
                if let Some(problem) = read_problem {
                    merge_reason = Some(problem.clone());
                    meta_row = meta_row.child(pill(problem, Tone::Danger).read());
                } else if let Some(says) = rebasing {
                    let begun = pill(Unfinished::Rebase.short(), Tone::Warning).read();
                    meta_row = meta_row.child(begun.tooltip(says.clone()));
                    merge_reason = Some(says);
                } else if let Some(parent) = parent_landed {
                    merge_reason = Some(format!("{parent} merged; restack onto where it went first"));
                    meta_row = meta_row.child(pill(format!("{parent} merged"), Tone::Warning).read());
                    let restack = info.filter(|i| i.facts.local).map(|_| {
                        button("restack", "Restack")
                            .icon(Icon::Refresh)
                            .primary()
                            .small()
                            .tooltip(format!(
                                "Retire {parent}, move this onto what it merged into, rebase and push"
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.catch_up(repo, Some(parent.clone()), None, None, cx)
                            }))
                    });
                    restack.into_iter().for_each(|b| bar.act(b));
                } else if let Some((branch, said, b)) = stuck {
                    merge_reason = waits;
                    if !said {
                        meta_row = meta_row.child(pill(b.says, b.tone).read());
                    }
                    if let Some(tip) = b.restack {
                        let restack = self.restack_button(repo, &branch, tip, cx);
                        let in_menu = in_menu(&|act| matches!(act, MenuAct::Restack { .. }));
                        bar.act_or_menu(restack, in_menu);
                    }
                    let left = info.and_then(|i| self.retrack_button(repo, i, cx));
                    left.into_iter().for_each(|b| bar.act(b));
                } else if outdated {
                    // The page's own line says of what, and has its button (`newer_line`).
                    merge_reason = waits.filter(|_| !late);
                }
                let conflicted = info.is_some_and(|i| i.clashes_with().is_some());
                if conflicted
                    && self.t3_thread(repo, &pr.source_branch).is_some()
                    && let Some(target) = self.reading.change_target()
                {
                    let running = self.agents.resolving(&target);
                    bar.act(
                        button("resolve-in-t3", if running { "Resolve in T3…" } else { "Resolve in T3" })
                            .room_for(["Resolve in T3…"])
                            .small()
                            .disabled(running)
                            .tooltip(match running {
                                true => "The T3 thread that made the branch is resolving it",
                                false => "Hand the conflict to the T3 Code thread that made the branch: it rebases onto the destination, resolves, runs the checks, and does not push",
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.resolve_in_t3(target.clone(), cx)
                            })),
                    );
                }
                let draft = pr.draft && (late || merge_reason.is_none());
                if draft && merge_reason.is_none() {
                    merge_reason = Some("A draft; mark it ready for review before merging".into());
                }
                let to_ask = self.still_to_ask(repo, id);
                if pr.author_is_me && (draft || !pr.draft && !to_ask.is_empty()) {
                    let names = murdock_core::stack::asked::names_of(&to_ask);
                    if !draft {
                        bar.says(pill("not asked yet", Tone::Warning).no_dot());
                    }
                    let label = murdock_core::stack::asked::ready_label(draft, &to_ask);
                    let (mut tip, denied) = match (draft, to_ask.is_empty()) {
                        (true, true) => (
                            "Take the pull request out of draft so reviewers are asked".into(),
                            Action::Draft,
                        ),
                        (true, false) => (
                            format!("Take the pull request out of draft and ask {names} to review it"),
                            Action::Draft,
                        ),
                        (false, _) => (
                            format!("It was marked ready somewhere else. Ask {names} to review it"),
                            Action::Reviewers,
                        ),
                    };
                    if draft && info.is_some_and(|i| i.facts.unpushed) {
                        tip.push_str(". They see what is pushed");
                    }
                    let ready = button("ready", label)
                        .icon(Icon::PrOpen)
                        .primary()
                        .small()
                        .max_w(BRANCH_W)
                        .tooltip(tip)
                        .disabled_because(self.repos.denied(repo, denied))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_pr_draft(repo, id, false, cx)
                        }));
                    let in_menu = in_menu(&|act| matches!(act, MenuAct::Draft { draft: false, .. }));
                    bar.act_or_menu(ready, in_menu);
                }
                if merge_reason.is_none() {
                    merge_reason = self.repos.denied(repo, Action::Merge);
                }
                let blocked = merge_reason.is_some();
                let ready = self.verdict_of(d).is_some_and(|v| v.says == READY);
                let n = self.home.merge_len(repo, &pr.source_branch);
                let suggest = !blocked && pr.author_is_me && ready && n == 1;
                let stacked = n > 1 && self.stack_merges_on(repo);
                let face = match stacked {
                    true => many_face(n),
                    false if n == 1 => one_face(pr.id),
                    false => "Merge".to_string(),
                };
                if n > 1 && !stacked && merge_reason.is_none() {
                    merge_reason = Some(format!(
                        "It sits on {} other pull request{} of yours. Set up stack merges to land them together, bottom first",
                        n - 1,
                        plural(n - 1)
                    ));
                }
                let card = stacked && !blocked;
                let mut merge = button("merge", face)
                        .icon(Icon::Merge)
                        .room_for(self.merge_faces(repo, pr))
                        .style(if suggest { ButtonStyle::Primary } else { ButtonStyle::Outlined })
                        .selected(previewing && !blocked)
                        .small()
                        .disabled(blocked)
                        .when(!card, |b| {
                            b.tooltip(merge_reason.unwrap_or_else(|| {
                                let held = (!suggest).then(|| self.merge_held(d)).flatten();
                                match held {
                                    Some(why) => format!("{why}. Preview the merge; nothing lands until you confirm"),
                                    None => "Preview the merge: strategy and commit message; nothing lands until you confirm".into(),
                                }
                            }))
                        })
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.reading.merge_hover.shut(cx);
                            this.open_merge_preview(cx)
                        }));
                if let Some((button, picks)) = second {
                    bar.name(&button);
                    let busy = self.turn_of(repo, &pr.source_branch).is_some();
                    let (el, instead) = self.split("second-split", button, picks, busy, cx);
                    bar.act_drawn(el, instead);
                } else if pr.author_is_me {
                    let in_menu = in_menu(&|act| matches!(act, MenuAct::MergePreview));
                    bar.name(&merge);
                    let instead = merge.stand().filter(|_| !in_menu).map(Entry::instead);
                    let merge = match card {
                        true => self.stack_card_trigger(repo, &pr.source_branch, merge, t, cx),
                        false => merge.into_any_element(),
                    };
                    bar.act_drawn(merge, instead);
                }
            }
        }
        meta_row
    }

    fn bits_tail(&self, bar: &mut Buttons, ctx: &BitsCtx, d: &Change, cx: &mut Context<Self>) {
        let host = &ctx.host;
        let url = d.pr.as_ref().and_then(|p| p.url.clone());
        // A local pull request is on no page of a host.
        let draft = || self.link_to(ctx.repo, None, d.local.as_ref().map(|l| l.branch.as_str()));
        if let Some(link) = url.clone().or_else(draft) {
            let says = match url {
                Some(_) => "Copy the pull request's link".to_string(),
                None => format!("Copy the link. It opens this in {NAME}"),
            };
            let (tick, copied) = self.reading.link_copied;
            let (shown, under) = if copied { (Icon::Check, Icon::Copy) } else { (Icon::Copy, Icon::Check) };
            bar.second(
                Keep::Spare,
                button("copy-pr-link", "")
                    .icon(shown)
                    .swap_from(under, tick)
                    .small()
                    .tooltip(if copied { "Copied".into() } else { says })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.copy_text("the link", link.clone(), cx);
                        let tick = this.reading.link_copied.0 + 1;
                        this.reading.link_copied = (tick, true);
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                            let _ = this.update(cx, |this, cx| {
                                if this.reading.link_copied == (tick, true) {
                                    this.reading.link_copied = (tick + 1, false);
                                    crate::frames::notify(cx);
                                }
                            });
                        })
                        .detach();
                        crate::frames::notify(cx);
                    })),
            );
        }
        if let Some(url) = url {
            bar.second(
                Keep::Spare,
                button("open-in-browser", "")
                    .icon(Icon::External)
                    .small()
                    .tooltip(format!("Open in the browser ({host})"))
                    .on_click(move |_: &ClickEvent, _, cx| cx.open_url(&url)),
            );
        }
        if !self.menu_items(MenuFor::Change).is_empty() {
            bar.second(
                Keep::Menu,
                button("more", "").icon(Icon::More).small().tooltip("More actions").raises().on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        let entries = this.strip_menu();
                        this.raise_entries(crate::popup::pressed(window), entries, window, cx);
                        crate::frames::notify(cx);
                    }),
                ),
            );
        }
    }
}

impl crate::app::state::OnScreen {
    pub(super) fn kind_counts(&self, d: &Change, t: &Theme, cx: &mut Context<Main>) -> Stateful<Div> {
        let of = self.detail_key.clone().filter(|_| d.kind.is_none() && d.kinds.len() > 1);
        let total = div()
            .id("counts")
            .role(gpui::Role::Group)
            .aria_label(format!("Lines: {} added, {} removed", d.added, d.removed))
            .child(both(
                t,
                select::read(format!("+{}", d.added)).beside(),
                select::read(format!("−{}", d.removed)).beside(),
            ));
        let Some(of) = of else { return total };
        let total = total.cursor_default().rule(Side::Bottom, Parts::Opens, t.text_muted).border_dashed();
        // grid: the rule takes no room, or the crumb's row stands a point taller than before the
        // page was read and the title moves when the read lands.
        let total = total.mb(px(-1.));
        let total = self.kinds_hover.owner(0, total);
        if self.kinds_hover.drawn(cx).is_none() {
            return total;
        }
        let card = div()
            .flex()
            .flex_col()
            .p_1()
            .min_w(px(200.))
            .type_size(Size::Meta)
            .child(div().px_2().py_1().text_color(t.text_muted).child(select::label("Lines by kind")))
            .children(d.kinds.iter().copied().map(|(kind, c)| {
                let of = of.clone();
                div()
                    .id(kind.key())
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.ghost_hover))
                    .on_click(cx.listener({
                        let key = DetailKey::kind_of(&of, kind);
                        move |this, _: &ClickEvent, _, cx| {
                            this.reading.kinds_hover.shut(cx);
                            this.go_in_place(key.clone(), cx)
                        }
                    }))
                    .child(
                        div()
                            .flex_1()
                            .text_color(t.text)
                            .rule(Side::Bottom, Parts::Opens, t.text_muted)
                            .border_dashed()
                            .child(kind.label()),
                    )
                    .child(counts(t, c.added, c.removed))
                    .child(div().text_color(t.text_muted).child(format!(
                        "{} file{}",
                        c.files,
                        plural(c.files)
                    )))
            }));
        total.child(hover_card(t, &self.kinds_hover, None, "kinds-card", card))
    }
}

/// About as long as `one_face`, so the room kept for both is no wider than either needs. Its card names them.
fn many_face(n: usize) -> String {
    format!("Merge {n} PRs")
}

fn one_face(id: u64) -> String {
    format!("Merge #{id}")
}

impl Main {
    /// The widest that Merge says on any page of this one's stack, also while it is not known whether it has one.
    fn merge_faces(&self, repo: usize, pr: &PullRequest) -> Vec<String> {
        let chain = self.stack_in_front().map(|line| line.all().to_vec()).unwrap_or_default();
        let last = chain.iter().filter_map(numbered).max().unwrap_or_default().max(pr.id);
        let unread = self.stacks_unread(repo);
        match self.stack_merges_on(repo) {
            _ if chain.len() < 2 && !unread => vec!["Merge".to_string()],
            true => vec![many_face(chain.len().max(2)), one_face(last)],
            false => vec![one_face(last)],
        }
    }

    fn stack_card_trigger(
        &self,
        repo: usize,
        target: &str,
        merge: impl IntoElement,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let target = target.to_string();
        let wanted = target.clone();
        let outer =
            div().id("merge-stack").child(merge).on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over {
                    this.read_stack_card(repo, &wanted, cx);
                }
            }));
        let shown = &self.reading.merge_hover;
        let outer = shown.owner(0, outer);
        if shown.drawn(cx).is_none() {
            return outer.into_any_element();
        }
        let held = self.reading.merge_card.as_ref().filter(|h| h.repo == repo && h.target == target);
        let data = match held {
            Some(h) => h.shown(|| self.stack_rows(repo, &target)),
            None => self.stack_rows(repo, &target),
        };
        let card = select::page(select::column::card("merge-stack"), crate::app::stackcard::card(t, &data));
        outer.child(hover_card(t, shown, None, "merge-stack-card", card)).into_any_element()
    }

    fn stack_rows(&self, repo: usize, target: &str) -> crate::app::stackcard::Data {
        let infos = self.home.infos(repo).unwrap_or_default();
        let chain = murdock_core::stack::merge::chain(&infos, target);
        let members: Vec<BranchInfo> =
            chain.iter().filter_map(|b| murdock_core::stack::merge::row_of(&infos, b).cloned()).collect();
        crate::app::stackcard::from_rows(&self.foot_of(repo, target), &members)
    }

    /// The branch that the stack of `target` goes into.
    pub(in crate::app) fn foot_of(&self, repo: usize, target: &str) -> String {
        use murdock_core::stack::merge::{chain, landing};
        let infos = self.home.infos(repo).unwrap_or_default();
        let trunk = self.repos.trunk_of(repo).unwrap_or_else(|| "trunk".to_string());
        landing(&infos, &chain(&infos, target), trunk)
    }
}

impl crate::app::state::OnScreen {
    fn bits_headline(
        &self,
        at: Option<String>,
        ctx: &BitsCtx,
        d: &Change,
        t: &Theme,
        cx: &mut Context<Main>,
    ) -> Div {
        let on_trunk = ctx.on_trunk;
        let subtitle = Main::crumb_names(t, &d.subtitle());
        let subtitle = match d.branch().map(str::to_string) {
            Some(branch) => {
                let copied = branch.clone();
                let (says, el) = (format!("Copy {branch}"), div().id("subtitle").min_w_0().rounded_sm());
                crate::ui::control_row(t, el.cursor_pointer().hover(|s| s.bg(t.ghost_hover)))
                    .named(gpui::Role::Button, Some(says.clone().into()))
                    .tip(says)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.copy_text("the branch", copied.clone(), cx)
                    }))
                    .child(subtitle)
                    .into_any_element()
            }
            None => subtitle.into_any_element(),
        };
        let mut meta_row = Main::crumb_row(t, at, Some(subtitle))
            .children(
                (!ctx.not_known)
                    .then(|| div().typeset(t, Role::Meta).child(select::read(d.author.clone()).beside())),
            )
            .child(self.kind_counts(d, t, cx));
        // What the refs say, with a push on its way laid over: never written into the read.
        match d.not_pushed(&ctx.push) {
            // The buttons go by the rows, which heard of it before this page was read again.
            NotPushed::No if ctx.push.0.is_empty() && ctx.rows_unpushed => {
                meta_row = meta_row.child(
                    pill("not pushed", Tone::Warning)
                        .tooltip("The branch here has commits the host does not have, and this page not yet"),
                )
            }
            NotPushed::No => {}
            NotPushed::Lines(ahead) => meta_row = meta_row.child(not_pushed(ahead, ctx.new)),
            NotPushed::Some => {
                meta_row = meta_row.child(
                    pill("not pushed", Tone::Warning)
                        .tooltip("This is the branch here: a push is on its way with some of these commits"),
                )
            }
        }
        if !d.commits.is_empty() && !on_trunk {
            let n = d.commits.len();
            let unpushed = d.commits.iter().filter(|r| d.commit_unpushed(r, &ctx.push)).count();
            let new = d.commits.iter().filter(|r| d.is_new(r)).count();
            let label = match (unpushed, new) {
                (0, 0) => format!("{n} commit{}", plural(n)),
                (0, new) => format!("{n} commit{} ({new} new)", plural(n)),
                (u, _) => format!("{n} commit{} ({u} not pushed)", plural(n)),
            };
            let tone = match (unpushed, new) {
                (0, 0) => Tone::Neutral,
                (0, _) => Tone::Accent,
                _ => Tone::Warning,
            };
            let tip = if n == 1 { "Read this commit" } else { "Read the first commit" };
            let pressed = div().id("commits-pill").debug_selector(|| "commits-pill".into());
            let pressed = pressed.role(gpui::Role::Button).aria_label(label.clone());
            let pressed = pressed.cursor_pointer().rounded(px(4.));
            meta_row = meta_row.child(
                control(t, pressed.hover(|s| s.opacity(0.8)))
                    .named(gpui::Role::Button, Some(label.clone().into()))
                    .on_click(
                        cx.listener(|this, ev: &ClickEvent, window, cx| this.press_count(ev, window, cx)),
                    )
                    .child(pill(label, tone))
                    .tip(tip),
            );
        }
        meta_row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Read, selector::Place};
    use crate::session::{Docs, DraftDetail};
    use murdock_core::review::{Scope, parse};
    use murdock_core::stack::{Facts, LocalPr, ParentGone, of_pull_request, state_of};
    use proptest::prelude::*;
    use proptest::strategy::ValueTree as _;
    use proptest::test_runner::TestRunner;

    /// What is drawn first stays longest, and words go before any button does.
    #[test]
    fn the_first_button_stays_longest() {
        let mut bar = Buttons::default();
        bar.says(div());
        bar.act(button("approve", "Approve"));
        bar.act(button("merge", "Merge"));
        bar.act_first(button("submit", "Submit review"));
        let keeps: Vec<Keep> = bar.primary.iter().map(|part| part.keep).collect();
        assert!(keeps[0] > keeps[2] && keeps[2] > keeps[3] && keeps[3] > keeps[1], "{keeps:?}");
    }
    /// A branch as rows are read, on `parent`: its facts, and one of the pull requests it can have.
    fn a_branch(name: &'static str, id: u64) -> impl Strategy<Value = BranchInfo> {
        let some = |odds| prop::collection::vec(prop::bool::weighted(odds), 16);
        let facts = prop_oneof![some(0.07), some(0.3)];
        // Local ones and a parent of `low` come up more, or a push of the whole stack is missed one run in fifty.
        (facts, 0..12usize, any::<bool>(), prop::sample::select(&["main", "low", "low", "gone"][..]))
            .prop_map(move |(is, kind, approved, parent)| {
                let mut page = crate::change::tests::pr_change(Vec::new()).pr.unwrap();
                (page.id, page.source_branch, page.destination_branch) = (id, name.into(), "main".into());
                page.approvals = u64::from(approved) as _;
                (page.state, page.draft, page.author_is_me) = match kind {
                    0..=3 => (PrState::Open, kind == 1, kind != 2),
                    4 => (PrState::Merged, false, true),
                    5 => (PrState::Declined, false, true),
                    _ => (PrState::Unknown, false, true),
                };
                let mut info = of_pull_request(&page, "elsewhere");
                let parent = (name != parent).then_some(parent).filter(|_| kind != 6);
                info.parent = parent.map(String::from);
                if let Some(parent) = parent.filter(|_| kind < 6) {
                    info.pr.as_mut().unwrap().destination_branch = parent.into();
                }
                if is[15] && kind < 4 {
                    return info;
                }
                let ahead = usize::from(is[0]);
                let parent_gone = parent.filter(|_| is[14] && is[2] || is[13] && is[9]).map(|parent| {
                    let (parent, base, onto) = (parent.to_string(), String::new(), "main".to_string());
                    ParentGone { parent, base, onto, landed: is[1] }
                });
                // Only one that sits on something is read against it.
                let on = parent.is_some();
                info.facts = Facts {
                    unpushed: is[0],
                    ahead,
                    fast_forward_pr: is[0] && !is[1],
                    rewrites: is[0] && is[1],
                    needs_update: on && is[2],
                    behind: on && is[2],
                    outdated: on && is[3],
                    in_conflict: is[4] && is[5],
                    diverged: on && is[6],
                    parent_gone,
                    remote_changed: on && is[7],
                    behind_origin: usize::from(on && is[8]),
                    conflicts: is[9],
                    landed: is[10] && kind >= 5,
                    merged_by_git: on && kind >= 6 && is[14],
                    pr_not_known: is[11] && kind >= 6,
                    parent_only_here: is[12],
                    on_origin: kind < 6 || is[13],
                    placed: info.parent.is_some(),
                    tracked: info.parent.is_some(),
                    commits: 1,
                    local: true,
                    ..Facts::default()
                };
                info.pr = info.pr.filter(|_| kind < 6);
                info.destinations = vec!["main".into()];
                info.state = state_of(&info.facts, info.pr.as_ref());
                info
            })
    }

    fn which(first: Option<&First>) -> Option<&'static str> {
        Some(match first? {
            First::Own(Op::NewPr { .. }) => "new-pr",
            First::Own(Op::Submit { .. }) => "push-local",
            First::Own(Op::Push { .. }) => "push",
            First::Own(Op::Pull { .. }) => "pull",
            First::Own(Op::Restack { .. }) | First::After { .. } => "restack",
            First::Own(Op::Retrack { .. }) => "retrack",
            First::Own(Op::PutOn { .. }) => "put-on",
            // The page has its button on a line of its own (`newer_line`).
            First::Own(Op::Sync { .. }) => "merge",
            First::Own(Op::Delete { .. }) => "delete-branch",
            First::Own(Op::Land { .. }) => "land",
            First::Own(op) => panic!("{op:?} is no page's first"),
            First::PushStack(_) => "push-stack",
            First::Below(_) => "restack-below",
            First::Ready | First::Ask => "ready",
            First::Merge => "merge",
        })
    }

    /// Whatever the two branches of a stack are, the first button here is what `offers::first` says, by which the
    /// phone draws its own.
    fn the_same_first(runner: &mut TestRunner, cx: &mut gpui::TestAppContext) {
        let (main, cx, ..) = crate::app::detail::read::follows_writes::page_up(cx);
        let mut seen = std::collections::BTreeSet::new();
        let mut apart = std::collections::BTreeMap::new();
        main.update(cx, |m, cx| {
            m.settings = None;
            for n in 0..4000 {
                let pair = (a_branch("low", 3), a_branch("feat", 7));
                let (low, feat) = pair.new_tree(runner).unwrap().current();
                let mut rows = [low, feat];
                if n % 3 == 0 {
                    murdock_core::stack::land_by_default(&mut rows, "main");
                }
                let [low, feat] = rows;
                m.repos[0].read = Read::held(Load::Ready(vec![low.clone(), feat.clone()]));
                m.nav.place = if n % 2 == 0 { Place::ALL } else { Place::repo(0) };
                m.reread_list();
                let page = match feat.page_pr() {
                    Some(pr) => {
                        let mut c = crate::change::tests::pr_change(Vec::new());
                        c.pr = Some(pr.clone());
                        c.here.known = true;
                        m.reading.detail_key = Some(DetailKey::Pr { repo: 0, id: pr.id });
                        c
                    }
                    None => {
                        let parent = feat.parent.clone();
                        let of = LocalPr { parent, ..crate::change::tests::local_pr() };
                        m.reading.detail_key = Some(DetailKey::Draft { repo: 0, branch: "feat".into() });
                        Change::from_local_pr(DraftDetail::of(of, parse("", Scope::Staged), Docs::default()))
                    }
                };
                let bits = m.change_bits(&page, &crate::theme::GITHUB_DARK, cx);
                // Somebody else's is answered, which the phone's bar has by itself. The other two only a computer does.
                let drawn = bits
                    .named
                    .iter()
                    .map(String::as_str)
                    .find(|b| !["ask-again", "resolve-in-t3"].contains(b));
                let drawn = drawn.filter(|b| !["approve", "unapprove"].contains(b));
                let first = offers::first(&[&low, &feat], &feat, false, false);
                let of_low = matches!(first, Some(First::Below(_)));
                seen.insert(which(first.as_ref()));
                if matches!(first, Some(First::Own(Op::Sync { .. }))) {
                    let line = murdock_core::stack::newer::newer(&[&low, &feat], &feat);
                    assert!(line.is_some_and(|l| l.offers), "{:?} on {:?}", feat.state, low.state);
                }
                let same = drawn == which(first.as_ref()) || of_low && drawn.is_none();
                if !same {
                    let how = format!("{drawn:?} here, {first:?} there: {:?} on {:?}", feat.state, low.state);
                    apart.entry(how).or_insert((feat, low));
                }
            }
        });
        assert!(
            apart.is_empty(),
            "{} ways, as {:#?}\n{:#?}",
            apart.len(),
            apart.first_key_value(),
            apart.keys()
        );
        assert_eq!(seen.len(), 14, "{seen:?}");
    }

    /// A draft out of date has the buttons of one that is not: Mark as ready first, then the push where one waits.
    #[gpui::test]
    fn a_draft_out_of_date_is_marked_ready_first(cx: &mut gpui::TestAppContext) {
        use crate::app::stackswitch::tests as stack;
        let (main, cx, ..) = crate::app::detail::read::follows_writes::page_up(cx);
        let mut infos = stack::stack(1);
        infos[0].pr.as_mut().unwrap().draft = true;
        let mut stands = |outdated: bool, ahead: usize| {
            infos[0].facts = Facts { local: true, outdated, unpushed: ahead > 0, ahead, ..Facts::default() };
            murdock_core::stack::restate(&mut infos[0]);
            stack::shows(&main, cx, &infos, 0);
            main.update(cx, |m, cx| {
                let mut page = crate::change::tests::pr_change(Vec::new());
                page.pr = infos[0].pr.clone();
                let named = m.change_bits(&page, &crate::theme::GITHUB_DARK, cx).named;
                let menu = m.menu_items(MenuFor::Change);
                assert!(
                    !menu.iter().any(|(_, a)| matches!(a, MenuAct::MergePreview)),
                    "a draft merges nothing"
                );
                named
            })
        };
        assert_eq!(stands(true, 1), ["ready", "push"]);
        assert_eq!(stands(true, 0), ["ready"]);
        assert_eq!(stands(false, 0), ["ready"], "Merge is there, and held");
    }

    #[gpui::test]
    fn the_page_of_trunk_offers_a_push_only_with_commits_to_send(cx: &mut gpui::TestAppContext) {
        let (main, cx, ..) = crate::app::detail::read::follows_writes::page_up(cx);
        main.update(cx, |m, cx| {
            m.repos[0].branch = Some(std::sync::Arc::new(murdock_core::stack::BranchStatus {
                branch: "main".into(),
                trunk: "main".into(),
                trunk_behind: 0,
                trunk_unpushed: Vec::new(),
                no_origin: false,
                dirty: 0,
                unfinished: None,
                pr: None,
                merged_away: Vec::new(),
                keeps: None,
            }));
            let of = LocalPr { branch: "main".into(), parent: None, ..crate::change::tests::local_pr() };
            let mut page =
                Change::from_local_pr(DraftDetail::of(of, parse("", Scope::Staged), Docs::default()));
            m.reading.detail_key = Some(DetailKey::Draft { repo: 0, branch: "main".into() });
            let mut offers = |page: &Change| {
                m.change_bits(page, &crate::theme::GITHUB_DARK, cx).named.contains(&"push-trunk".to_string())
            };
            assert!(!offers(&page), "it is up to date");
            page.commits = vec![crate::app::steps::commit(1)];
            assert!(offers(&page));
        });
    }

    #[test]
    fn a_page_puts_first_what_the_phone_does() {
        crate::app::keyboard::tests::as_the_window(|cx| the_same_first(&mut TestRunner::default(), cx));
    }
}
