use super::{
    Load, Main, Pane,
    tabs::{Ahead, ChangeKey, DetailKey, Hop},
};
use crate::diffview::Column;
use gpui::{Context, Window};

/// What stood in the window when Settings opened over it.
pub(super) struct Before {
    tab: Option<u64>,
    hops: Vec<Hop>,
    pub(super) ahead: Vec<Ahead>,
    history: bool,
}

impl Main {
    /// One page up the path: the strip's arrow, and Escape once nothing is left to close.
    pub(super) fn go_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.uncovers_page(window, cx) {
            self.climb_to(self.above(), cx);
        }
    }

    /// One page back the way the person came: the mouse's button and a swipe.
    pub(super) fn page_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.uncovers_page(window, cx) && !(self.at_home() && self.leaves_group(cx)) {
            self.step_back(cx);
        }
    }

    /// Closes what stands over the page in front, and says whether anything did. A dialog keeps the page behind it
    /// where it is.
    pub(super) fn uncovers_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        crate::frames::notify(cx);
        if let Some(layer) = self.dialog() {
            self.close_layer(layer, window, cx);
            return true;
        }
        if let Some(settings) = self.settings.as_mut() {
            if !settings.escape() {
                self.leave_settings(window, cx);
            }
            return true;
        }
        if self.history.history_view {
            self.leave_history(cx);
            return true;
        }
        if self.reading.pane == Pane::Files
            && let Some((c, view)) = self.reading.front()
            && let Some(left) = view.leave_outside(c)
        {
            self.remember_file(left.closed);
            if left.was_opened_over {
                self.reading.fill_pane(false);
            }
            return true;
        }
        if self.code_is_over_a_page() {
            self.reading.fill_pane(false);
            return true;
        }
        false
    }

    fn step_back(&mut self, cx: &mut Context<Self>) {
        if self.go_back(false, cx) {
            return;
        }
        if let Some(ix) = self.active {
            let failed = matches!(self.reading.detail(), Some(Load::Failed(_)));
            let ahead = self.leaves_ahead();
            self.switch_tab(None, cx);
            self.nav.ahead = ahead;
            if failed && ix < self.tabs.len() {
                self.tabs.remove(ix);
            }
        }
    }

    /// To the page `to`, or the list, by as many steps back as it takes: Forward goes the same ones again.
    pub(super) fn climb_to(&mut self, to: Option<DetailKey>, cx: &mut Context<Self>) {
        let Some(to) = to else {
            while self.active.is_some() {
                self.step_back(cx);
            }
            return;
        };
        if self.reading.detail_key.as_ref() != Some(&to) {
            match self.way().iter().position(|(_, key)| *key == to) {
                Some(at) => (0..=at).for_each(|_| self.step_back(cx)),
                None => self.swap_to(to, cx),
            }
        }
        // Onto the page itself, and not its code.
        self.collapse_code();
    }

    /// To the list as it stood, on its tags: a pull request's page leads to a tag as well.
    pub(super) fn climb_to_tags(&mut self, cx: &mut Context<Self>) {
        self.climb_to(None, cx);
        if !self.home.list_filter.tags_view() {
            self.set_view(super::filter::View::Tags, cx);
        }
    }

    /// To the page [`Main::page_back`] or [`Main::go_up`] left last, from the list too.
    pub(super) fn page_forward(&mut self, cx: &mut Context<Self>) {
        if self.dialog().is_some() || self.covered() {
            return;
        }
        match self.active {
            Some(_) => self.go_back(true, cx),
            None => self.hop_forward(cx),
        };
    }

    /// The page [`Main::go_up`] goes to, and none for the list.
    pub(super) fn page_above(&self) -> Option<DetailKey> {
        let tab = self.active.and_then(|ix| self.tabs.get(ix))?;
        let over = self.history.history_view || self.code_is_over_a_page() || self.on_outside_file();
        if over { Some(tab.key.clone()) } else { self.above() }
    }

    fn above(&self) -> Option<DetailKey> {
        self.above_of(self.reading.detail_key.as_ref()?)
    }

    /// The page over `key` in its path: over a commit the pull request, the tag or the repository's page
    /// it was opened from, the nearest, over the changes of
    /// one kind all of them, over a file its repository, and none for the list, whatever a pull request was opened from.
    pub(super) fn above_of(&self, key: &DetailKey) -> Option<DetailKey> {
        match key {
            DetailKey::Kind { of, .. } => Some(of.clone().into()),
            DetailKey::Commit { repo, .. } | DetailKey::Uncommitted { repo, .. } => {
                let holds = |key: DetailKey| match key {
                    DetailKey::Pr { .. } | DetailKey::Draft { .. } | DetailKey::Tag { .. } => Some(key),
                    DetailKey::Repo { repo, .. } => Some(DetailKey::Repo { repo, file: None }),
                    _ => None,
                };
                let way = self.way().into_iter().map(|(_, key)| key);
                way.filter(|key| key.repo() == *repo).find_map(holds)
            }
            DetailKey::Repo { repo, file: Some(_) } => Some(DetailKey::Repo { repo: *repo, file: None }),
            DetailKey::Pr { .. }
            | DetailKey::Draft { .. }
            | DetailKey::Tag { .. }
            | DetailKey::Repo { file: None, .. } => None,
        }
    }

    /// A file no part of the change stands in its code, and goes first.
    pub(super) fn on_outside_file(&self) -> bool {
        self.reading.pane == Pane::Files
            && matches!(self.reading.detail(), Some(Load::Ready(c)) if self.reading.detail_view.outside(c).is_some())
    }

    /// The code was expanded from the page it is part of, and is no page of the way here: it collapses onto that
    /// page.
    fn code_is_over_a_page(&self) -> bool {
        self.reading.pane == Pane::Files
            && matches!(self.reading.detail(), Some(Load::Ready(c))
                if c.repo.is_none() && (!c.is_commit() || self.reading.detail_view.column == Column::Files))
            || self.code_comes()
    }

    /// The code of a change that is not read yet: one of a stack, or of a pull request's commits, is gone to from
    /// another's code. The strip is that of the code from the start.
    pub(super) fn code_comes(&self) -> bool {
        let change = self.reading.detail_key.as_ref().map(DetailKey::change);
        self.reading.pane == Pane::Files
            && matches!(self.reading.detail(), Some(Load::Loading))
            && (matches!(change, Some(ChangeKey::Pr { .. } | ChangeKey::Draft { .. }))
                || self.reading.along_to_a_commit().is_some_and(|along| along.code))
    }

    pub(super) fn on_code_page(&self) -> bool {
        !self.covered() && self.code_is_over_a_page()
    }

    /// Whether what is in front is a page one goes back from: the strip has Back on it, and a swipe takes it away ([`Main::swipes_to`]).
    pub(super) fn goes_back(&self) -> bool {
        !self.at_home() && !self.on_code_page()
    }

    /// Back and Forward come to a page, never to the code that was expanded from it.
    pub(super) fn collapse_code(&mut self) {
        if self.code_is_over_a_page() {
            self.reading.fill_pane(false);
            return;
        }
        // The code of a change that could not be read. A commit's stands on its own page.
        let change = self.reading.detail_key.as_ref().map(DetailKey::change);
        if !matches!(change, Some(ChangeKey::Commit { .. } | ChangeKey::Repo { .. })) {
            self.reading.set_pane(Pane::Overview);
        }
    }

    /// Takes what is in front out of the window for Settings, which gives it back.
    pub(super) fn step_aside(&mut self, cx: &mut Context<Self>) {
        let tab = self.active.and_then(|ix| self.tabs.get(ix)).map(|t| t.id);
        let history = self.history.history_view;
        if tab.is_some() || history {
            let (hops, ahead) = (std::mem::take(&mut self.nav.hops), std::mem::take(&mut self.nav.ahead));
            self.switch_tab(None, cx);
            self.nav.before_settings = Some(Before { tab, hops, ahead, history });
        }
    }

    /// Settings goes, for something else than what it was opened over.
    pub(super) fn drop_settings(&mut self) {
        self.settings = None;
        self.nav.before_settings = None;
    }

    /// Closes Settings onto what stood there when it opened.
    pub(crate) fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.nav.before_settings.take();
        self.close_settings(window, cx);
        let Some(Before { tab, hops, ahead, history }) = before else { return };
        if let Some(ix) = tab.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.pick_tab(Some(ix), cx);
            self.nav.hops = hops;
        }
        self.nav.ahead = ahead;
        self.history.history_view = history;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Read;
    use crate::app::detail::read::follows_writes::page_up;
    use crate::app::swipe::tests::{comes_to_rest, lifts, pulls, swipes};
    use crate::session::{Docs, DraftDetail};
    use gpui::{
        Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, point, px,
        size,
    };
    use murdock_core::{
        forge::{Forge as _, fake::FakeForge, filter::Filter},
        stack::{BranchState, LocalPr, of_pull_request},
    };
    use proptest::{prelude::*, test_runner::TestRunner};

    /// A page of the host's pull request, to be kept.
    fn page_of(fake: &FakeForge, id: u64) -> (DetailKey, crate::change::Change, std::time::Instant) {
        let mut c = crate::change::tests::pr_change(Vec::new());
        c.pr = Some(fake.get_pr(id).unwrap());
        (DetailKey::Pr { repo: 0, id }, c, std::time::Instant::now())
    }

    fn on_the_list(m: &mut Main) {
        m.settings = None;
        (m.reading.detail_key, m.reading.detail) = (None, None);
        m.nav.place = crate::app::selector::Place::repo(0);
    }

    fn lists(m: &mut Main, infos: Vec<murdock_core::stack::BranchInfo>) {
        m.repos[0].read = Read::held(Load::Ready(infos));
        m.reread_list();
    }

    #[derive(Debug, Clone, Copy)]
    enum Act {
        /// A press on something that opens a page: on the list one of its rows, on a page a link in it, or what
        /// opens one beside it, the palette say.
        Opens(usize, Beside),
        /// Read already, or still to be read, which fails here.
        Commit(usize, Beside, bool),
        /// A row of the list, or one of the tags a pull request is in.
        Tag(usize, Beside),
        /// The page of the repository, or a file of it.
        Repo(Option<&'static str>, Beside),
        Code,
        History,
        Settings,
        /// To another of a stack, by the strip's arrows and their menu.
        Swaps(usize),
        /// Straight to the list, as Ctrl+1 does.
        Home,
        Back(Way),
        Forward,
    }

    type Beside = bool;

    #[derive(Debug, Clone, Copy)]
    enum Way {
        Strip,
        /// The last part of the path that is pressed, and the strip's arrow where there is none.
        Path,
        Escape,
        Mouse,
        Swipe,
    }

    impl Way {
        /// Up the path, and not back the way the person came.
        fn climbs(self) -> bool {
            matches!(self, Way::Strip | Way::Path | Way::Escape)
        }
    }

    const WAYS: [Way; 5] = [Way::Strip, Way::Path, Way::Escape, Way::Mouse, Way::Swipe];

    fn acts() -> impl Strategy<Value = Vec<Act>> {
        let act = prop_oneof![
            6 => (0..3usize, any::<bool>()).prop_map(|(n, beside)| Act::Opens(n, beside)),
            2 => (0..2usize, any::<bool>(), any::<bool>()).prop_map(|(n, beside, read)| Act::Commit(n, beside, read)),
            2 => (0..2usize, any::<bool>()).prop_map(|(n, beside)| Act::Tag(n, beside)),
            3 => (prop::option::of(prop::sample::select(&["a.rs", "b/c.rs"][..])), any::<bool>())
                .prop_map(|(file, beside)| Act::Repo(file, beside)),
            1 => Just(Act::Code),
            1 => Just(Act::History),
            1 => Just(Act::Settings),
            3 => (0..3usize).prop_map(Act::Swaps),
            2 => Just(Act::Home),
            5 => prop::sample::select(&WAYS[..]).prop_map(Act::Back),
            3 => Just(Act::Forward),
        ];
        prop::collection::vec(act, 1..40)
    }

    /// What a person walked through, the page in front last, and what stands over it.
    #[derive(Debug, Clone, Default, PartialEq)]
    struct Walked {
        pages: Vec<DetailKey>,
        /// Gone back from, the nearest last.
        ahead: Vec<DetailKey>,
        history: bool,
        settings: bool,
    }

    fn stands(main: &Entity<Main>, cx: &VisualTestContext) -> (Option<DetailKey>, bool, bool, bool) {
        main.read_with(cx, |m, _| {
            let key = m.active.and_then(|ix| m.tabs.get(ix)).map(|t| t.key.clone());
            assert!(m.settings.is_some() || key == m.reading.detail_key, "the tab is the page it shows");
            (key, m.history.history_view, m.settings.is_some(), m.code_is_over_a_page())
        })
    }

    /// The law: the strip's arrow, Escape and the path go one page up, from every page, in whichever tab it stands,
    /// and where the button says: from a commit to the pull request or the tag it was opened from, from those to
    /// the list, whatever they were opened from, from a file to its repository's page and from there to the list. A commit opened from
    /// the repository's page goes back there, whatever stood before it. The mouse's button and a swipe go one page back the way the person came.
    /// Code goes to its own page first. Code and Settings are not swiped away. One of a stack takes the
    /// place of another, and is no step of the way. Forward goes the steps again that were gone back, until another
    /// page is opened.
    fn one_page_back(cx: &mut TestAppContext, acts: &[Act]) {
        let (main, cx, fake, first, _dir) = page_up(cx);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        let ids = [first, fake.open_as("ann", "two", "main"), fake.open_as("ann", "three", "main")];
        main.update(cx, |m, cx| {
            m.settings = None;
            m.reading.detail_key = None;
            m.reading.detail = None;
            m.switch_tab(None, cx);
        });
        let keep = |m: &mut Main, key: &DetailKey| {
            let change = match key {
                DetailKey::Pr { id, .. } => {
                    let mut c = crate::change::tests::pr_change(Vec::new());
                    c.pr = Some(fake.get_pr(*id).unwrap());
                    c
                }
                DetailKey::Tag { name, .. } => crate::app::detail::tag::tests::tag_change(name),
                DetailKey::Repo { file, .. } => {
                    crate::repo_page::tests::made_up(&["a.rs", "b/c.rs"], file.as_deref())
                }
                _ => crate::page::tests::commit_change(),
            };
            m.reading.kept.push((key.clone(), change, std::time::Instant::now()));
        };
        let mut walked = Walked::default();
        for (at, act) in acts.iter().enumerate() {
            let said = format!("{at}: {act:?} of {acts:?}");
            let was = walked.clone();
            // A commit has no page of its own under it, read or not.
            let over = stands(&main, cx).3 && matches!(was.pages.last(), Some(DetailKey::Pr { .. }));
            let at_list = was.pages.is_empty() && !was.history && !was.settings;
            let on_page = !was.pages.is_empty() && !was.history && !was.settings;
            // Nothing on a page that was not read leads anywhere.
            let read = main.read_with(cx, |m, _| matches!(m.reading.detail(), Some(Load::Ready(_))));
            let open = match *act {
                Act::Opens(n, beside) if !was.history && !was.settings && (read || !on_page) => {
                    Some((DetailKey::Pr { repo: 0, id: ids[n] }, beside, true))
                }
                Act::Commit(n, beside, reads) if at_list || on_page && read => {
                    let key = DetailKey::Commit { repo: 0, sha: ["a", "b"][n].repeat(40) };
                    Some((key, beside || at_list, reads))
                }
                Act::Tag(n, beside) if !was.history && !was.settings && (read || !on_page) => {
                    let name = ["v1", "prod"][n].to_string();
                    Some((DetailKey::Tag { repo: 0, name }, beside, true))
                }
                Act::Repo(file, beside) if at_list || on_page && read => {
                    let key = DetailKey::Repo { repo: 0, file: file.map(str::to_string) };
                    Some((key, beside || at_list, true))
                }
                _ => None,
            };
            if let Some((key, beside, reads)) = open {
                main.update(cx, |m, cx| {
                    m.reading.drop_kept(|k| *k == key);
                    if reads {
                        keep(m, &key);
                    }
                    match &key {
                        DetailKey::Pr { id, .. } if was.pages.is_empty() || beside => m.open_pr(0, *id, cx),
                        DetailKey::Commit { sha, .. } if beside => m.open_commit(0, sha.clone(), cx),
                        DetailKey::Tag { name, .. } if was.pages.is_empty() || beside => {
                            m.open_tag(0, name.clone(), cx)
                        }
                        DetailKey::Repo { file, .. } if beside => m.open_repo(0, file.clone(), cx),
                        key => m.go_in_place(key.clone(), cx),
                    }
                    if matches!(key, DetailKey::Commit { .. }) {
                        m.reading.set_pane(Pane::Files);
                    }
                });
                if walked.pages.last() != Some(&key) {
                    walked.pages.push(key);
                    walked.ahead.clear();
                }
            }
            match *act {
                Act::Code if on_page && read && matches!(was.pages.last(), Some(DetailKey::Pr { .. })) => {
                    main.update(cx, |m, cx| m.reading.open_files(cx))
                }
                Act::History if !was.settings => {
                    main.update_in(cx, |m, window, cx| m.open_history(window, cx));
                    walked.history = true;
                }
                Act::Settings => {
                    main.update_in(cx, |m, window, cx| {
                        m.open_settings(None, window, cx);
                        // With no host connected a field there has the keyboard, and Escape leaves that first.
                        m.leave_field(window, cx);
                    });
                    walked.settings = true;
                }
                Act::Home if !was.settings => {
                    main.update(cx, |m, cx| m.switch_tab(None, cx));
                    walked = Walked::default();
                }
                Act::Swaps(n) if on_page && matches!(was.pages.last(), Some(DetailKey::Pr { .. })) => {
                    let key = DetailKey::Pr { repo: 0, id: ids[n] };
                    main.update(cx, |m, cx| {
                        m.reading.drop_kept(|k| *k == key);
                        keep(m, &key);
                        m.switch_to_key(key.clone(), cx);
                    });
                    if was.pages.last() != Some(&key) {
                        walked.pages.pop();
                        if walked.pages.last() != Some(&key) {
                            walked.pages.push(key);
                        }
                        walked.ahead.clear();
                    }
                }
                Act::Back(way) => {
                    let trunk = DetailKey::Repo { repo: 0, file: None };
                    main.update(cx, |m, _| {
                        if m.reading.detail_key.as_ref() != Some(&trunk) {
                            m.reading.drop_kept(|k| *k == trunk);
                            keep(m, &trunk);
                        }
                    });
                    let names = main.read_with(cx, |m, _| m.page_above());
                    let code = main.read_with(cx, |m, _| m.on_code_page());
                    if matches!(way, Way::Swipe) && (code || was.settings || at_list) {
                        let before = stands(&main, cx);
                        swipes(cx, &[(60., 0.); 10]);
                        comes_to_rest(cx);
                        assert_eq!(stands(&main, cx), before, "{said}: nothing to swipe away");
                        continue;
                    }
                    let back = cx.debug_bounds("button back");
                    assert!(!code || back.is_none(), "{said}: Back on the code page");
                    let parts = ["path-part-1", "path-part-0"].into_iter().find_map(|p| cx.debug_bounds(p));
                    let (way, back) = match way {
                        Way::Path => (Way::Strip, parts.or(back)),
                        way => (way, back),
                    };
                    match (way, back) {
                        (Way::Strip, None) if code => {
                            let out =
                                cx.debug_bounds("button shrink-window").expect("the way out of the code");
                            cx.simulate_click(out.center(), Modifiers::none());
                        }
                        (Way::Strip, Some(back)) => cx.simulate_click(back.center(), Modifiers::none()),
                        (Way::Strip, None) => {
                            assert!(was.settings || at_list, "{said}: no Back in the strip");
                            main.update_in(cx, |m, window, cx| m.go_up(window, cx));
                        }
                        (Way::Path, _) => unreachable!("said above"),
                        (Way::Escape, _) => cx.simulate_keystrokes("escape"),
                        (Way::Swipe, _) => {
                            let front = main.read_with(cx, |m, _| m.stood());
                            pulls(cx, &[(60., 0.); 10]);
                            cx.run_until_parked();
                            let behind = main.update(cx, |m, _| m.stood_behind()).expect("a page behind");
                            assert_eq!(main.read_with(cx, |m, _| m.stood()), front, "{said}: only drawn");
                            lifts(cx);
                            comes_to_rest(cx);
                            assert_eq!(
                                main.read_with(cx, |m, _| m.stood()),
                                behind,
                                "{said}: what was shown"
                            );
                        }
                        (Way::Mouse, _) => {
                            let button = MouseButton::Navigate(NavigationDirection::Back);
                            cx.simulate_mouse_down(point(px(400.), px(400.)), button, Modifiers::none());
                        }
                    }
                    // A commit stands under the nearest page that can hold it. A file's place there is its repository's.
                    let holds = |key: &DetailKey| !matches!(key, DetailKey::Commit { .. });
                    let last = was.pages.last();
                    let commit = matches!(last, Some(DetailKey::Commit { .. }));
                    let holder = if commit { was.pages.iter().rfind(|key| holds(key)) } else { last };
                    let to_trunk = match holder {
                        Some(DetailKey::Repo { file, .. }) => commit || file.is_some(),
                        _ => false,
                    };
                    match () {
                        _ if was.settings => walked.settings = false,
                        _ if was.history => walked.history = false,
                        _ if over => {}
                        // A file that was not come to from its repository's page goes, and the page has its place.
                        _ if way.climbs() && to_trunk && !was.pages.contains(&trunk) => {
                            walked.pages.pop();
                            walked.pages.push(trunk);
                            walked.ahead.clear();
                        }
                        _ => {
                            let left = match way.climbs() {
                                true if to_trunk => {
                                    was.pages.iter().rposition(|p| *p == trunk).map_or(0, |at| at + 1)
                                }
                                true if commit => was.pages.iter().rposition(holds).map_or(0, |at| at + 1),
                                true => 0,
                                false => was.pages.len().saturating_sub(1),
                            };
                            let mut gone = walked.pages.split_off(left);
                            // What was not read is not come back to.
                            if !read {
                                gone.pop();
                            }
                            walked.ahead.extend(gone.into_iter().rev());
                        }
                    }
                    if !was.settings && !at_list && (way.climbs() || over || was.history) {
                        assert_eq!(names.as_ref(), walked.pages.last(), "{said}: what the button says");
                    }
                    if way.climbs() && on_page {
                        assert!(!stands(&main, cx).3, "{said}: up is a page itself, not its commits");
                    }
                    if over && on_page {
                        assert!(!stands(&main, cx).3, "{said}: its own page stands");
                    }
                    if on_page {
                        let code = main.read_with(cx, |m, _| m.on_code_page());
                        assert!(!code, "{said}: it leads to a page, never into its code");
                    }
                }
                Act::Forward => {
                    let button = MouseButton::Navigate(NavigationDirection::Forward);
                    cx.simulate_mouse_down(point(px(400.), px(400.)), button, Modifiers::none());
                    if !was.settings && !was.history {
                        walked.pages.extend(walked.ahead.pop());
                    }
                }
                _ => {}
            }
            cx.run_until_parked();
            if main.read_with(cx, |m, _| m.path().is_some()) {
                let doubled = ["button shrink-window", "button activity", "place-menu", "stack-switch"];
                assert!(doubled.iter().all(|way| cx.debug_bounds(way).is_none()), "{said}: beside the path");
                assert!(cx.debug_bounds("path-here").is_some(), "{said}: no path");
            }
            let (key, history, settings, _) = stands(&main, cx);
            match walked.settings {
                // What stood there comes back when Settings closes.
                true => assert!(settings, "{said}"),
                false => {
                    let ahead = walked.ahead.clone();
                    let now = Walked { pages: key.into_iter().collect(), ahead, history, settings };
                    let pages = walked.pages.last().cloned().into_iter().collect();
                    assert_eq!(now, Walked { pages, ..walked.clone() }, "{said}");
                }
            }
        }
    }

    /// The title in the strip lies on the grip that moves the window: a press on it goes to the top, and is not
    /// the start of a move.
    fn title_is_no_grip(cx: &mut TestAppContext) {
        let (main, cx, _fake, _, _dir) = page_up(cx);
        main.update(cx, |m, cx| {
            m.settings = None;
            crate::frames::notify(cx);
        });
        cx.simulate_resize(size(px(1440.), px(300.)));
        cx.run_until_parked();
        let down = |m: &mut Main, cx: &mut Context<Main>| {
            m.reading.detail_view.overview.set_offset(point(px(0.), px(-200.)));
            crate::frames::notify(cx);
        };
        main.update(cx, down);
        cx.run_until_parked();
        main.update(cx, |_, cx| crate::frames::notify(cx));
        cx.run_until_parked();
        let title = cx.debug_bounds("title-in-strip").expect("the title in the strip");
        cx.simulate_click(title.center(), Modifiers::none());
        assert_eq!(crate::app::GRIPPED.get(), 0);
        assert_eq!(main.read_with(cx, |m, _| m.reading.detail_view.overview.offset().y), px(0.));
        cx.simulate_click(point(title.right() + px(40.), title.center().y), Modifiers::none());
        assert_eq!(crate::app::GRIPPED.get(), 1, "beside it the window moves");
    }

    #[test]
    fn a_press_on_the_title_in_the_strip_moves_no_window() {
        crate::app::keyboard::tests::as_the_window(title_is_no_grip);
    }

    /// What lies behind a page is known by its visit, also where a tab has let go of its oldest ones.
    fn a_long_way(cx: &mut TestAppContext) {
        let (main, cx, fake, first, _dir) = page_up(cx);
        let ids: Vec<u64> = (0..30).map(|n| fake.open_as("ann", &format!("b{n}"), "main")).collect();
        let go = |cx: &mut VisualTestContext, id: u64| {
            main.update(cx, |m, cx| {
                m.reading.kept.push(page_of(&fake, id));
                m.go_in_place(DetailKey::Pr { repo: 0, id }, cx);
            });
            cx.run_until_parked();
        };
        main.update(cx, |m, _| m.settings = None);
        go(cx, first);
        ids.iter().for_each(|id| go(cx, *id));
        let (last, link) = (*ids.last().unwrap(), first);
        main.update(cx, |m, cx| m.switch_tab(None, cx));
        go(cx, last);
        go(cx, link);
        for behind in [Some(DetailKey::Pr { repo: 0, id: last }), None] {
            main.update_in(cx, |m, window, cx| m.page_back(window, cx));
            assert_eq!(main.read_with(cx, |m, _| m.reading.detail_key.clone()), behind);
        }
    }

    #[test]
    fn back_finds_its_way_after_many_pages() {
        crate::app::keyboard::tests::as_the_window(a_long_way);
    }

    /// The way back and the way forward go past the code that was open on a page.
    fn past_the_code(cx: &mut TestAppContext) {
        let (main, cx, fake, first, _dir) = page_up(cx);
        let second = fake.open_as("ann", "two", "main");
        for id in [first, second] {
            main.update(cx, |m, cx| {
                m.settings = None;
                m.reading.kept.push(page_of(&fake, id));
                m.go_in_place(DetailKey::Pr { repo: 0, id }, cx);
                m.reading.open_files(cx);
            });
            cx.run_until_parked();
            assert!(main.read_with(cx, |m, _| m.on_code_page() && !m.goes_back()));
        }
        for (forward, id) in [(false, first), (true, second)] {
            main.update(cx, |m, cx| {
                assert!(m.go_back(forward, cx));
                assert_eq!(m.reading.detail_key, Some(DetailKey::Pr { repo: 0, id }));
                assert!(m.reading.pane == Pane::Overview && m.goes_back(), "the page of #{id}");
            });
        }
    }

    #[test]
    fn the_way_back_and_forward_goes_past_the_code() {
        crate::app::keyboard::tests::as_the_window(past_the_code);
    }

    /// What a commit changed of one kind has no page under it, as the commit has none: the way back finds it as it
    /// was left, read or still to be read.
    fn a_commits_kind(cx: &mut TestAppContext) {
        let (main, cx, _fake, first, _dir) = page_up(cx);
        let commit = DetailKey::Commit { repo: 0, sha: "a".repeat(40) };
        let kind = DetailKey::kind_of(&commit, murdock_core::review::kinds::Kind::Docs);
        for reads in [true, false] {
            main.update(cx, |m, cx| {
                m.settings = None;
                m.reading.drop_kept(|k| *k == kind);
                if reads {
                    let change = crate::page::tests::commit_change();
                    m.reading.kept.push((kind.clone(), change, std::time::Instant::now()));
                }
                m.go_in_place(kind.clone(), cx);
                assert!(m.reading.pane == Pane::Files, "read: {reads}");
                m.go_in_place(DetailKey::Pr { repo: 0, id: first }, cx);
                assert!(m.go_back(false, cx));
                assert_eq!(m.reading.detail_key.as_ref(), Some(&kind));
                assert!(m.reading.pane == Pane::Files, "read: {reads}");
            });
        }
    }

    #[test]
    fn the_way_back_leaves_a_commits_kind_as_it_was() {
        crate::app::keyboard::tests::as_the_window(a_commits_kind);
    }

    /// Settings left for something else than what it was opened over gives nothing back later.
    fn settings_forgets(cx: &mut TestAppContext) {
        let (main, cx, _fake, id, _dir) = page_up(cx);
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.open_pr(0, id, cx);
            m.open_settings(None, window, cx);
            m.leave_settings(window, cx);
            assert!(!m.at_home(), "it gives the page back");
            m.open_settings(None, window, cx);
            m.drop_settings();
            m.open_settings(None, window, cx);
            m.leave_settings(window, cx);
            assert!(m.at_home());
        });
    }

    #[test]
    fn settings_gives_back_only_what_it_was_opened_over() {
        crate::app::keyboard::tests::as_the_window(settings_forgets);
    }

    #[test]
    fn the_arrow_goes_up_and_the_mouse_goes_back() {
        let config = ProptestConfig { cases: 48, failure_persistence: None, ..Default::default() };
        let held = TestRunner::new(config).run(&acts(), |acts| {
            crate::app::keyboard::tests::as_the_window(|cx| one_page_back(cx, &acts));
            Ok(())
        });
        held.unwrap_or_else(|why| panic!("{why}"));
    }

    /// The way passes twice through the tab the repository's page is in.
    #[test]
    fn up_from_a_file_finds_its_repository_behind_a_tab_come_back_to() {
        for way in [Way::Strip, Way::Path, Way::Escape] {
            let acts = [
                Act::Repo(None, false),
                Act::Tag(0, false),
                Act::Opens(0, false),
                Act::Tag(0, true),
                Act::Opens(0, false),
                Act::Repo(Some("a.rs"), false),
                Act::Back(way),
            ];
            crate::app::keyboard::tests::as_the_window(|cx| one_page_back(cx, &acts));
        }
    }

    /// The tag was opened first, and has nothing to do with the commit.
    #[test]
    fn a_commit_of_the_repository_goes_up_to_it_and_not_to_a_tag_seen_before() {
        for way in [Way::Strip, Way::Path, Way::Escape] {
            let acts =
                [Act::Tag(0, false), Act::Repo(None, false), Act::Commit(0, false, true), Act::Back(way)];
            crate::app::keyboard::tests::as_the_window(|cx| one_page_back(cx, &acts));
        }
    }

    /// A branch that went while Settings was open is not gone forward to.
    #[test]
    fn forward_skips_what_went_behind_settings() {
        crate::app::keyboard::tests::as_the_window(|cx| {
            let (main, cx, fake, first, _dir) = page_up(cx);
            let (stays, goes) = (first, fake.open_as("ann", "goes", "main"));
            main.update_in(cx, |m, window, cx| {
                m.settings = None;
                for id in [stays, goes] {
                    m.reading.kept.push(page_of(&fake, id));
                }
                m.switch_tab(None, cx);
                m.open_pr(0, stays, cx);
                m.go_in_place(DetailKey::Pr { repo: 0, id: goes }, cx);
                m.page_back(window, cx);
                m.page_back(window, cx);
                assert!(m.at_home() && m.nav.ahead.iter().any(|a| a.goes_to(goes)));
                m.page_forward(cx);
                m.page_back(window, cx);
                m.open_history(window, cx);
                m.open_settings(None, window, cx);
                m.close_tabs_where(|key| *key == DetailKey::Pr { repo: 0, id: goes }, cx);
                m.leave_settings(window, cx);
                assert!(!m.nav.ahead.is_empty() && !m.nav.ahead.iter().any(|a| a.goes_to(goes)));
            });
        });
    }

    /// The law: wherever one goes from the list, it comes back as it was left: scrolled to the same place, with
    /// the same tab, search and people, and the mark on the row that was opened.
    fn list_as_left(cx: &mut TestAppContext) {
        let (main, cx, fake, first, _dir) = page_up(cx);
        let mut ids: Vec<u64> = (0..40).map(|n| fake.open_as("ann", &format!("b{n}"), "main")).collect();
        ids.push(first);
        let infos: Vec<_> =
            ids.iter().map(|id| of_pull_request(&fake.get_pr(*id).unwrap(), "main")).collect();
        main.update(cx, |m, cx| {
            m.settings = None;
            m.reading.detail_key = None;
            m.reading.detail = None;
            m.repos.iter_mut().for_each(|r| r.read = Read::held(Load::Ready(infos.clone())));
            m.nav.place = crate::app::selector::Place::repo(0);
            m.set_refine(Filter::parse("work"), cx);
            m.rebuild_list();
        });
        cx.run_until_parked();
        // In a narrow window History's icon stands over the rows: a press on it is not theirs.
        cx.simulate_resize(size(px(420.), px(700.)));
        cx.run_until_parked();
        let icon = cx.debug_bounds("button activity").expect("History in its corner");
        cx.simulate_click(point(icon.right() - px(2.), icon.center().y), Modifiers::none());
        cx.run_until_parked();
        assert!(main.read_with(cx, |m, _| m.history.history_view && m.reading.detail_key.is_none()));
        main.update_in(cx, |m, window, cx| m.page_back(window, cx));
        cx.simulate_resize(size(px(1440.), px(900.)));
        let held = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            main.read_with(cx, |m, _| {
                let scroll = m.home.scroll.offset();
                let f = &m.home.list_filter;
                (scroll, f.view, f.refine.to_string(), m.home.cursor.resting())
            })
        };
        let rows = main.read_with(cx, |m, _| match m.home.shown() {
            Load::Ready(rows) => {
                rows.iter().filter_map(|r| r.branches().first()?.pr.as_ref().map(|p| p.id)).collect()
            }
            _ => Vec::new(),
        });
        assert!(rows.len() > 20, "a list longer than the window: {}", rows.len());
        for (row, away) in [(12usize, 0usize), (14, 1), (15, 2), (13, 3), (16, 4)] {
            main.update(cx, |m, cx| {
                m.home.scroll.set_offset(point(px(0.), px(-400.)));
                m.home.cursor.land(row);
                crate::frames::notify(cx);
            });
            let left = held(cx);
            assert_eq!(left.0.y, px(-400.), "the list is scrolled");
            let change = |id| page_of(&fake, id);
            main.update_in(cx, |m, window, cx| {
                m.reading.kept.push(change(rows[row]));
                m.open_pr(0, rows[row], cx);
                match away {
                    1 => m.open_history(window, cx),
                    2 => {
                        m.reading.kept.push(change(rows[0]));
                        m.go_in_place(DetailKey::Pr { repo: 0, id: rows[0] }, cx);
                    }
                    3 => {
                        m.open_settings(None, window, cx);
                        m.leave_field(window, cx);
                    }
                    _ => {}
                }
            });
            cx.run_until_parked();
            if away == 4 {
                swipes(cx, &[(60., 0.); 10]);
                comes_to_rest(cx);
            }
            for _ in 0..[1, 2, 2, 2, 0][away] {
                main.update_in(cx, |m, window, cx| m.page_back(window, cx));
                cx.run_until_parked();
            }
            assert!(main.read_with(cx, |m, _| m.at_home()), "home after way {away}");
            assert_eq!(held(cx), left, "after way {away}");
        }
    }

    #[test]
    fn the_list_comes_back_as_it_was_left() {
        crate::app::keyboard::tests::as_the_window(list_as_left);
    }

    /// Nothing moves under the pointer: read again there, every row keeps its group, whatever its word says now.
    /// Read again without it, or come back to, each stands in its own, and the cursor is on the row it was on.
    fn groups_wait(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let [first, other] = ["early", "later"].map(|b| fake.open_as("ann", b, "main"));
        let infos = |drafts: bool| -> Vec<_> {
            let one = |id: &u64| {
                let mut pr = fake.get_pr(*id).unwrap();
                pr.draft = drafts && *id == other;
                of_pull_request(&pr, "main")
            };
            [first, other].iter().map(one).collect()
        };
        let shown = |m: &Main| -> Vec<String> {
            let Load::Ready(rows) = m.home.shown() else { return Vec::new() };
            let says = |r: &crate::app::list::Row| match r {
                crate::app::list::Row::Head(h) => h.says().to_string(),
                r => r.branches().iter().map(|i| i.branch.clone()).collect(),
            };
            rows.iter().map(says).collect()
        };
        main.update(cx, |m, _| {
            on_the_list(m);
            lists(m, infos(true));
            let was = shown(m);
            assert!(was.contains(&"Not ready yet".to_string()), "{was:?}");
            let at = was.iter().position(|r| r == "later").unwrap();
            m.home.cursor.land(at);

            m.home.over = true;
            lists(m, infos(false));
            assert_eq!(shown(m), was, "under the pointer");

            m.home.over = false;
            lists(m, infos(false));
            let now = shown(m);
            assert!(!now.contains(&"Not ready yet".to_string()), "{now:?}");
            assert_eq!(now[m.home.cursor.resting()], "later", "the cursor went with its row");

            m.home.over = true;
            lists(m, infos(true));
            assert_eq!(shown(m), now, "held again");
            m.regroup();
            assert_eq!(shown(m), was, "and settled as the list is come back to");
        });
    }

    /// Other rows come in over the one a card is up for: it stays that one's, and goes when its row does.
    fn card_follows(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let ids = ["early", "later", "new"].map(|b| fake.open_as("ann", b, "main"));
        let info = |id: u64, day: u32| {
            let mut info = of_pull_request(&fake.get_pr(id).unwrap(), "main");
            info.updated = format!("2026-09-{day:02}T10:00:00Z");
            info
        };
        let card = |m: &Main| -> Option<String> {
            let ix = m.related.up()?;
            m.home.branch_at(ix).map(|(_, i)| i.branch)
        };
        main.update(cx, |m, cx| {
            on_the_list(m);
            lists(m, vec![info(ids[0], 2), info(ids[1], 1)]);
            let Load::Ready(rows) = m.home.shown() else { panic!("rows") };
            let at = rows.iter().position(|r| r.branches().iter().any(|i| i.branch == "later")).unwrap();
            m.home.cursor.land(at);
            m.look_at_row(cx);
            assert_eq!(card(m).as_deref(), Some("later"));
            lists(m, vec![info(ids[0], 2), info(ids[1], 1), info(ids[2], 3)]);
            assert_eq!(card(m).as_deref(), Some("later"), "another row is over it now");
            lists(m, vec![info(ids[0], 2), info(ids[2], 3)]);
            assert_eq!(card(m), None, "its row is gone");
        });
    }

    /// The list is read while a row's menu is up: what is picked is done to the branch the menu was raised for.
    fn menu_follows(cx: &mut TestAppContext) {
        use crate::app::{
            list::Row,
            menu::{MenuAct, MenuFor},
        };
        use murdock_core::stack::Action;
        let (main, cx, fake, _, _dir) = page_up(cx);
        let id = fake.open_as("ann", "b", "main");
        let offer = |branch: &str, day: u32| {
            let mut info = of_pull_request(&fake.get_pr(id).unwrap(), "main");
            (info.branch, info.pr, info.offer) = (branch.into(), None, true);
            info.state = BranchState::Branch { commits: 1 };
            (info.facts.local, info.updated) = (true, format!("2026-09-{day:02}T10:00:00Z"));
            info
        };
        // Whether new work is suggested is one setting for all the tests here.
        let read = |m: &mut Main, infos: Vec<murdock_core::stack::BranchInfo>| {
            let row = |info| Row::Branch { repo: 0, info: Box::new(info) };
            let rows = std::sync::Arc::new(infos.into_iter().map(row).collect::<Vec<_>>());
            m.home.list.hold(Load::Ready(rows.clone()));
            m.home.show(Some(Load::Ready(rows)));
        };
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.reading.detail_key = None;
            m.reading.detail = None;
            m.nav.place = crate::app::selector::Place::repo(0);
            read(m, vec![offer("mine", 2)]);
            let raise = |m: &mut Main, window: &mut gpui::Window, cx: &mut gpui::Context<Main>| {
                let items = m.menu_items(MenuFor::ListRow(0));
                let hide = items.iter().position(|(l, _)| l == crate::app::list::HIDE).expect("Hide");
                m.raise_menu(gpui::point(gpui::px(300.), gpui::px(300.)), items, window, cx);
                hide
            };
            let hide = raise(m, window, cx);
            read(m, vec![offer("other", 3), offer("mine", 2)]);
            assert_eq!(m.home.branch_at(0).unwrap().1.branch, "other", "another stands there now");
            // The host's own lists show rows that the list in flight has not.
            m.home.list.hold(Load::Ready(Default::default()));
            m.pick_menu(hide, window, cx);
            let hidden = |m: &Main, b: &str| {
                m.history.activity.iter().any(|a| a.text.contains(&format!("the offer on {b}")))
            };
            assert!(hidden(m, "mine") && !hidden(m, "other"));

            // One that is gone, or that waits for something else now, is left alone.
            let said = |m: &Main| {
                let done = m.history.activity.iter().filter(|a| !a.text.contains("since the menu opened"));
                (done.count(), m.history.activity.len())
            };
            let (done, all) = said(m);
            read(m, vec![offer("mine", 2)]);
            let hide = raise(m, window, cx);
            read(m, vec![offer("third", 3)]);
            m.pick_menu(hide, window, cx);
            assert_eq!(said(m), (done, all + 1), "nothing but saying so");
            let mut one = offer("third", 3);
            one.state = BranchState::Merged;
            one.facts.landed = true;
            assert_eq!(one.action(), Some(Action::Delete));
            let act = MenuAct::RowAct(DetailKey::of_info(0, &one), Action::Push);
            read(m, vec![one]);
            m.run_menu(act, window, cx);
            assert_eq!(said(m), (done, all + 2), "nothing but saying so");
        });
    }

    #[test]
    fn a_menu_acts_on_the_branch_it_was_raised_for() {
        crate::app::keyboard::tests::as_the_window(menu_follows);
    }

    #[test]
    fn a_card_stays_with_its_row() {
        crate::app::keyboard::tests::as_the_window(card_follows);
    }

    /// Narrowed to other rows the list starts again on the first, and no row is marked beside it.
    fn one_mark(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let ids = ["early", "later"].map(|b| fake.open_as("ann", b, "main"));
        main.update(cx, |m, cx| {
            on_the_list(m);
            let infos = ids.map(|id| of_pull_request(&fake.get_pr(id).unwrap(), "main")).to_vec();
            lists(m, infos);
            m.home.mark = Some(DetailKey::Pr { repo: 0, id: ids[1] });
            assert!(m.home.marked_row().is_some());
            m.set_refine(Filter::parse("work"), cx);
            assert_eq!(m.home.marked_row(), None);
        });
    }

    #[test]
    fn a_narrowed_list_marks_one_row() {
        crate::app::keyboard::tests::as_the_window(one_mark);
    }

    /// Any branch of a stack is renamed on the stack's row.
    fn renamed_in_a_stack(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let ids = [fake.open_as("ann", "under", "main"), fake.open_as("ann", "over", "under")];
        main.update_in(cx, |m, window, cx| {
            on_the_list(m);
            let mut infos = ids.map(|id| of_pull_request(&fake.get_pr(id).unwrap(), "main")).to_vec();
            infos[1].stacked = true;
            lists(m, infos);
            let Load::Ready(rows) = m.home.shown() else { panic!("rows") };
            assert!(rows.iter().any(|r| r.branches().len() == 2), "a stack");
            m.open_rename(0, "over".into(), window, cx);
            m.drop_unshown_rename();
            assert!(m.editing.rename.is_some());
        });
    }

    /// A name git does not take stays in the field, with why under it, and no row moves for either.
    fn refused_name(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&crate::keys::resolve(&Default::default()))));
        let id = fake.open_as("ann", "early", "main");
        main.update(cx, |m, cx| {
            on_the_list(m);
            lists(m, vec![of_pull_request(&fake.get_pr(id).unwrap(), "main")]);
            crate::frames::notify(cx);
        });
        cx.run_until_parked();
        let row = cx.debug_bounds("row-fill").expect("a row");
        main.update_in(cx, |m, window, cx| m.open_rename(0, "early".into(), window, cx));
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("row-fill"), Some(row), "the field moves nothing");
        cx.simulate_input("not..a name");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let typed = |cx: &mut VisualTestContext| {
            let input = main.read_with(cx, |m, _| m.editing.rename.as_ref().map(|r| r.input.clone()));
            input.map(|input| input.read_with(cx, |f, cx| f.text(cx)))
        };
        assert_eq!(typed(cx).as_deref(), Some("not..a name"), "what was typed is still there");
        let field = cx.debug_bounds("rename-field").expect("the field");
        let why = cx.debug_bounds("rename-wrong").expect("why it cannot be");
        assert!(why.top() >= field.bottom(), "{why:?} is under {field:?}");
        assert_eq!(cx.debug_bounds("row-fill"), Some(row), "the reason moves nothing");
        cx.simulate_input("x");
        cx.run_until_parked();
        assert_eq!(typed(cx).as_deref(), Some("not..a namex"));
        assert!(cx.debug_bounds("rename-wrong").is_none(), "another name is not wrong yet");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(typed(cx), None);
    }

    #[test]
    fn a_name_that_cannot_be_stays_with_why_under_it() {
        crate::app::keyboard::tests::as_the_window(refused_name);
    }

    #[test]
    fn a_branch_of_a_stack_is_renamed_on_its_row() {
        crate::app::keyboard::tests::as_the_window(renamed_in_a_stack);
    }

    /// What is still being read, or could not be, may hold what waits for you.
    fn clear_once_read(cx: &mut TestAppContext) {
        let (main, cx, fake, _, _dir) = page_up(cx);
        let mut pr = fake.get_pr(fake.open_as("ann", "early", "main")).unwrap();
        pr.draft = true;
        let says_clear = |m: &Main| match m.home.shown() {
            Load::Ready(rows) => {
                rows.iter().any(|r| matches!(r, crate::app::list::Row::Head(h) if h.turn.is_none()))
            }
            _ => false,
        };
        main.update(cx, |m, _| {
            m.settings = None;
            m.reading.detail_key = None;
            m.reading.detail = None;
            let infos = vec![of_pull_request(&pr, "main")];
            m.repos[0].read = Read::held(Load::Ready(infos));
            let session = m.repos[0].session.clone();
            m.repos.push(crate::app::Repo {
                session,
                branch: None,
                hop: None,
                read: Read::held(Load::Loading),
                tidying: false,
                outside: Default::default(),
                offline: None,
                facts: Default::default(),
            });
            m.home.top = vec![0, 1];
            m.reread_list();
            assert!(!says_clear(m), "one is still being read");
            m.repos[1].read = Read::held(Load::Failed("no answer".into()));
            m.reread_list();
            assert!(!says_clear(m), "one could not be read");
            m.repos[1].read = Read::held(Load::Ready(Vec::new()));
            m.reread_list();
            assert!(says_clear(m), "all are read");
        });
    }

    #[test]
    fn nothing_is_said_to_need_you_before_everything_is_read() {
        crate::app::keyboard::tests::as_the_window(clear_once_read);
    }

    #[test]
    fn no_row_changes_its_group_under_the_pointer() {
        crate::app::keyboard::tests::as_the_window(groups_wait);
    }

    /// The law: from every page, a key that searches, steps or takes back shows something: a field with the
    /// keyboard, another page, or words about why not.
    fn never_silent(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        let bound = crate::keys::resolve(&Default::default());
        cx.update(|_, cx| cx.bind_keys(crate::keys::bindings(&bound)));
        type Goes = fn(&mut Main, &mut Window, &mut Context<Main>);
        let pages: [(&str, Goes); 6] = [
            ("the list", |_, _, _| {}),
            ("a pull request", |_, _, _| {}),
            ("its code", |m, _, cx| m.reading.open_files(cx)),
            ("History", |m, window, cx| m.open_history(window, cx)),
            ("History over an open search", |m, window, cx| {
                m.open_find(window, cx);
                m.open_history(window, cx)
            }),
            ("Settings", |m, window, cx| m.open_settings(None, window, cx)),
        ];
        for (page, goes) in pages {
            for key in ["find", "search", "search-files", "find-next", "find-prev", "reopen-tab"] {
                main.update_in(cx, |m, window, cx| {
                    m.settings = None;
                    m.notices.toasts = Default::default();
                    m.history.closed = crate::history::Trail::new(1);
                    m.close_palette(cx);
                    m.switch_tab(None, cx);
                    m.clear_filter(cx);
                    m.tabs.clear();
                    if page != "the list" {
                        m.reading.kept.push(page_of(&fake, id));
                        m.open_pr(0, id, cx);
                    }
                    goes(m, window, cx);
                    m.leave_field(window, cx);
                });
                cx.run_until_parked();
                let keys = bound.iter().find(|b| b.name == key).unwrap().keys[0].clone();
                cx.simulate_keystrokes(&keys);
                cx.run_until_parked();
                let typing = cx.update(|window, cx| crate::field::typing(window, cx));
                let on_screen = cx.update(|window, cx| main.read(cx).focus.contains_focused(window, cx));
                let said = main.read_with(cx, |m, _| !m.notices.toasts.is_empty());
                assert!(typing || said, "{key} on {page}");
                assert!(
                    !typing || on_screen,
                    "{key} on {page}: the field with the keyboard is on the screen"
                );
            }
        }
    }

    #[test]
    fn a_key_never_does_nothing() {
        crate::app::keyboard::tests::as_the_window(never_silent);
    }

    /// A push from another page opens a pull request for a branch whose page was left behind: that page is the pull
    /// request's, come back to or in a tab of its own.
    fn draft_opened(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        let late = fake.open_as("ann", "late", "main");
        let draft = DetailKey::Draft { repo: 0, branch: "late".into() };
        main.update(cx, |m, cx| {
            m.settings = None;
            m.switch_tab(None, cx);
            m.tabs.clear();
            let opened = of_pull_request(&fake.get_pr(late).unwrap(), "main");
            let mut before = opened.clone();
            before.pr = None;
            let read = |m: &mut Main, info: &murdock_core::stack::BranchInfo| {
                m.repos[0].read = Read::held(Load::Ready(vec![info.clone()]));
                m.reread_list();
            };
            for back in [true, false] {
                read(m, &before);
                m.tabs.clear();
                m.active = None;
                let diff = murdock_core::review::parse("", murdock_core::review::Scope::Staged);
                let of = LocalPr { branch: "late".into(), ..crate::change::tests::local_pr() };
                let c = crate::change::Change::from_local_pr(DraftDetail::of(of, diff, Docs::default()));
                m.reading.kept.push((draft.clone(), c, std::time::Instant::now()));
                m.open_key(draft.clone(), cx);
                assert_eq!(m.reading.detail_key, Some(draft.clone()));
                if back {
                    m.go_in_place(DetailKey::Pr { repo: 0, id }, cx);
                }
                read(m, &opened);
                match back {
                    true => assert!(m.go_back(false, cx)),
                    false => m.drafts_opened(cx),
                }
                let now = DetailKey::Pr { repo: 0, id: late };
                assert_eq!(m.reading.detail_key.as_ref(), Some(&now), "back: {back}");
                assert_eq!(m.tabs[m.active.unwrap()].key, now);
            }

            // Open in a tab of its own already, that tab comes to the front.
            m.tabs.clear();
            m.active = None;
            read(m, &before);
            m.open_key(DetailKey::Pr { repo: 0, id: late }, cx);
            m.switch_tab(None, cx);
            m.open_key(draft.clone(), cx);
            read(m, &opened);
            m.drafts_opened(cx);
            assert_eq!(m.reading.detail_key, Some(DetailKey::Pr { repo: 0, id: late }));
            assert_eq!((m.tabs.len(), m.active), (1, Some(0)));
        });
    }

    #[test]
    fn a_page_left_before_its_pull_request_was_opened_is_that_pull_requests() {
        crate::app::keyboard::tests::as_the_window(draft_opened);
    }

    const HERE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    /// The rows hear of a commit before the page does, or the page before the rows: whichever it is, no Merge is
    /// offered that leaves the commit out.
    fn no_merge_past_a_commit(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        main.update(cx, |m, cx| {
            m.settings = None;
            let mut pr = fake.get_pr(id).unwrap();
            (pr.author_is_me, pr.draft) = (true, false);
            let mut info = of_pull_request(&pr, "main");
            (info.facts.local, info.facts.on_origin, info.facts.head) = (true, true, Some(HERE.into()));
            murdock_core::stack::restate(&mut info);
            let row = |m: &mut Main, info: &murdock_core::stack::BranchInfo| {
                m.repos[0].read = Read::held(Load::Ready(vec![info.clone()]));
                m.reread_list();
            };
            let offers = |m: &Main| {
                let items = m.menu_items(crate::app::MenuFor::Change);
                items.iter().any(|(says, _)| says.starts_with("Merge into"))
            };
            let key = DetailKey::Pr { repo: 0, id };
            let page = |m: &mut Main, ahead: bool, cx: &mut Context<Main>| {
                let mut c = crate::change::tests::pr_change(Vec::new());
                c.pr = Some(pr.clone());
                // Bitbucket names its head by twelve digits.
                c.source.as_mut().unwrap().rev = Some(HERE[..12].into());
                c.here.known = true;
                c.here.refs.ahead = ahead.then(Default::default);
                m.deliver(&key, Ok(c), cx);
            };
            row(m, &info);
            page(m, false, cx);
            assert!(offers(m), "nothing waits for a push");
            assert!(!m.outrun(&key, m.reading.detail().and_then(Load::ready).unwrap()));

            let mut told = info.clone();
            (told.facts.unpushed, told.facts.ahead, told.facts.head) = (true, 1, Some("b".repeat(40)));
            murdock_core::stack::restate(&mut told);
            row(m, &told);
            assert!(!offers(m), "the rows know of a commit");
            assert!(
                m.outrun(&key, m.reading.detail().and_then(Load::ready).unwrap()),
                "and the page is read again"
            );

            row(m, &info);
            page(m, true, cx);
            assert!(!offers(m), "the page knows of a commit");

            told.state = BranchState::Outdated { onto: "main".into(), ahead: 1, draft: false, new: None };
            page(m, false, cx);
            row(m, &told);
            assert!(!offers(m), "main moved as well");
        });
    }

    #[test]
    fn no_merge_is_offered_that_leaves_a_commit_out() {
        crate::app::keyboard::tests::as_the_window(no_merge_past_a_commit);
    }

    /// The menu has the restack the page's button is.
    fn restack_in_menu(cx: &mut TestAppContext) {
        let (main, cx, fake, id, _dir) = page_up(cx);
        main.update(cx, |m, _| {
            m.settings = None;
            let mut pr = fake.get_pr(id).unwrap();
            (pr.author_is_me, pr.draft) = (true, false);
            let mut info = of_pull_request(&pr, "main");
            info.facts.local = true;
            for waits in [false, true] {
                (info.facts.behind, info.facts.needs_update) = (waits, waits);
                murdock_core::stack::restate(&mut info);
                m.repos[0].read = Read::held(Load::Ready(vec![info.clone()]));
                m.reread_list();
                let items = m.menu_items(crate::app::MenuFor::Change);
                assert_eq!(items.iter().any(|(says, _)| says == "Restack"), waits);
            }
        });
    }

    #[test]
    fn the_menu_restacks_what_waits_for_it() {
        crate::app::keyboard::tests::as_the_window(restack_in_menu);
    }
}
