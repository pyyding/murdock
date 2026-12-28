//! "Coming in", the last group at home: the repositories that were just added and are not read yet. Nothing over it
//! moves as they land. Their rows go into the groups they belong in when the list is opened again.

use super::list::Row;
use super::row::{LateLook, late};
use super::{Load, Main, OrGone, Repo};
use crate::theme::Theme;
use crate::ui::button;
use gpui::prelude::*;
use gpui::{ClickEvent, Context, Div, Stateful};
use murdock_core::forge::{ErrorKind, registry};
use std::time::Duration;

/// The list waits this long for those that are nearly read, which then stand where they belong at once.
const WAITS: Duration = Duration::from_secs(1);

/// What a repository's line says while no row of it is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Late {
    Reading,
    /// It was read, and has none.
    Nothing,
    Offline,
    Failed(String),
}

#[derive(Debug, Default)]
pub(super) struct Coming {
    /// Each has one line, in this order.
    lines: Vec<usize>,
    /// Those of them that were read since, the first first.
    landed: Vec<usize>,
    hold: Hold,
}

#[derive(Debug, Default, PartialEq)]
enum Hold {
    #[default]
    No,
    /// The list is not shown yet.
    Waits,
    /// It is shown as soon as there is something to show.
    Up,
}

impl Coming {
    pub(super) fn begin(&mut self, repos: impl IntoIterator<Item = usize>) {
        *self = Coming { lines: repos.into_iter().collect(), landed: Vec::new(), hold: Hold::Waits };
    }

    pub(super) fn has(&self, repo: usize) -> bool {
        self.lines.contains(&repo)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub(super) fn holds_the_list(&self) -> bool {
        self.hold != Hold::No
    }

    /// Rows of it stand where they landed, which they leave when the list is opened again.
    pub(super) fn some_landed(&self) -> bool {
        !self.landed.is_empty()
    }

    pub(super) fn land(&mut self, repo: usize) {
        if self.has(repo) && !self.landed.contains(&repo) {
            self.landed.push(repo);
        }
    }

    /// The list is opened again: only what is not read yet has a line in it.
    pub(super) fn opened_again(&mut self, read: impl Fn(usize) -> bool) {
        if !self.holds_the_list() {
            self.lines.retain(|repo| !read(*repo));
            self.landed.clear();
        }
    }

    /// The first row of each repository in the place of its line, and what more they have after all of these, as they
    /// landed.
    pub(super) fn ordered<'a>(&self, rows: &[&'a Row]) -> Vec<&'a Row> {
        let of = |repo: &usize| {
            let repo = *repo;
            rows.iter().copied().filter(move |r| r.repo() == Some(repo))
        };
        let firsts = self.lines.iter().filter_map(|repo| of(repo).next());
        let more = self.landed.iter().flat_map(|repo| of(repo).skip(1));
        let unlanded = self.lines.iter().filter(|repo| !self.landed.contains(repo));
        firsts.chain(more).chain(unlanded.flat_map(|repo| of(repo).skip(1))).collect()
    }
}

impl Main {
    /// These were just added, and are being read.
    pub(super) fn coming_in(&mut self, repos: Vec<usize>, cx: &mut Context<Self>) {
        self.home.coming.begin(repos);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAITS).await;
            this.update(cx, |this, cx| {
                if this.home.coming.holds_the_list() {
                    this.home.coming.hold = Hold::Up;
                    this.rebuild_list();
                    crate::frames::notify(cx);
                }
            })
            .or_gone();
        })
        .detach();
    }

    pub(super) fn list_opened_again(&mut self) {
        let repos = &self.repos;
        self.home.coming.opened_again(|ix| repos.get(ix).is_none_or(heard_of));
    }

    /// Lets the list be shown once it is time for it.
    pub(super) fn show_what_came(&mut self) {
        let lines = &self.home.coming.lines;
        let still = lines.iter().any(|ix| self.repos.get(*ix).is_some_and(|r| r.read.reading()));
        let some = self.repos.iter().any(heard_of);
        let shows = !still || (self.home.coming.hold == Hold::Up && some);
        if self.home.coming.holds_the_list() && shows {
            self.home.coming.hold = Hold::No;
            self.list_opened_again();
        }
    }

    /// What `repo`'s line says, or none where its own rows stand there. `rows`: how many it has.
    pub(super) fn late(&self, repo: usize, rows: usize) -> Option<Late> {
        let r = self.repos.get(repo).filter(|_| self.home.coming.has(repo))?;
        let not_read = match (&r.read.state, &r.offline) {
            (Load::Loading, _) => return Some(Late::Reading),
            (Load::Failed(said), _) => Some((r.read.silence, said)),
            (Load::Ready(_), Some(down)) if !heard_of(r) => Some((Some(down.kind), &down.said)),
            (Load::Ready(_), _) => None,
        };
        let Some((kind, said)) = not_read else { return (rows == 0).then_some(Late::Nothing) };
        if r.read.reading() {
            return Some(Late::Reading);
        }
        let host = registry::info(r.session.forge.kind()).label;
        Some(match kind {
            Some(ErrorKind::Network) => Late::Offline,
            Some(ErrorKind::Timeout) => Late::Failed(format!("{host} did not answer in time")),
            Some(ErrorKind::NotFound) => {
                Late::Failed(format!("{host} has no such repository, or this account may not read it"))
            }
            Some(kind) => {
                let known = murdock_core::notice::kind_line(kind);
                Late::Failed(known.map_or_else(|| super::list::first_line(said), str::to_string))
            }
            None => Late::Failed(super::list::first_line(said)),
        })
    }

    /// Its line says that it is being read or could not be.
    pub(super) fn line_tells(&self, repo: usize) -> bool {
        self.late(repo, 1).is_some()
    }

    /// Their lines say that they are read once the computer is back online, whatever else has answered since.
    pub(super) fn some_wait_for_a_network(&self) -> bool {
        self.home.coming.lines.iter().any(|repo| self.late(*repo, 0) == Some(Late::Offline))
    }

    /// Its line at home says how the read went, so nothing else does.
    pub(super) fn coming_says(&mut self, repo: usize, text: &str, kind: ErrorKind) -> bool {
        if !self.home.coming.has(repo) || kind.is_credentials() {
            return false;
        }
        if kind == ErrorKind::Network {
            self.notices.latch_offline();
        }
        self.note(text.to_string());
        true
    }

    pub(super) fn late_row(
        &self,
        t: &Theme,
        ix: usize,
        repo: usize,
        says: &Late,
        look: LateLook<'_>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let again = matches!(says, Late::Failed(_)).then(|| {
            button(("read-again", ix), "Try again")
                .outlined()
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.read_repo_again(repo, cx)))
        });
        late(t, ix, says, look, again.map(IntoElement::into_any_element))
    }
}

/// Its host has answered. Until then what it lists are the branches git knows.
pub(super) fn heard_of(r: &Repo) -> bool {
    r.read.ready().is_some() && r.offline.as_ref().is_none_or(|down| down.read_at.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::list::tests::info;
    use proptest::prelude::*;

    fn row(repo: usize, n: usize) -> Row {
        Row::Branch { repo, info: Box::new(info(&format!("{repo}-{n}"), "main", Some(1), "2026-12-01")) }
    }

    fn says(row: &Row) -> String {
        match row {
            Row::Late { repo, .. } => format!("line {repo}"),
            row => row.branches()[0].branch.clone(),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]
        /// Whichever is read first, and however many each has: its first row takes the place of its line, everything
        /// else that stood in the group stays where it was, and nothing is left out.
        #[test]
        fn what_lands_moves_nothing(
            has in prop::collection::vec(0usize..5, 1..7),
            order in Just((0..7usize).collect::<Vec<_>>()).prop_shuffle(),
        ) {
            let mut coming = Coming::default();
            coming.begin(0..has.len());
            let mut read: Vec<usize> = Vec::new();
            let drawn = |coming: &Coming, read: &[usize]| -> Vec<String> {
                let mut rows: Vec<Row> = Vec::new();
                for (repo, many) in has.iter().enumerate() {
                    match read.contains(&repo) {
                        true if *many > 0 => rows.extend((0..*many).map(|n| row(repo, n))),
                        true => rows.push(Row::Late { repo, says: Late::Nothing }),
                        false => rows.push(Row::Late { repo, says: Late::Reading }),
                    }
                }
                coming.ordered(&rows.iter().collect::<Vec<_>>()).into_iter().map(says).collect()
            };
            let mut before = drawn(&coming, &read);
            for repo in order.into_iter().filter(|repo| *repo < has.len()) {
                read.push(repo);
                coming.land(repo);
                let now = drawn(&coming, &read);
                for (at, was) in before.iter().enumerate() {
                    let first = if has[repo] > 0 { format!("{repo}-0") } else { was.clone() };
                    let wanted = if *was == format!("line {repo}") { &first } else { was };
                    prop_assert_eq!(&now[at], wanted);
                }
                prop_assert_eq!(now.len(), before.len() + has[repo].saturating_sub(1));
                before = now;
            }
        }
    }
}
