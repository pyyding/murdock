//! Tags in the list: of the chosen repositories or of all, the newest first, each with the pull request its commit came
//! in with. They are read when the view is opened, and never for anything else in the list.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, Div, Stateful, div, prelude::*, px};
use murdock_core::forge::filter::Filter;
use murdock_core::session::tags::Tags;

use super::list::{Fill, Row};
use super::row::{Place, ground, place_in, slot};
use super::{Load, Main};
use crate::off::Off;
use crate::theme::{Theme, list_pane::ListPane, mono};
use crate::typo::{Role, Size, Typeset};
use crate::when;

/// The host and origin are asked again when the view is, unless they were this lately.
const ASKED_WITHIN: Duration = Duration::from_secs(5);
/// More rows than this are not drawn: the list says so, and the search looks through all.
const SHOWN: usize = 1000;
/// How many letters of a tag's name have room, at the least and the most, and in a narrow window.
const NAME_LETTERS: std::ops::RangeInclusive<usize> = 8..=24;
const NARROW_LETTERS: usize = 14;
/// A letter of a name, and what parts it from the number.
const LETTER_W: f32 = 7.3;
const NAME_GAP: f32 = 20.;
/// A digit of a number, and what parts it from the title.
const DIGIT_W: f32 = 8.;
const NUMBER_GAP: f32 = 10.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TagRow {
    pub(super) repo: usize,
    pub(super) name: String,
    /// The one its commit came in with: number and title.
    pr: Option<(u64, String)>,
    /// Its commit's own title.
    subject: String,
    at: i64,
    date: String,
}

impl TagRow {
    /// Its pull request is looked for by its number.
    pub(super) fn is_named(&self, f: &Filter) -> bool {
        self.pr.as_ref().is_some_and(|(id, _)| f.names(*id))
    }
}

/// The tags of one repository, or why there are none to show.
#[derive(Clone)]
pub(super) struct TagsRead {
    repo: usize,
    label: String,
    read: Result<Arc<Tags>, String>,
    /// Who did not answer, so that these are the ones known before.
    unanswered: Option<String>,
}

/// How wide the columns are, by all the tags there are and not by those found: typing moves none.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Columns {
    letters: usize,
    digits: usize,
}

impl Columns {
    fn of(read: &[TagsRead]) -> Self {
        let mut all = Self::default();
        for tags in read.iter().filter_map(|r| r.read.as_ref().ok()) {
            for tag in &tags.tags {
                all.letters = all.letters.max(tag.name.chars().count());
                let number = tags.came_with(tag).map_or(0, |pr| pr.id.to_string().len());
                all.digits = all.digits.max(number);
            }
        }
        all
    }

    fn name_w(self, narrow: bool) -> f32 {
        let letters = self.letters.clamp(*NAME_LETTERS.start(), *NAME_LETTERS.end());
        (if narrow { letters.min(NARROW_LETTERS) } else { letters }) as f32 * LETTER_W
    }

    fn number_w(self) -> f32 {
        if self.digits == 0 { 0. } else { (self.digits + 1) as f32 * DIGIT_W + NUMBER_GAP }
    }
}

pub(super) const NOTHING: &str = "No tags match";

/// The newest first, whichever repository each is in.
fn tag_rows(read: &[TagsRead], f: &Filter) -> Vec<Row> {
    let mut found = Vec::new();
    for (repo, tags) in read.iter().filter_map(|r| Some((r.repo, r.read.as_ref().ok()?))) {
        found.extend(tags.found(f).map(|(tag, pr)| (repo, tag, pr)));
    }
    found.sort_by(|(_, a, _), (_, b, _)| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
    let all = found.len();
    let row = |(repo, tag, pr): (usize, &murdock_core::git::tags::Tag, Option<&_>)| {
        let pr: Option<&murdock_core::forge::PullRequest> = pr;
        Row::Tag(Box::new(TagRow {
            repo,
            name: tag.name.clone(),
            pr: pr.map(|pr| (pr.id, pr.title.clone())),
            subject: tag.subject.clone(),
            at: tag.at,
            date: when::short(&when::stamp(tag.at)),
        }))
    };
    let mut rows: Vec<Row> = found.into_iter().take(SHOWN).map(row).collect();
    if all > SHOWN {
        rows.push(Row::Note(format!("The {SHOWN} newest of {all} tags. Search for the others.")));
    }
    if all == 0 {
        rows.push(Row::Note(NOTHING.into()));
    }
    for r in read {
        if let Some(why) = r.read.as_ref().err().or(r.unanswered.as_ref()) {
            rows.push(Row::Note(format!("{}: {why}", r.label)));
        }
    }
    rows
}

/// Shows the tags of each as they are here, and again as each host says. Whether every one did.
async fn read_tags(
    this: &gpui::WeakEntity<Main>,
    asked: Vec<(usize, Arc<crate::session::Session>)>,
    far: bool,
    cx: &mut gpui::AsyncApp,
) -> bool {
    let started = Instant::now();
    let off = cx.background_executor().clone();
    let read_each = |ask: bool| {
        let (sent, arrived) = async_channel::unbounded();
        let read = |(ix, session): &(usize, Arc<crate::session::Session>)| {
            let (ix, session, sent) = (*ix, session.clone(), sent.clone());
            off.off(move || sent.send_blocking(read_one(ix, &session, ask, far)).ok())
        };
        (asked.iter().map(read).collect::<Vec<_>>(), arrived)
    };
    let show = |read: &[TagsRead], what: &str, cx: &mut gpui::AsyncApp| {
        tracing::info!(
            target: "murdock::timing",
            "tags {what} in {} repositories ms={}",
            read.len(),
            started.elapsed().as_millis()
        );
        let shown = this.update(cx, |this, cx| {
            let on = this.home.list_filter.tags_view();
            if on && this.put_tags(read) {
                this.narrow_tags(cx);
            }
            on
        });
        shown.unwrap_or(false)
    };
    let (_reading, arrived) = read_each(false);
    let mut here = Vec::with_capacity(asked.len());
    while here.len() < asked.len()
        && let Ok(read) = arrived.recv().await
    {
        here.push(read);
    }
    if !show(&here, "here", cx) {
        return true;
    }
    // One that does not answer keeps none of the others waiting.
    let (_reading, arrived) = read_each(true);
    let mut whole = true;
    for _ in 0..asked.len() {
        let Ok(read) = arrived.recv().await else { return false };
        whole &= read.read.is_ok() && read.unanswered.is_none();
        if !show(&[read], "asked", cx) {
            break;
        }
    }
    whole
}

impl Main {
    /// Shows what is here, asks origin and the host, and shows what that changed.
    pub(super) fn query_tags(&mut self, cx: &mut Context<Self>) {
        let asked: Vec<_> =
            self.queried_repos().into_iter().filter_map(|ix| Some((ix, self.repos.session(ix)?))).collect();
        if self.tags_of(&self.queried_repos()).is_none() {
            self.home.list_filter.set_rows(Some(Load::Loading));
        }
        // What one repository has is looked for as far back as its tags go. Of many that is too much to ask.
        let far = asked.len() == 1;
        self.home.list_filter.reading = true;
        self.home.list_filter.task = Some(cx.spawn(async move |this, cx| {
            let whole = read_tags(&this, asked, far, cx).await;
            this.update(cx, |this, cx| {
                this.home.list_filter.came(whole);
                crate::frames::notify(cx);
            })
            .ok();
        }));
    }

    /// What was read of `repos`, or nothing where one was not read yet.
    fn tags_of(&self, repos: &[usize]) -> Option<Vec<TagsRead>> {
        let read = self.home.list_filter.tags.as_ref()?;
        repos.iter().map(|ix| read.iter().find(|r| r.repo == *ix).cloned()).collect()
    }

    /// Keeps `read` beside what was read of the others, and says whether anything is new.
    fn put_tags(&mut self, read: &[TagsRead]) -> bool {
        let first = self.home.list_filter.tags.is_none();
        let kept = self.home.list_filter.tags.get_or_insert_default();
        let mut new = first;
        for read in read {
            match kept.iter_mut().find(|had| had.repo == read.repo) {
                Some(had) if had.same(read) => {}
                Some(had) => (*had, new) = (read.clone(), true),
                None => {
                    kept.push(read.clone());
                    new = true;
                }
            }
        }
        new
    }

    /// The rows of the chosen repositories for the words typed, worked out away from the window's thread. Where one of
    /// them was not read yet, its read brings them.
    pub(super) fn narrow_tags(&mut self, cx: &mut Context<Self>) {
        let Some(read) = self.tags_of(&self.queried_repos()) else {
            self.home.list_filter.typing = None;
            self.home.list_filter.set_rows(Some(Load::Loading));
            return;
        };
        let f = self.home.list_filter.refine.clone();
        self.home.list_filter.typing = Some(cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let work = move || (Columns::of(&read), tag_rows(&read, &f));
            let (columns, rows) = cx.background_executor().off(work).await;
            this.update(cx, |this, cx| {
                if !this.home.list_filter.tags_view() {
                    return;
                }
                tracing::info!(
                    target: "murdock::timing",
                    "tags → {} rows ms={}",
                    rows.len(),
                    started.elapsed().as_millis()
                );
                this.home.list_filter.tag_columns = columns;
                this.show_rows(Some(Load::Ready(Arc::new(rows))));
                crate::frames::notify(cx);
            })
            .ok();
        }));
    }
}

fn read_one(repo: usize, session: &crate::session::Session, ask: bool, far: bool) -> TagsRead {
    let label = session.repo.repo.clone();
    if session.git().is_err() {
        let read = Err("not cloned here, and tags are read from a clone".into());
        return TagsRead { repo, label, read, unanswered: None };
    }
    let oldest = || session.tags().ok()?.tags.last().map(|tag| tag.at);
    let answered = match ask {
        true => session.ask_tags(ASKED_WITHIN, far.then(oldest).flatten()),
        false => Ok(()),
    };
    let one_line = |e: anyhow::Error| super::list::first_line(&format!("{e:#}"));
    TagsRead { repo, label, read: session.tags().map_err(one_line), unanswered: answered.err().map(one_line) }
}

impl TagsRead {
    /// Nothing to draw again. A session answers with the same tags until something of them moved.
    fn same(&self, now: &Self) -> bool {
        self.unanswered == now.unanswered
            && match (&self.read, &now.read) {
                (Ok(a), Ok(b)) => Arc::ptr_eq(a, b),
                (Err(a), Err(b)) => a == b,
                _ => false,
            }
    }
}

/// What a row of a tag is drawn in.
pub(super) struct Look<'a> {
    pub(super) place: Place<'a>,
    pub(super) w: f32,
    pub(super) fill: Fill,
    pub(super) columns: Columns,
    /// Its pull request was looked for by its number.
    pub(super) numbered: bool,
}

pub(super) fn tag_row(t: &Theme, ix: usize, tag: &TagRow, look: Look<'_>) -> Stateful<Div> {
    let pane = ListPane::of(t);
    let on = look.fill.lying(&pane);
    let t = &on.inks;
    let cut = |el: Div| el.min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();
    let narrow = look.w < super::row::NAMED_FROM;
    let name = cut(div().flex_none().w(px(look.columns.name_w(narrow))).mr(px(NAME_GAP)))
        .font_family(mono())
        .type_size(Size::Code)
        .text_color(t.text)
        .child(tag.name.clone());
    let number = div()
        .flex_none()
        .w(px(look.columns.number_w()))
        .type_size(Size::Body)
        .text_color(if look.numbered { t.text_accent } else { t.text_muted })
        .children(tag.pr.as_ref().map(|(id, _)| format!("#{id}")));
    let (says, ink) = match &tag.pr {
        Some((_, title)) => (title.clone(), t.text),
        None => (tag.subject.clone(), t.text_muted),
    };
    let title = cut(div().flex_1()).type_size(Size::Body).text_color(ink).child(says.clone());
    let spoken = match &tag.pr {
        Some((id, title)) => format!("{}, #{id} {title}", tag.name),
        None => format!("{}, {}", tag.name, tag.subject),
    };
    let line = ground(on, look.fill)
        // The one repository chosen is said over the list.
        .children((!look.place.alone).then(|| place_in(t, &look.place, look.w)))
        .child(name)
        .child(number)
        .child(title)
        .child(div().flex_none().ml_4().typeset(t, Role::SmallMuted).child(tag.date.clone()));
    slot(("row", ix)).role(gpui::Role::Button).aria_label(spoken).cursor_pointer().child(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use murdock_core::forge::kept::Merged;
    use murdock_core::forge::{Forge as _, PrState, ProviderKind, PullRequest, fake::FakeForge};
    use murdock_core::git::Git;
    use std::io::Write as _;
    use std::path::Path;

    fn git(at: &Path, day: u32, args: &[&str], fed: &str) -> String {
        let date = format!("2026-12-{day:02}T12:00:00Z");
        let mut run = std::process::Command::new("git")
            .args(["-c", "user.name=Astrid", "-c", "user.email=astrid@example.invalid"])
            .args(args)
            .envs([("GIT_AUTHOR_DATE", &date), ("GIT_COMMITTER_DATE", &date)])
            .current_dir(at)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        run.stdin.take().unwrap().write_all(fed.as_bytes()).unwrap();
        let done = run.wait_with_output().unwrap();
        assert!(done.status.success(), "git {args:?}");
        String::from_utf8(done.stdout).unwrap().trim().into()
    }

    /// A commit a day, named, each with a tag; `landed` came in with pull request 7.
    fn read(repo: usize, tagged: &[(u32, &str, &str)], landed: &str) -> TagsRead {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), 1, &["init", "-q", "-b", "main"], "");
        let mut merge_commit = None;
        for (day, name, subject) in tagged {
            git(dir.path(), *day, &["commit", "-q", "--allow-empty", "-m", subject], "");
            git(dir.path(), *day, &["tag", name], "");
            if *name == landed {
                merge_commit = Some(git(dir.path(), *day, &["rev-parse", "HEAD"], ""));
            }
        }
        let forge = FakeForge::seeded(ProviderKind::GitHub);
        let any = forge.list_open_prs().unwrap().remove(0);
        let title = "Rate limits per workspace".into();
        let pr =
            PullRequest { id: 7, title, state: PrState::Merged, merge_commit, source_commit: None, ..any };
        let merged = Merged { prs: vec![pr], since: String::new() };
        let tags = Tags::read(&Git::open(dir.path()).unwrap(), &[], Some(merged)).unwrap();
        TagsRead { repo, label: format!("repo-{repo}"), read: Ok(Arc::new(tags)), unanswered: None }
    }

    fn found(read: &[TagsRead], words: &str) -> Vec<String> {
        let says = |row: Row| match row {
            Row::Tag(tag) => match tag.pr {
                Some((id, title)) => format!("{} {} #{id} {title}", tag.repo, tag.name),
                None => format!("{} {} {}", tag.repo, tag.name, tag.subject),
            },
            Row::Note(note) => note,
            _ => unreachable!("only tags and notes"),
        };
        tag_rows(read, &Filter::parse(words)).into_iter().map(says).collect()
    }

    #[test]
    fn tags_of_all_repositories_are_one_list_searched_by_name_number_and_title() {
        let api = [(2, "before-redis", "Move counters"), (9, "api-v1.4.0", "A squash"), (12, "prod", "Bump")];
        let mut quiet = read(2, &[], "");
        quiet.unanswered = Some("no answer".into());
        let all = [read(0, &api, "api-v1.4.0"), read(1, &[(10, "v2.1.4", "Filter 7 things")], ""), quiet];
        let (prod, v2) = ("0 prod Bump", "1 v2.1.4 Filter 7 things");
        let (landed, redis) = ("0 api-v1.4.0 #7 Rate limits per workspace", "0 before-redis Move counters");
        let away = "repo-2: no answer";
        assert_eq!(found(&all, ""), [prod, v2, landed, redis, away]);
        assert_eq!(found(&all, "1.4"), [v2, landed, away]);
        assert_eq!(found(&all, "#7"), [landed, away]);
        assert_eq!(found(&all, "limits"), [landed, away]);
        assert_eq!(found(&all, "counters"), [redis, away]);
        assert_eq!(found(&all, "squash"), [NOTHING, away]);
        assert_eq!(Columns::of(&all), Columns { letters: "before-redis".len(), digits: 1 });
    }

    #[test]
    fn a_list_cut_short_says_so_and_the_search_finds_what_it_left_out() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), 1, &["init", "-q", "-b", "main"], "");
        git(dir.path(), 1, &["commit", "-q", "--allow-empty", "-m", "One"], "");
        let at = git(dir.path(), 1, &["rev-parse", "HEAD"], "");
        let made: String = (0..SHOWN + 5).map(|n| format!("create refs/tags/v{n:04} {at}\n")).collect();
        git(dir.path(), 1, &["update-ref", "--stdin"], &made);
        let tags = Tags::read(&Git::open(dir.path()).unwrap(), &[], None).unwrap();
        let read = [TagsRead { repo: 0, label: "api".into(), read: Ok(Arc::new(tags)), unanswered: None }];
        let all = found(&read, "");
        assert_eq!(all.len(), SHOWN + 1);
        assert_eq!(all[SHOWN], "The 1000 newest of 1005 tags. Search for the others.");
        assert_eq!(found(&read, "v0003"), ["0 v0003 One"]);
    }
}
