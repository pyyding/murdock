//! The path in the strip, over a tag and a commit: the repository, the pull request, and where one is. Each part before
//! the last goes to its page. In a narrow window the pull request's title is cut first, down to its number, then the
//! repository's name.

use super::{
    Main,
    filter::View,
    tabs::{ChangeKey, DetailKey},
};
use crate::{
    icon::{self, Icon},
    theme::Theme,
    ui::{Tips, control},
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, SharedString, div, px};

/// What a part of the path goes to.
#[derive(Clone)]
enum Above {
    /// The list of tags.
    Tags,
    Page(DetailKey),
}

/// What follows the repository.
pub(super) struct Path {
    above: Vec<Above>,
    here: Here,
}

enum Here {
    Words(SharedString),
    /// The control that steps through the commits (`commitswitch`).
    Commits,
}

/// At both sides of a part's words.
const PAD: f32 = 6.;
/// A title no number stands before is cut to this.
const TITLE_LEAST: f32 = 48.;
/// What is left of a file's path before the repository's name is cut.
const PATH_LEAST: f32 = 96.;

impl Main {
    /// None where the strip is not a path: on the list, a pull request's own page, and any page's code.
    pub(super) fn path(&self) -> Option<Path> {
        if self.covered() || self.on_code_page() {
            return None;
        }
        let key = self.reading.detail_key.as_ref()?;
        if let DetailKey::Repo { file, .. } = key {
            let here = Here::Words(file.clone()?.into());
            return Some(Path { above: Vec::new(), here });
        }
        let (ChangeKey::Commit { .. } | ChangeKey::Tag { .. }) = key.change() else { return None };
        let mut up: Vec<_> = std::iter::successors(self.above_of(key), |key| self.above_of(key)).collect();
        // The repository's own name stands before the path, and goes to its page (`repo_way`).
        up.retain(|key| !matches!(key, DetailKey::Repo { .. }));
        let under_tags = matches!(up.last().unwrap_or(key), DetailKey::Tag { .. });
        let tags = under_tags.then_some(Above::Tags);
        let above = tags.into_iter().chain(up.into_iter().rev().map(Above::Page)).collect();
        let here = match key {
            DetailKey::Kind { kind, .. } => Here::Words(kind.label().into()),
            _ if self.commits_in_front() => Here::Commits,
            key => Here::Words(key.target().into()),
        };
        Some(Path { above, here })
    }

    /// The repository whose page is over what is in front.
    fn under_repo(&self) -> Option<usize> {
        let front = self.reading.detail_key.as_ref()?;
        let top = std::iter::successors(self.above_of(front), |key| self.above_of(key)).last()?;
        matches!(top, DetailKey::Repo { .. }).then(|| top.repo())
    }

    /// Over a file of a repository, or a commit opened from its page, its name goes to its page, and not to the list as it does elsewhere.
    pub(super) fn repo_way(&self, t: &Theme, most: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let repo = self.under_repo()?;
        let named = &self.repos.get(repo)?.session.repo;
        let name = SharedString::from(named.repo.clone());
        let picture = self.who.repo_logos.get(&named.full_name().to_ascii_lowercase());
        let part = div()
            .id("repo-way")
            .debug_selector(|| "repo-way".into())
            .flex()
            .items_center()
            .gap_2()
            .min_w(px(TITLE_LEAST))
            .max_w(px(most))
            .h(px(crate::theme::STRIP_ITEM_H))
            .px(px(PAD))
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(crate::ui::column_hover(t)))
            .child(crate::ui::repo_mark(&name, picture, icon::SIZE))
            .child(div().min_w_0().truncate().child(name.clone()))
            .tip("Back to the repository's page");
        let part = control(t, part).named(gpui::Role::Button, Some(name));
        let up = move |this: &mut Self, _: &ClickEvent, _: &mut gpui::Window, cx: &mut Context<Self>| {
            this.climb_to(Some(DetailKey::Repo { repo, file: None }), cx);
            crate::frames::notify(cx);
        };
        Some(part.on_click(cx.listener(up)).into_any_element())
    }

    /// What stands in the path for `key`: what is never cut, and what is.
    fn named_in_path(&self, key: &DetailKey) -> (Option<SharedString>, Option<SharedString>) {
        let title = self.held_page(key).map(|c| c.title().to_string().into());
        match key {
            DetailKey::Pr { .. } => (Some(key.target().into()), title),
            DetailKey::Draft { branch, .. } => (None, title.or_else(|| Some(branch.clone().into()))),
            key => (Some(key.target().into()), None),
        }
    }

    pub(super) fn path_parts(&self, path: Path, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let sign = || icon::draw(Icon::ChevronRight, t.text_placeholder).size(px(icon::SIZE_SM)).flex_none();
        let of_repo = self.reading.on_repo().is_some();
        let mut parts = Vec::new();
        for (ix, above) in path.above.into_iter().enumerate() {
            let (number, title) = match &above {
                Above::Tags => (Some(View::Tags.label().into()), None),
                Above::Page(key) => self.named_in_path(key),
            };
            let least = 2. * PAD + number.as_ref().map_or(TITLE_LEAST, |n| self.word_w(n, cx));
            let says = number.iter().chain(&title).map(|s| s.as_ref()).collect::<Vec<_>>().join(" ");
            let says = SharedString::from(says);
            let part = div()
                .id(("path-part", ix))
                .debug_selector(move || format!("path-part-{ix}"))
                .role(gpui::Role::Button)
                .aria_label(says.clone())
                .flex()
                .items_center()
                .gap_2()
                // All of what is missing is its own, before the repository's name gives way.
                .flex_shrink(10_000_000.)
                .min_w(px(least))
                .overflow_hidden()
                .h(px(crate::theme::STRIP_ITEM_H))
                .px(px(PAD))
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(crate::ui::column_hover(t)))
                .children(number.map(|n| div().flex_none().text_color(t.text_muted).child(n)))
                .children(title.map(|title| {
                    let cut =
                        div().id("title").min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
                    cut.child(title.clone()).tip_when_cut(title)
                }));
            let part = control(t, part).named(gpui::Role::Button, Some(says)).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    match &above {
                        Above::Tags => this.climb_to_tags(cx),
                        Above::Page(key) => this.climb_to(Some(key.clone()), cx),
                    }
                    crate::frames::notify(cx);
                },
            ));
            parts.extend([sign().into_any_element(), part.into_any_element()]);
        }
        // A file's path is the only one of these that can be longer than the strip.
        let words = |says| {
            // It is cut before the repository's name gives way.
            let here = div().debug_selector(|| "path-here".into()).min_w_0().overflow_hidden();
            let here = here.when(of_repo, |d| d.flex_shrink(10_000_000.).min_w(px(PATH_LEAST)));
            here.text_ellipsis_start().px(px(PAD)).whitespace_nowrap().text_color(t.text_muted).child(says)
        };
        let here = match path.here {
            Here::Words(says) => Some(words(says)),
            Here::Commits => self.commit_switch(0., t, cx),
        };
        parts.push(sign().into_any_element());
        parts.extend(here.map(IntoElement::into_any_element));
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        keyboard::tests::{Still, as_the_window},
        stackswitch::tests as stack,
    };
    use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, size};

    const NAME: &str =
        "PAY-412 Per-workspace rate limits on the usage endpoints, and what they say when they are hit";

    /// The page of `s1`, #101, its title long.
    fn opened(cx: &mut TestAppContext, f: impl FnOnce(&Entity<Main>, &mut VisualTestContext)) {
        let (main, cx, _, _, _dir) = crate::app::detail::read::follows_writes::page_up(cx);
        let mut infos = stack::stack(2);
        infos[0].pr.as_mut().unwrap().title = NAME.into();
        stack::shows(&main, cx, &infos, 0);
        f(&main, cx)
    }

    /// The repository's name cut down to its picture.
    const PICTURE: f32 = crate::icon::SIZE + 13.;

    fn commit(main: &Entity<Main>, cx: &mut VisualTestContext, reads: bool) {
        let key = DetailKey::Commit { repo: 0, sha: "fd5ebad".repeat(6) };
        main.update(cx, |m, cx| {
            m.reading.drop_kept(|k| *k == key);
            if reads {
                let change = crate::page::tests::commit_change();
                m.reading.kept.push((key.clone(), change, std::time::Instant::now()));
            }
            m.go_in_place(key, cx);
        });
        cx.run_until_parked();
    }

    fn at(cx: &mut VisualTestContext, what: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(what).unwrap_or_else(|| panic!("no {what}"))
    }

    /// The law: at any width no part of the path lies on another or on the window's close, the title is cut to its
    /// number before the repository's name gives way, and a wider window never cuts one more.
    fn widths(cx: &mut TestAppContext) {
        opened(cx, |main, cx| {
            for of in [0, 1, 12] {
                {
                    main.update(cx, |m, cx| {
                        let pr = DetailKey::Pr { repo: 0, id: 101 };
                        m.climb_to(Some(pr), cx);
                        let Some(crate::app::Load::Ready(c)) = m.reading.detail_mut() else {
                            panic!("no page")
                        };
                        // Not one of its commits, the only one, or the first.
                        c.commits = (0..of.max(1)).map(crate::app::steps::commit).collect();
                        if of > 0 {
                            c.commits[0].commit.sha = "fd5ebad".repeat(6);
                        }
                    });
                    commit(main, cx, true);
                }
                let here = if of > 0 { "commits-slot" } else { "path-here" };
                cx.simulate_resize(size(px(2000.), px(900.)));
                cx.run_until_parked();
                let whole = ["place-picker", "path-part-0"].map(|part| at(cx, part).size.width);
                let hash = at(cx, here).size.width;
                let least = main.read_with(cx, |m, cx| px(m.word_w(&"#101".into(), cx) + 2. * PAD));
                let mut had = [px(0.); 2];
                for w in (300..=1500).step_by(10) {
                    cx.simulate_resize(size(px(w as f32), px(900.)));
                    cx.run_until_parked();
                    let row = ["button back", "place-picker", "path-part-0", here].map(|p| at(cx, p));
                    let row: Vec<_> = row.into_iter().chain(cx.debug_bounds("button window-close")).collect();
                    assert!(row.windows(2).all(|two| two[0].right() <= two[1].left()), "{row:?} at {w}");
                    assert!(row.last().unwrap().right() <= px(w as f32), "past the edge at {w}");
                    let [name, title] = [row[1].size.width, row[2].size.width];
                    assert!(title >= least, "its number is cut at {w}: {title}");
                    let cut = whole[0] - name > px(0.5);
                    assert!(!cut || title - least < px(1.), "the name is cut at {w} before {title}");
                    let kept = of > 0 || hash - row[3].size.width < px(1.);
                    assert!(kept || title - least < px(1.), "the hash is cut at {w} before {title}");
                    let arrows = of <= 1 || cx.debug_bounds("commit-previous").is_some();
                    assert!(arrows || name <= px(PICTURE), "no arrows at {w}, and the name is {name}");
                    assert!(name >= had[0] && title >= had[1], "{name} and {title} at {w}, after {had:?}");
                    had = [name, title];
                }
            }
        });
    }

    #[test]
    fn the_path_holds_together_at_every_width() {
        as_the_window(widths);
    }

    /// The path stands from the press on: nothing in it moves as the commit is read.
    fn read_later(cx: &mut TestAppContext) {
        opened(cx, |main, cx| {
            commit(main, cx, true);
            let mut still = Still::of(&["button back", "place-picker", "path-part-0", "path-here"]);
            still.holds(cx, "read");
            main.update(cx, |m, cx| {
                m.reading.detail = Some(crate::app::Read::new());
                crate::frames::notify(cx);
            });
            cx.run_until_parked();
            still.holds(cx, "while it is read");
            assert!(cx.debug_bounds("button settings").is_none(), "the corner is empty from the start");
        });
    }

    #[test]
    fn the_path_does_not_wait_for_the_commit() {
        as_the_window(read_later);
    }

    /// Each part goes to its page: the repository to its list, the pull request to its page,
    /// the commit of one kind of changes to the commit. Where one is is no button.
    fn presses(cx: &mut TestAppContext) {
        opened(cx, |main, cx| {
            let page = |cx: &VisualTestContext| {
                main.read_with(cx, |m, _| (m.reading.detail_key.clone(), m.reading.pane))
            };
            let press = |cx: &mut VisualTestContext, what: &'static str| {
                let there = at(cx, what).center();
                cx.simulate_click(there, Modifiers::none());
                cx.run_until_parked();
            };
            let top = page(cx);
            for up in ["path-part-0", "path-part-1", "path-here", "place-picker"] {
                commit(main, cx, true);
                let one = page(cx);
                main.update(cx, |m, cx| {
                    let docs = murdock_core::review::kinds::Kind::Docs;
                    let kind = DetailKey::kind_of(m.reading.detail_key.as_ref().unwrap(), docs);
                    let change = crate::page::tests::commit_change();
                    m.reading.kept.push((kind.clone(), change, std::time::Instant::now()));
                    m.go_in_place(kind, cx);
                });
                cx.run_until_parked();
                let kind = page(cx);
                press(cx, up);
                match up {
                    "path-part-0" => assert_eq!(page(cx), top),
                    "path-part-1" => assert_eq!(page(cx), one),
                    "path-here" => assert_eq!(page(cx), kind),
                    _ => assert!(main.read_with(cx, |m, _| m.at_home())),
                }
                main.update(cx, |m, cx| m.climb_to(top.0.clone(), cx));
            }
        });
    }

    #[test]
    fn each_part_of_the_path_goes_to_its_page() {
        as_the_window(presses);
    }
}
