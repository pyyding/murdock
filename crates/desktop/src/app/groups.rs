//! The groups of In flight, by whose move each row is (`stack::turn`), and where its rows stand.

use std::collections::HashMap;

use murdock_core::forge::filter::Filter;
use murdock_core::stack::{Turn, stands};

use super::coming::Coming;
use super::list::Row;
use crate::theme::BRANCH_ROW_H;

/// Over the rows of one group. With no `turn` it says that nothing waits for you.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Head {
    pub(super) turn: Option<Turn>,
    pub(super) count: usize,
    /// Nothing stands over it.
    pub(super) first: bool,
    /// Over the repositories that were just added (`coming`).
    pub(super) coming: bool,
}

impl Head {
    pub(super) fn says(&self) -> &'static str {
        if self.coming {
            return "Coming in";
        }
        self.turn.map_or("Nothing needs you right now", Turn::title)
    }

    pub(super) fn height(&self) -> f32 {
        // grid: a heading parts its rows from those over it.
        if self.first { BRANCH_ROW_H } else { BRANCH_ROW_H + 8. }
    }
}

/// A group shows this many rows, yours more: it is what the list is opened for.
const YOURS_SHOWN: usize = 12;
const SHOWN: usize = 5;

fn shown_of(turn: Turn, rows: usize) -> usize {
    let few = if turn == Turn::Yours { YOURS_SHOWN } else { SHOWN };
    rows - crate::change::left_out(few, rows)
}

/// Under the rows of a group that has more than are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ViewAll {
    pub(super) turn: Turn,
    pub(super) count: usize,
}

impl ViewAll {
    pub(super) fn says(&self) -> String {
        format!("View all {}", self.count)
    }
}

/// One group shown alone, in the place of the list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Alone {
    pub(super) turn: Turn,
    /// Its rows, whatever is searched for among them.
    pub(super) count: usize,
    /// How the list was scrolled when it was opened.
    pub(super) from: gpui::Point<gpui::Pixels>,
}

/// The group each branch stands in since the list was opened, by its repository.
pub(super) type Placed = HashMap<(usize, String), Turn>;

/// What is listed: which repositories, and what they are narrowed to.
pub(super) type Listed = (super::selector::Place, Option<super::selector::ConnectionScope>, Filter);

pub(super) fn turn_of(row: &Row, placed: &Placed) -> Option<Turn> {
    if let Row::Pending(turn) = row {
        return *turn;
    }
    let repo = row.repo()?;
    let held = row.branches().iter().find_map(|i| placed.get(&(repo, i.branch.clone())).copied());
    held.or_else(|| stands(row.branches()).map(|s| s.turn()))
}

/// The rows by their groups, in the order they have, and what is in none: before them and after.
struct Parted<'a> {
    groups: [Vec<&'a Row>; Turn::ALL.len()],
    /// Of a repository that was just added, whatever they wait for.
    coming: Vec<&'a Row>,
    lead: Vec<Row>,
    rest: Vec<Row>,
}

/// A row `placed` knows stays in its group, and one it does not is put in its own.
fn parted<'a>(rows: &'a [Row], placed: &mut Placed, coming: &Coming) -> Parted<'a> {
    let mut out =
        Parted { groups: Default::default(), coming: Vec::new(), lead: Vec::new(), rest: Vec::new() };
    let late = |row: &Row| {
        matches!(row, Row::Late { .. } | Row::Branch { .. } | Row::Stack { .. })
            && row.repo().is_some_and(|repo| coming.has(repo))
    };
    for row in rows {
        if late(row) {
            out.coming.push(row);
            continue;
        }
        match (row, turn_of(row, placed)) {
            (Row::Head(_) | Row::All(_), _) => {}
            (_, Some(turn)) => {
                for info in row.branches() {
                    placed.insert((row.repo().unwrap_or_default(), info.branch.clone()), turn);
                }
                out.groups[turn as usize].push(row);
            }
            (Row::Repo(_), _) => out.lead.push(row.clone()),
            _ => out.rest.push(row.clone()),
        }
    }
    out.coming = coming.ordered(&out.coming);
    out
}

/// The rows of one group, and how many they are. What is in no group stands after them, as in the whole list.
pub(super) fn alone(rows: &[Row], turn: Turn, placed: &mut Placed, coming: &Coming) -> (Vec<Row>, usize) {
    let mut parted = parted(rows, placed, coming);
    let group = std::mem::take(&mut parted.groups[turn as usize]);
    let count = group.len();
    (group.into_iter().cloned().chain(parted.rest).collect(), count)
}

/// The rows of every group in the order the list has them, with nothing left out and no headings.
pub(super) fn uncut(rows: &[Row], placed: &Placed, coming: &Coming) -> Vec<Row> {
    let Parted { groups, coming, .. } = parted(rows, &mut placed.clone(), coming);
    groups.into_iter().flatten().chain(coming).cloned().collect()
}

/// The rows under their headings, a long group cut to its first ones, and to the one of the branch `written` in.
/// `whole`: nothing is left out of `rows`, so nobody is told wrongly that nothing needs them.
pub(super) fn grouped(
    rows: &[Row],
    placed: &mut Placed,
    coming: &Coming,
    whole: bool,
    written: Option<(usize, &str)>,
) -> Vec<Row> {
    let whole = whole && coming.is_empty();
    let Parted { groups, coming, lead, rest } = parted(rows, placed, coming);
    let mut out = lead;
    let some = groups.iter().any(|g| !g.is_empty());
    // A row held in another group may need you by now.
    let needed = rows.iter().any(|r| stands(r.branches()).is_some_and(|s| s.turn() == Turn::Yours));
    for (of, group) in Turn::ALL.into_iter().zip(groups) {
        let clear = of == Turn::Yours && group.is_empty() && some && whole && !needed;
        if !group.is_empty() || clear {
            let (turn, first) = ((!clear).then_some(of), out.is_empty());
            out.push(Row::Head(Head { turn, count: group.len(), first, coming: false }));
        }
        let (count, shown) = (group.len(), shown_of(of, group.len()));
        let written = |row: &Row| {
            written.is_some_and(|(repo, branch)| {
                row.repo() == Some(repo) && row.branches().iter().any(|i| i.branch == branch)
            })
        };
        let stays = |(n, row): &(usize, &Row)| *n < shown || written(row);
        out.extend(group.into_iter().enumerate().filter(stays).map(|(_, row)| row.clone()));
        if shown < count {
            out.push(Row::All(ViewAll { turn: of, count }));
        }
    }
    if !coming.is_empty() {
        let (count, first) = (coming.len(), out.is_empty());
        out.push(Row::Head(Head { turn: None, count, first, coming: true }));
        out.extend(coming.into_iter().cloned());
    }
    out.extend(rest);
    out
}

/// The newest first, whichever repository it is in; what is no pull request or branch after them.
pub(super) fn newest_first(rows: Vec<Row>) -> Vec<Row> {
    let (lead, rows): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| matches!(r, Row::Repo(_)));
    let (mut dated, rest): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| !r.branches().is_empty());
    dated.sort_by_key(|r| std::cmp::Reverse(r.branches().iter().map(|i| i.updated.clone()).max()));
    lead.into_iter().chain(dated).chain(rest).collect()
}

/// Where the row of `rows[at]` stands in `now`: the row with a branch of it, its tag, or its group's end.
pub(super) fn same_row(rows: &[Row], at: usize, now: &[Row]) -> Option<usize> {
    if let Some(Row::Tag(was)) = rows.get(at) {
        return now.iter().position(|r| matches!(r, Row::Tag(r) if r.repo == was.repo && r.name == was.name));
    }
    if let Some(Row::All(was)) = rows.get(at) {
        return now.iter().position(|r| matches!(r, Row::All(r) if r.turn == was.turn));
    }
    let was = rows.get(at).filter(|r| !r.branches().is_empty())?;
    let has = |r: &Row| was.branches().iter().any(|i| r.branches().iter().any(|n| n.branch == i.branch));
    now.iter().position(|r| r.repo() == was.repo() && has(r))
}

/// Where each row of the list starts, its end after them.
pub(super) struct Tops(Vec<f32>);

/// Over the first row, where no heading leaves the room.
const LIST_TOP: f32 = 3.;

impl Tops {
    pub(super) fn of(rows: &[Row]) -> Tops {
        let start = if matches!(rows.first(), Some(Row::Head(_))) { 0. } else { LIST_TOP };
        let mut at = start;
        let heights = rows.iter().map(|r| match r {
            Row::Head(head) => head.height(),
            _ => BRANCH_ROW_H,
        });
        let ends = heights.map(|h| {
            at += h;
            at
        });
        Tops(std::iter::once(start).chain(ends).collect())
    }

    pub(super) fn end(&self) -> f32 {
        self.0.last().copied().unwrap_or_default()
    }

    pub(super) fn top(&self, ix: usize) -> f32 {
        self.0.get(ix).copied().unwrap_or_else(|| self.end())
    }

    /// The rows a window of this height shows any of, scrolled this far down.
    pub(super) fn seen(&self, down: f32, h: f32) -> std::ops::Range<usize> {
        let rows = self.0.len() - 1;
        let down = down.min(self.end() - h).max(0.);
        let from = self.0[1..].partition_point(|end| *end <= down);
        let to = self.0[..rows].partition_point(|top| *top < down + h);
        from..to.max(from)
    }

    /// How far down to scroll so the row is seen whole, and the heading over it.
    pub(super) fn bring(&self, rows: &[Row], ix: usize, down: f32, h: f32) -> f32 {
        let over = ix.checked_sub(1).filter(|&up| matches!(rows.get(up), Some(Row::Head(_))));
        let (top, end) = (self.top(over.unwrap_or(ix)), self.top(ix + 1));
        // The first row has nothing over it but the list's own edge.
        let top = if over.unwrap_or(ix) == 0 { 0. } else { top };
        murdock_kit::list::bring(top..end, down, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::list::tests::info;
    use murdock_core::forge::Reviewer;
    use murdock_core::stack::{BranchInfo, BranchState};
    use proptest::prelude::*;

    /// One row as it is made: the repository it is in, and what each branch of it waits for.
    #[derive(Debug, Clone)]
    struct Made {
        repo: usize,
        waits: Vec<Turn>,
    }

    fn branch(name: String, waits: Turn) -> BranchInfo {
        let pr = |mine: bool| {
            let mut i = info(&name, "main", Some(1), "2026-09-01");
            i.state = BranchState::Open { approved: false, draft: false };
            let pr = i.pr.as_mut().expect("built with a pr");
            pr.author_is_me = mine;
            pr.reviewers = vec![Reviewer {
                id: None,
                name: "Ann".into(),
                approved: false,
                changes_requested: false,
                asked_again: false,
                is_me: !mine,
                avatar: None,
            }];
            i
        };
        match waits {
            Turn::Yours => pr(false),
            Turn::Others => pr(true),
            Turn::NotReady => info(&name, "main", None, "2026-09-01"),
            Turn::NotKnown => {
                BranchInfo { state: BranchState::NotKnown, ..info(&name, "main", None, "2026-09-01") }
            }
            Turn::Done => BranchInfo { state: BranchState::Merged, ..pr(true) },
        }
    }

    fn rows(made: &[Made]) -> Vec<Row> {
        let row = |(n, m): (usize, &Made)| {
            let name = |k: usize| format!("b{n}-{k}");
            let members: Vec<BranchInfo> =
                m.waits.iter().enumerate().map(|(k, w)| branch(name(k), *w)).collect();
            match members.len() {
                1 => Row::Branch { repo: m.repo, info: Box::new(members[0].clone()) },
                _ => Row::Stack { repo: m.repo, members },
            }
        };
        let notes = [Row::Note("could not read".into()), Row::MoreInFlight { repo: 0 }];
        made.iter().enumerate().map(row).chain(notes).collect()
    }

    fn turns() -> impl Strategy<Value = Turn> {
        prop::sample::select(Turn::ALL.to_vec())
    }

    fn made() -> impl Strategy<Value = Vec<Made>> {
        let one = (0..3usize, prop::collection::vec(turns(), 1..4));
        let one = one.prop_map(|(repo, waits)| Made { repo, waits }).boxed();
        // Short lists, and ones whose groups are around the length that is cut.
        prop_oneof![prop::collection::vec(one.clone(), 0..12), prop::collection::vec(one, 20..60)]
    }

    fn names(row: &Row) -> Vec<String> {
        row.branches().iter().map(|i| i.branch.clone()).collect()
    }

    /// A heading's group and count, the branches of each row under it, and what the row that opens the rest says.
    type Under = (Option<Turn>, usize, Vec<Vec<String>>, Option<String>);

    /// The branches under each heading, in the order drawn. Reads the headings alone, as a person does.
    fn under(out: &[Row]) -> Vec<Under> {
        let mut groups: Vec<Under> = Vec::new();
        for row in out {
            match row {
                Row::Head(h) => groups.push((h.turn, h.count, Vec::new(), None)),
                Row::All(all) => groups.last_mut().expect("a heading first").3 = Some(all.says()),
                r if !r.branches().is_empty() => groups.last_mut().expect("a heading first").2.push(names(r)),
                _ => {}
            }
        }
        groups
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]
        /// Each row belongs once, under the heading of whose move it is, in the order it had, and a heading
        /// counts what belongs under it. The first of them are shown, 12 of yours and 5 of another group, or all where
        /// that leaves out no more than three. "View all N" stands under those that are cut and nowhere else, and N is
        /// all of them. Asked again after everything in it moved, every row stands where it stood, and
        /// nothing is said to need nobody while the word of any row says otherwise.
        #[test]
        fn every_row_is_under_the_one_heading_it_belongs_to(was in made(), moved in prop::collection::vec(turns(), 36)) {
            let given = rows(&was);
            let mut placed = Placed::new();
            let out = grouped(&given, &mut placed, &Coming::default(), true, None);
            let shown = under(&out);
            for turn in Turn::ALL {
                let whose = |m: &Made| m.waits.iter().min() == Some(&turn);
                let wanted: Vec<_> = was.iter().zip(&given).filter(|(m, _)| whose(m)).map(|(_, r)| names(r)).collect();
                let heads: Vec<_> = shown.iter().filter(|(t, ..)| *t == Some(turn)).collect();
                prop_assert_eq!(heads.len(), usize::from(!wanted.is_empty()));
                for (_, count, rows, all) in heads {
                    let few = if turn == Turn::Yours { 12 } else { 5 };
                    let shown = if wanted.len() > few + 3 { few } else { wanted.len() };
                    prop_assert_eq!((*count, &rows[..]), (wanted.len(), &wanted[..shown]));
                    let says = (shown < wanted.len()).then(|| format!("View all {}", wanted.len()));
                    prop_assert_eq!(all, &says);
                }
            }
            let order: Vec<Turn> = shown.iter().map(|(t, ..)| t.unwrap_or(Turn::Yours)).collect();
            prop_assert!(order.is_sorted(), "{:?}", order);
            let yours = was.iter().any(|m| m.waits.contains(&Turn::Yours));
            prop_assert_eq!(shown.iter().any(|(t, ..)| t.is_none()), !yours && !was.is_empty());
            let notes_last = matches!(out[out.len() - 2..], [Row::Note(_), Row::MoreInFlight { .. }]);
            prop_assert!(notes_last);

            let mut next = moved.into_iter().cycle();
            let later: Vec<Made> = was
                .iter()
                .map(|m| Made { repo: m.repo, waits: m.waits.iter().map(|_| next.next().unwrap()).collect() })
                .collect();
            let then = under(&grouped(&rows(&later), &mut placed, &Coming::default(), true, None));
            let rows_of = |of: &[Under]| -> Vec<_> {
                of.iter().filter(|(t, ..)| t.is_some()).cloned().collect()
            };
            prop_assert_eq!(rows_of(&then), rows_of(&shown));
            let needed = later.iter().any(|m| m.waits.contains(&Turn::Yours));
            prop_assert!(!(needed && then.iter().any(|(t, ..)| t.is_none())), "{:?}", then);
        }

        /// No row is lost: it is seen, or counted in "View all N", which then shows exactly the N rows of its group,
        /// in their order. A search finds it either way, of the whole list and of its group alone, by its author too, and
        /// one of a group alone finds nothing of another.
        #[test]
        fn every_row_is_seen_or_counted_and_a_search_finds_it(was in made(), at in any::<prop::sample::Index>()) {
            use crate::app::filter::in_flight;
            let given = rows(&was);
            let list = |f: &Filter, only, placed: &mut Placed| in_flight(&given, f, only, placed, &Coming::default(), (true, None));
            let found = |out: &[Row], name: &String| out.iter().any(|r| names(r).contains(name));
            let mut placed = Placed::new();
            let (home, _) = list(&Filter::default(), None, &mut placed);
            let uncut: Vec<_> = uncut(&given, &placed, &Coming::default()).iter().map(names).collect();
            let mut counted = 0;
            for (turn, count, seen, all) in under(&home) {
                let Some(turn) = turn else { continue };
                let (alone, n) = list(&Filter::default(), Some(turn), &mut placed);
                let whole: Vec<_> = alone.iter().map(names).filter(|n| !n.is_empty()).collect();
                prop_assert_eq!((n, whole.len()), (count, count));
                prop_assert_eq!(&whole[..seen.len()], &seen[..]);
                prop_assert_eq!(all.is_some(), seen.len() < count);
                prop_assert_eq!(&uncut[counted..counted + count], &whole[..]);
                counted += count;
            }
            prop_assert_eq!((counted, uncut.len()), (was.len(), was.len()));
            if was.is_empty() {
                return Ok(());
            }
            let row = &given[at.index(was.len())];
            let turn = turn_of(row, &placed).unwrap();
            for info in row.branches() {
                let written = Some((row.repo().unwrap(), &*info.branch));
                let (home, _) = in_flight(&given, &Filter::default(), None, &mut placed, &Coming::default(), (true, written));
                prop_assert!(found(&home, &info.branch), "what is written in is never hidden");
                let by = info.pr.as_ref().map(|pr| pr.author.clone());
                for typed in std::iter::once(info.branch.clone()).chain(by) {
                    let f = Filter { words: vec![typed.clone()], ..Filter::default() };
                    prop_assert!(found(&list(&f, None, &mut placed.clone()).0, &info.branch), "{} at home", typed);
                    for only in Turn::ALL {
                        let (alone, _) = list(&f, Some(only), &mut placed.clone());
                        prop_assert_eq!(found(&alone, &info.branch), only == turn, "{} in {:?}", typed, only);
                    }
                }
            }
        }

        /// Whatever is drawn covers the window, with no row left out of it.
        #[test]
        fn the_rows_seen_fill_the_window(made in made(), down in 0f32..900., h in 1f32..700.) {
            let out = grouped(&rows(&made), &mut Placed::new(), &Coming::default(), true, None);
            let tops = Tops::of(&out);
            let seen = tops.seen(down, h);
            let down = down.min((tops.end() - h).max(0.));
            for ix in 0..out.len() {
                let shows = tops.top(ix) < down + h && tops.top(ix + 1) > down;
                prop_assert_eq!(seen.contains(&ix), shows, "{} of {:?}", ix, seen.clone());
            }
            for ix in 0..out.len() {
                let to = tops.bring(&out, ix, down, h);
                prop_assert!(tops.top(ix) >= to || h < 90.);
                prop_assert!(tops.top(ix + 1) <= to + h + 0.01 || h < 90.);
            }
        }
    }

    /// A group alone that has nothing says what is missing: a repository that failed, or one not read yet.
    #[test]
    fn a_group_alone_says_what_could_not_be_read() {
        let alone = |rows: &[Row]| {
            let (of, all) = (Some(Turn::Yours), &Filter::default());
            crate::app::filter::in_flight(rows, all, of, &mut Placed::new(), &Coming::default(), (true, None))
                .0
        };
        assert!(alone(&[]).is_empty());
        let failed = [Row::Note("It could not be read".into())];
        assert!(matches!(&alone(&failed)[..], [Row::Note(says)] if says == "It could not be read"));
        let other = rows(&[Made { repo: 0, waits: vec![Turn::Others] }]);
        assert!(matches!(&alone(&other[..1])[..], [Row::Note(_)]), "none of it");
    }

    #[test]
    fn a_narrowed_list_never_says_that_nothing_needs_you() {
        let given = rows(&[Made { repo: 0, waits: vec![Turn::Others] }]);
        assert!(
            under(&grouped(&given, &mut Placed::new(), &Coming::default(), false, None))
                .iter()
                .all(|(t, ..)| t.is_some())
        );
        assert_eq!(
            grouped(&[], &mut Placed::new(), &Coming::default(), true, None).len(),
            0,
            "and an empty one says it is empty"
        );
    }

    #[test]
    fn a_row_is_found_again_by_any_branch_of_it() {
        let now = rows(&[
            Made { repo: 1, waits: vec![Turn::Others; 3] },
            Made { repo: 0, waits: vec![Turn::Yours] },
        ]);
        let Row::Stack { repo, members } = &now[0] else { panic!("a stack") };
        let was = [Row::Branch { repo: *repo, info: Box::new(members[2].clone()) }];
        assert_eq!(same_row(&was, 0, &now), Some(0));
        assert_eq!(same_row(&[Row::Branch { repo: 2, info: Box::new(members[2].clone()) }], 0, &now), None);
    }
}
