//! What says that the window reads again because a person asked: a short stroke at its top edge. What it reads by itself
//! is quiet (`docs/ui-flow.md`, "A refresh").

use super::{Load, Main, tabs::DetailKey};
use crate::theme::Theme;
use gpui::prelude::*;
use gpui::{App, Bounds, Context, Div, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels};
use gpui::{SharedString, Window, div, px};
use murdock_core::forge::{PrState, unbuilt::Unbuilt};
use std::time::{Duration, Instant};

/// How the stroke looks and how long it takes, all of it. Its colour is `ink`.
mod look {
    use super::*;

    pub(super) const WIDE: f32 = 72.;
    pub(super) const HIGH: f32 = 2.;
    /// Under the window's top edge, over the strip.
    pub(super) const DOWN: f32 = 2.;
    /// It is whole at least so long after a press.
    pub(super) const HOLD: Duration = Duration::from_millis(400);
    /// Once down to `FAINT` and back, for as long as it waits after that.
    pub(super) const BREATH: Duration = Duration::from_millis(2400);
    pub(super) const FAINT: f32 = 0.55;
    pub(super) const FADE: Duration = Duration::from_millis(160);

    pub(super) fn ink(t: &Theme) -> gpui::Hsla {
        t.text_accent
    }
}

/// How long the last words stay for a screen reader once the stroke has gone.
const SAID: Duration = Duration::from_secs(1);

/// What a person is looking at: the page, or the list, Settings or History.
type View = (Option<DetailKey>, bool, bool);

/// What one press asked for, and those that joined it.
pub(super) struct Reload {
    view: View,
    begun: Instant,
    held: Instant,
    /// When the last of what it asks for was, on the clock that the reads are dated with.
    asked: Instant,
    /// When the last read landed, and whether all of them brought what was asked for.
    landed: Option<(Instant, bool)>,
}

/// What a refresh reads.
#[derive(Default)]
pub(super) struct Parts {
    pub(super) page: Option<DetailKey>,
    /// The repositories whose rows it reads.
    pub(super) rows: Vec<usize>,
    /// What the host is asked for the filter, the branches or the tags.
    pub(super) query: bool,
    pub(super) directory: bool,
}

impl Parts {
    fn is_empty(&self) -> bool {
        self.page.is_none() && self.rows.is_empty() && !self.query && !self.directory
    }

    fn join(&mut self, more: Parts) {
        self.page = more.page.or(self.page.take());
        self.rows.extend(more.rows);
        self.rows.sort_unstable();
        self.rows.dedup();
        self.query |= more.query;
        self.directory |= more.directory;
    }
}

impl Reload {
    fn new(view: View, now: Instant) -> Self {
        Reload { view, begun: now, held: now + look::HOLD, asked: Instant::now(), landed: None }
    }

    /// When the stroke begins to leave, once that is known.
    fn leaves(&self) -> Option<Instant> {
        self.landed.map(|(at, _)| at.max(self.held))
    }

    fn breath(&self, at: Instant) -> f32 {
        let into = at.saturating_duration_since(self.begun + look::HOLD).as_secs_f32();
        let turn = into / look::BREATH.as_secs_f32() * std::f32::consts::TAU;
        1. - (1. - look::FAINT) * (1. - turn.cos()) / 2.
    }

    /// How much of the stroke is there, and `still` where nothing may move.
    fn level(&self, now: Instant, still: bool) -> Option<f32> {
        let leaves = self.leaves().filter(|at| *at <= now);
        if still {
            return leaves.is_none().then_some(1.);
        }
        let Some(leaves) = leaves else { return Some(self.breath(now)) };
        let left = 1. - (now - leaves).as_secs_f32() / look::FADE.as_secs_f32();
        (left > 0.).then(|| self.breath(leaves) * left)
    }

    /// Whether the next frame differs from this one.
    fn moves(&self, now: Instant, still: bool) -> bool {
        !still && now >= self.begun + look::HOLD && self.level(now, still).is_some()
    }

    /// A failure is told where it is shown.
    fn says(&self, now: Instant) -> Option<&'static str> {
        match self.landed {
            None => (now >= self.begun + look::HOLD).then_some("Refreshing"),
            Some((_, true)) => Some("Refreshed"),
            Some((_, false)) => None,
        }
    }

    fn is_over(&self, now: Instant) -> bool {
        self.leaves().is_some_and(|at| now >= at + look::FADE + SAID)
    }
}

impl Main {
    fn view(&self) -> View {
        (self.reading.detail_key.clone(), self.settings.is_some(), self.history.history_view)
    }

    fn reloads(&self) -> bool {
        self.reload.as_ref().is_some_and(|r| r.landed.is_none() && r.view == self.view())
    }

    /// The page in front is being read again for a press.
    pub(super) fn reloads_page(&self) -> bool {
        self.reloads() && self.reading.reading_detail()
    }

    /// What a refresh here reads.
    pub(super) fn front_parts(&self) -> Parts {
        match self.reading.detail_key.clone().filter(|_| self.reading.detail.is_some()) {
            Some(key) => Parts { rows: vec![key.repo()], page: Some(key), ..Parts::default() },
            None => Parts {
                page: None,
                rows: self.home.top.clone(),
                query: self.home.list_filter.host_view() || self.home.list_filter.branches_view(),
                directory: self.home.searching_repositories(),
            },
        }
    }

    /// Those of `all` that are on their way, and the others.
    fn parted(&self, all: Parts) -> (Parts, Parts) {
        let comes = |ix: &usize| self.repos.get(*ix).is_some_and(|r| r.read.reading());
        let (rows, other_rows) = all.rows.into_iter().partition(comes);
        let is_here = all.page.is_some() && all.page == self.reading.detail_key;
        let (page, other_page) =
            if is_here && self.reading.reading_detail() { (all.page, None) } else { (None, all.page) };
        let query = all.query && self.home.list_filter.reading;
        let directory = all.directory && self.catalog.directory_loading;
        (
            Parts { page, rows, query, directory },
            Parts {
                page: other_page,
                rows: other_rows,
                query: all.query && !query,
                directory: all.directory && !directory,
            },
        )
    }

    /// What a press asks for and is not on its way. What is was asked for before the press, so it is read once more
    /// after it came: no press shows less than there was, and many of them are two reads.
    pub(super) fn owes(&mut self, all: Parts) -> Parts {
        let (coming, now) = self.parted(all);
        self.owed.join(coming);
        now
    }

    pub(super) fn owes_page(&self) -> bool {
        self.owed.page.is_some()
    }

    /// Reads again what came and is owed.
    fn settle_owed(&mut self, cx: &mut Context<Self>) {
        if self.owed.is_empty() {
            return;
        }
        let owed = std::mem::take(&mut self.owed);
        let (coming, now) = self.parted(owed);
        self.owed = coming;
        if !now.is_empty() {
            if let Some(r) = &mut self.reload {
                r.asked = Instant::now();
            }
            self.read_parts(now, cx);
        }
    }

    /// The stroke for a press. One that meets another holds it longer, and it goes on as it was.
    pub(super) fn shows_reload(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        match self.reload.take() {
            Some(r) if r.landed.is_none() && r.view == self.view() => {
                self.reload = Some(Reload { held: now + look::HOLD, ..r })
            }
            _ => self.reload = Some(Reload::new(self.view(), now)),
        }
        self.reload_wakes(look::HOLD, cx);
        crate::frames::notify(cx);
    }

    fn reload_wakes(&self, after: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update(cx, |_, cx| crate::frames::notify(cx)).ok();
        })
        .detach();
    }

    fn list_waits(&self) -> bool {
        self.home.reloading()
            || self.home.list_filter.reading
            || (self.home.searching_repositories() && self.catalog.directory_loading)
    }

    /// Whether anything that a press in this view asks for is still on its way.
    fn reload_waits(&self) -> bool {
        let Some(repo) = self.reading.detail_repo() else {
            return self.list_waits();
        };
        self.reading.reading_detail()
            || self.repos.get(repo).is_some_and(|r| r.read.reading())
            || self.reading.detail_pr().is_some_and(|id| self.reads_rules(repo, id))
    }

    /// Asks for the merge rules again where they were asked for before the press.
    fn asks_old_rules(&mut self, cx: &mut Context<Self>) -> bool {
        let page = self.reading.detail().and_then(Load::ready).and_then(|c| c.pr.as_ref());
        let Some(id) = page.filter(|pr| pr.state == PrState::Open).map(|pr| pr.id) else { return false };
        let Some(repo) = self.reading.detail_repo() else { return false };
        let is_old = self.rules_held(repo, id).is_some() && !self.rules_known_of(repo, id);
        if is_old {
            self.ask_rules(repo, id, cx);
        }
        is_old && self.reads_rules(repo, id)
    }

    /// Whether all that was asked for `since` came.
    fn reload_came(&self, since: Instant) -> bool {
        let heard = |ix: &usize| {
            self.repos.get(*ix).is_some_and(|r| {
                r.offline.is_none() && r.read.silence.is_none() && matches!(r.read.state, Load::Ready(_))
            })
        };
        let Some(repo) = self.reading.detail_repo() else {
            let directory = self.home.searching_repositories() && self.catalog.directory_error.is_some();
            let rows = !self.repos.is_empty() && self.home.top.iter().all(heard);
            return rows && !self.home.list_filter.failed && !directory;
        };
        let page = self.reading.detail.as_ref().filter(|r| r.settled.is_some_and(|at| at >= since));
        let page = page.and_then(|r| r.ready());
        page.is_some_and(|c| c.last_read.is_none() && c.unbuilt != Some(Unbuilt::Unread)) && heard(&repo)
    }

    /// Once a frame, before it is drawn.
    pub(super) fn settle_reload(&mut self, cx: &mut Context<Self>) {
        self.settle_owed(cx);
        let Some(r) = &self.reload else { return };
        let now = cx.background_executor().now();
        if r.view != self.view() || r.is_over(now) {
            self.reload = None;
            return;
        }
        if r.landed.is_some() || !self.owed.is_empty() || self.reload_waits() || self.asks_old_rules(cx) {
            return;
        }
        let Some(r) = &self.reload else { return };
        let came = self.reload_came(r.asked);
        let gone = r.held.saturating_duration_since(now) + look::FADE + SAID;
        self.reload.iter_mut().for_each(|r| r.landed = Some((now, came)));
        self.reload_wakes(gone, cx);
    }

    /// Over the strip, and in the way of nothing: it takes no room and no press.
    pub(super) fn reload_stroke(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let r = self.reload.as_ref()?;
        let (now, still) = (cx.background_executor().now(), cx.reduce_motion());
        if r.moves(now, still) {
            crate::ui::looping();
        }
        let stroke = r.level(now, still).map(|level| {
            div()
                .debug_selector(|| "reload-stroke".into())
                .w(px(look::WIDE))
                .h(px(look::HIGH))
                .rounded_full()
                .bg(look::ink(t).opacity(level))
        });
        let says = r.says(now).map(|words| Says("reload-says", words.into()));
        let place = div().absolute().top(px(look::DOWN)).left_0().right_0().flex().justify_center();
        Some(place.children(stroke).children(says.map(|says| div().absolute().child(says))))
    }
}

/// Words for a screen reader alone, said when it is free: `Role::Status` by itself is not read out.
pub(super) struct Says(pub(super) &'static str, pub(super) SharedString);

impl Element for Says {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.0.into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        Some(gpui::Role::Status)
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_label(self.1.to_string());
        node.set_live(accesskit::Live::Polite);
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = gpui::Style::default();
        (style.size.width, style.size.height) = (px(1.).into(), px(1.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::line_written_on::git;
    use crate::app::nobody_there::{Desk, desk};
    use gpui::TestAppContext;
    use murdock_core::forge::{Build, BuildState, Forge, ProviderKind};
    use std::sync::Arc;

    const MS: Duration = Duration::from_millis(1);

    fn reload(landed: Option<(Duration, bool)>) -> (Reload, Instant) {
        let now = Instant::now();
        let r = Reload::new((None, false, false), now);
        (Reload { landed: landed.map(|(after, came)| (now + after, came)), ..r }, now)
    }

    #[test]
    fn a_quick_one_is_whole_for_the_hold_and_then_leaves() {
        let (r, t) = reload(Some((80 * MS, true)));
        let at = |ms: u32| r.level(t + ms * MS, false);
        assert_eq!([at(0), at(80), at(399)], [Some(1.); 3]);
        assert!(at(480).is_some_and(|l| (l - 0.5).abs() < 0.01), "{:?}", at(480));
        assert_eq!(at(560), None);
        assert!(!r.moves(t + 200 * MS, false), "no frames while it stands");
        assert!(r.moves(t + 480 * MS, false) && !r.moves(t + 560 * MS, false));
        assert_eq!((r.says(t + 80 * MS), r.is_over(t + 1560 * MS)), (Some("Refreshed"), true));
    }

    #[test]
    fn a_slow_one_breathes_until_it_lands_and_leaves_from_where_it_was() {
        let (mut r, t) = reload(None);
        let near = |l: Option<f32>, to: f32| assert!(l.is_some_and(|l| (l - to).abs() < 0.01), "{l:?} {to}");
        for turn in 0..8 {
            let from = t + 400 * MS + turn * look::BREATH;
            near(r.level(from, false), 1.);
            near(r.level(from + look::BREATH / 2, false), look::FAINT);
        }
        assert_eq!([r.says(t + 399 * MS), r.says(t + 400 * MS)], [None, Some("Refreshing")]);
        // A press after a second: whole or not, it goes on as it was.
        let was = r.level(t + 1000 * MS, false);
        r.held = t + 1400 * MS;
        assert_eq!(r.level(t + 1000 * MS, false), was);
        r.landed = Some((t + 1600 * MS, false));
        near(r.level(t + 1600 * MS, false), look::FAINT);
        near(r.level(t + 1680 * MS, false), look::FAINT / 2.);
        assert_eq!(r.says(t + 1600 * MS), None, "a failure is told elsewhere");
    }

    #[test]
    fn with_less_motion_it_stands_and_is_gone_at_once() {
        let (r, t) = reload(Some((3000 * MS, true)));
        let at = |ms: u32| (r.level(t + ms * MS, true), r.moves(t + ms * MS, true));
        assert_eq!([at(0), at(1600), at(2999)], [(Some(1.), false); 3]);
        assert_eq!(at(3000), (None, false));
        assert!(!r.is_over(t + 3000 * MS), "the words stay a moment");
    }

    fn page(cx: &mut TestAppContext) -> Desk<'_> {
        let mut desk = desk(cx);
        let here = desk.dir.path().to_path_buf();
        let theirs = here.join("theirs.git").display().to_string();
        git(&here, &["init", "-q", "--bare", "-b", "main", &theirs], "");
        git(&here, &["remote", "add", "origin", &theirs], "");
        git(&here, &["branch", "feat"], "");
        git(&here, &["push", "-q", "origin", "main", "feat"], "");
        let head = git(&here, &["rev-parse", "feat"], "");
        desk.main.update(desk.cx, |m, cx| {
            m.settings = None;
            desk.fake.set_head(m.reading.detail_pr().unwrap(), head.trim());
            m.reload_detail(cx);
        });
        desk.settle();
        let page = desk.main.read_with(desk.cx, |m, _| m.reading.detail().unwrap().ready().is_some());
        assert!(page, "it is read");
        desk
    }

    impl Desk<'_> {
        fn press(&mut self) {
            self.main.update(self.cx, |m, cx| m.refresh_front(cx));
        }

        fn draws(&mut self) -> bool {
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
            self.cx.debug_bounds("reload-stroke").is_some()
        }

        fn passes(&mut self, ms: u32) {
            self.cx.executor().advance_clock(ms * MS);
            self.cx.run_until_parked();
        }

        fn asked(&self) -> [usize; 3] {
            ["get_pr", "comments", "builds"].map(|call| self.fake.calls(call))
        }
    }

    /// Presses that meet are two reads: the one on its way, and one that is newer than all of them.
    #[gpui::test]
    fn a_page_is_read_once_more_for_presses_that_meet(cx: &mut TestAppContext) {
        let mut desk = page(cx);
        let builds = |state| vec![Build::new("ci", state)];
        let id = desk.main.read_with(desk.cx, |m, _| m.reading.detail_pr().unwrap());
        let more = |was: [usize; 3], now: [usize; 3]| [0, 1, 2].map(|n| now[n] - was[n]);
        for state in [BuildState::Failed, BuildState::Passed] {
            desk.fake.set_builds(id, builds(state));
            let was = desk.asked();
            (0..5).for_each(|_| desk.press());
            assert!(desk.main.read_with(desk.cx, |m, _| m.reads_builds()), "their button is out");
            desk.settle();
            let [pr, comments, builds] = more(was, desk.asked());
            assert_eq!([comments, builds], [2; 2]);
            assert!(pr <= 3, "the rows came later than the page, and the merge rules asked for it: {pr}");
            let shown = desk
                .main
                .read_with(desk.cx, |m, _| m.reading.detail().unwrap().ready().unwrap().builds[0].state);
            assert_eq!(shown, state);
        }
    }

    #[gpui::test]
    fn the_stroke_is_there_for_a_press_alone_and_while_the_page_is(cx: &mut TestAppContext) {
        let mut desk = page(cx);
        desk.main.update(desk.cx, |m, cx| m.reload_detail(cx));
        assert!(!desk.draws(), "the window read by itself");
        let sheet = desk.cx.debug_bounds("sheet");
        desk.press();
        assert!(desk.draws(), "at once");
        assert_eq!(desk.cx.debug_bounds("sheet"), sheet, "nothing moved");
        let at = desk.cx.debug_bounds("reload-stroke").unwrap();
        let window = desk.cx.update(|window, _| window.viewport_size());
        assert_eq!((at.center().x, at.top()), (window.width / 2., px(look::DOWN)));
        desk.passes(300);
        assert!(desk.draws(), "it was read long ago, and the stroke is held");
        desk.passes(300);
        assert!(!desk.draws());
        desk.press();
        assert!(desk.draws());
        desk.main.update(desk.cx, |m, cx| m.switch_tab(None, cx));
        assert!(!desk.draws(), "that page is not in front");
        desk.press();
        assert!(desk.draws(), "the list has it too");
    }

    #[gpui::test]
    fn builds_that_could_not_be_read_stand_and_nothing_says_they_came(cx: &mut TestAppContext) {
        let mut desk = page(cx);
        for (fails, says) in [("nothing", Some("Refreshed")), ("builds", None), ("get_pr", None)] {
            desk.fake.fail_next(fails, 1, "no answer");
            desk.press();
            desk.settle();
            desk.main.read_with(desk.cx, |m, cx| {
                let now = cx.background_executor().now();
                assert_eq!(m.reload.as_ref().unwrap().says(now), says, "{fails}");
                assert_eq!(m.reading.detail().unwrap().ready().unwrap().builds.len(), 1, "{fails}");
            });
            desk.passes(2000);
            desk.settle();
        }
    }

    /// One host that does not answer keeps the rows of the others from nobody.
    #[gpui::test]
    fn a_press_asks_again_for_the_rows_that_came(cx: &mut TestAppContext) {
        let desk = desk(cx);
        let other = tempfile::tempdir().unwrap();
        git(other.path(), &["init", "-q", "-b", "main"], "");
        desk.main.update(desk.cx, |m, cx| {
            let session = crate::session::Session::over(
                murdock_core::git::Git::open(other.path()).unwrap(),
                Arc::new(murdock_core::forge::fake::FakeForge::seeded(ProviderKind::GitHub)),
            );
            m.repos.push(crate::app::Repo::of(Arc::new(session.unwrap())));
            (m.home.top, m.settings) = (vec![0, 1], None);
            m.switch_tab(None, cx);
            m.refresh_front(cx);
            let begun = |m: &Main| [0, 1].map(|ix| m.repos[ix].read.last_begun);
            let first = begun(m);
            m.refresh_front(cx);
            assert_eq!(begun(m), first, "both are on their way");
            m.repos[0].read.landed();
            m.refresh_front(cx);
            let second = begun(m);
            assert!(second[0] > first[0] && m.repos[0].read.reading(), "it came, and is asked again");
            assert_eq!(second[1], first[1]);
            m.repos[1].read.landed();
            m.settle_reload(cx);
            let third = begun(m);
            assert!(third[1] > second[1] && m.repos[1].read.reading(), "it was asked before the press");
            assert_eq!(third[0], second[0]);
        });
    }

    /// What was on its way with the old token fails, and that is no answer to the new one.
    #[gpui::test]
    fn trying_again_shares_nothing_with_what_was_asked_before(cx: &mut TestAppContext) {
        let mut desk = page(cx);
        let (id, session) = desk
            .main
            .read_with(desk.cx, |m, _| (m.reading.detail_pr().unwrap(), m.repos.session(0).unwrap().clone()));
        session.forge.invalidate_cache();
        desk.fake.fail_next("get_pr", 1, "an old token");
        let ((came, comes), (go, goes)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        desk.fake.before_next("get_pr", 1, move || {
            came.send(()).unwrap();
            goes.recv().unwrap();
        });
        let old = murdock_core::work::spawn("old", move || session.forge.get_pr(id).is_err());
        comes.recv().unwrap();
        desk.main.update(desk.cx, |m, cx| m.ask_again(cx));
        go.send(()).unwrap();
        assert!(old.join().unwrap());
        desk.settle();
        desk.main.read_with(desk.cx, |m, cx| {
            assert_eq!(m.reload.as_ref().unwrap().says(cx.background_executor().now()), Some("Refreshed"));
        });
    }

    /// The builds that stand are not heard anew, a closed pull request keeps its own, and only the page in front warns.
    #[gpui::test]
    fn builds_that_stand_are_not_taken_for_new_ones(cx: &mut TestAppContext) {
        let mut desk = page(cx);
        let id = desk.main.read_with(desk.cx, |m, _| m.reading.detail_pr().unwrap());
        let at = |desk: &Desk| desk.main.read_with(&*desk.cx, |m, _| m.home.builds.heard_at((0, id)));
        let was = at(&desk);
        desk.passes(5000);
        desk.fake.fail_next("builds", 1, "no answer");
        desk.press();
        let behind = |m: &mut Main, cx: &mut Context<Main>| {
            let mut unread = crate::change::tests::pr_change(Vec::new());
            unread.unbuilt = Some(Unbuilt::Unread);
            m.deliver(&DetailKey::Pr { repo: 0, id: id + 1 }, Ok(unread), cx);
            assert!(m.reloads_page());
            m.notices.toasts.is_empty()
        };
        assert!(desk.main.update(desk.cx, behind), "it is not the page in front");
        desk.settle();
        assert_eq!(at(&desk), was);
        assert!(!desk.main.read_with(desk.cx, |m, _| m.notices.toasts.is_empty()), "this one is");

        desk.passes(2000);
        desk.fake.decline(id, None).unwrap();
        desk.press();
        desk.settle();
        desk.passes(2000);
        desk.fake.fail_next("builds", 1, "no answer");
        desk.press();
        desk.settle();
        desk.main.read_with(desk.cx, |m, cx| {
            let c = m.reading.detail().unwrap().ready().unwrap();
            assert_eq!((c.pr.as_ref().unwrap().state, c.builds.len()), (PrState::Declined, 1));
            assert_eq!(m.reload.as_ref().unwrap().says(cx.background_executor().now()), None);
        });
    }

    /// It was pressed while the page was on its way, which was left before that came.
    #[gpui::test]
    fn a_page_that_was_left_is_read_once_somebody_is_back(cx: &mut TestAppContext) {
        let mut desk = page(cx);
        let id = desk.main.read_with(desk.cx, |m, _| m.reading.detail_pr().unwrap());
        desk.main.update(desk.cx, |m, cx| {
            m.switch_tab(None, cx);
            m.open_pr(0, id, cx);
        });
        desk.settle();
        let ix = desk.main.read_with(desk.cx, |m, _| m.active);
        assert!(ix.is_some());
        desk.main.update(desk.cx, |m, cx| {
            m.reload_detail(cx);
            m.refresh_front(cx);
            assert!(m.owes_page());
            m.switch_tab(None, cx);
        });
        desk.settle();
        assert!(!desk.main.read_with(desk.cx, |m, _| m.owes_page()));
        desk.main.update(desk.cx, |m, cx| {
            let was = m.tabs[ix.unwrap()].read.last_begun;
            m.pick_tab(ix, cx);
            let page = m.reading.detail.as_ref().unwrap();
            assert!(page.reading() && page.last_begun > was);
        });
    }

    #[gpui::test]
    fn a_filter_that_could_not_be_asked_is_not_said_to_have_come(cx: &mut TestAppContext) {
        let mut desk = desk(cx);
        desk.main.update(desk.cx, |m, cx| {
            m.settings = None;
            m.switch_tab(None, cx);
            m.set_view(crate::app::filter::View::Merged, cx);
        });
        desk.settle();
        for (fails, says) in [("nothing", Some("Refreshed")), ("list_prs", None)] {
            desk.fake.fail_next(fails, 1, "no answer");
            desk.press();
            assert!(desk.main.read_with(desk.cx, |m, _| m.home.list_filter.reading));
            desk.settle();
            desk.main.read_with(desk.cx, |m, cx| {
                assert_eq!(m.reload.as_ref().unwrap().says(cx.background_executor().now()), says, "{fails}");
            });
            desk.passes(2000);
        }
    }

    #[test]
    fn the_words_are_read_out() {
        let mut node = accesskit::Node::new(gpui::Role::Status);
        Says("reload-says", "Refreshed".into()).write_a11y_info(&mut node);
        assert_eq!((node.label(), node.live()), (Some("Refreshed"), Some(accesskit::Live::Polite)));
    }
}
