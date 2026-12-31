use super::{
    Load, Main, Pane,
    composer::{Composer, ComposerKind, STAYED},
    review::{Choosing, SETTLED, Told},
    runner::OpKind,
    saving::InOrder,
    tabs::DetailKey,
    toasts::ToastAct,
};
use crate::off::Off;
use crate::rule::{Parts, Ruled as _, Side};
use crate::session::Session;
use crate::{
    change::{self, Change, DiffRow, Writing, anchor_at},
    field::TextField,
    icon::Icon,
    inline::Prose,
    markdown::{self, Block},
    moved::Moved,
    page,
    select::{Said, Tie},
    theme::{DIFF_ROW_H, SANS, Theme, mono},
    typo::{Role, Size, Typeset},
    ui::{button, meta},
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, FontWeight, Pixels, ScrollHandle, SharedString,
    Window, canvas, div, point, px,
};
use murdock_core::{
    forge::InlineAnchor,
    notice::Tone as Say,
    review::{
        Scope,
        drafts::{self, Draft, Drafts, Place},
    },
};
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

// grid: a comment's measure, and room for its buttons.
const CARD_W: f32 = 720.;
const CARD_AIR: f32 = change::BOX_GAP;
pub(super) const FIRST_ROWS: usize = 8;
const MOST_LINES: usize = 12;
// glyph: Body's 13 px on its 20 px line.
const LINE_H: f32 = 20.;
const NARROW: f32 = 480.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    Discussion,
    Thread(usize),
    Room { row: usize, step: usize },
}

#[derive(Default)]
pub(super) struct DraftFiles {
    jobs: Arc<InOrder>,
    asked: HashMap<DetailKey, u64>,
    out: Vec<Out>,
}

struct Out {
    from: Arc<Session>,
    key: DetailKey,
    draft: u64,
    shown: Option<u64>,
    waits: std::rc::Weak<()>,
}

impl Drop for DraftFiles {
    fn drop(&mut self) {
        self.jobs.run();
    }
}

#[derive(Default)]
pub(super) struct Stood {
    rows: Option<Arc<Vec<DiffRow>>>,
    said: Vec<u64>,
    pane: Option<Pane>,
    /// How far down the code its room is, and how far down that was scrolled.
    depth: Option<f32>,
    scrolled: f32,
    at: Rc<Cell<(Option<Bounds<Pixels>>, bool)>>,
}

impl Main {
    pub(super) fn keep_for_good(&mut self, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        self.drafts.jobs.run();
    }
}

impl ComposerKind {
    pub(super) fn on(&self) -> Option<Place> {
        Some(match self {
            ComposerKind::Comment { parent: Some(parent), anchor, .. } => {
                Place::Reply { parent: *parent, anchor: anchor.clone() }
            }
            ComposerKind::Comment { anchor: Some(anchor), head, .. }
            | ComposerKind::Rehang { anchor, head, .. } => {
                Place::Lines { anchor: anchor.clone(), head: head.clone() }
            }
            ComposerKind::Comment { .. } => Place::Change,
            ComposerKind::PendingEdit { id, body } => Place::Held { id: *id, body: body.clone() },
            ComposerKind::Edit { comment } => Place::Edit { comment: *comment },
            ComposerKind::Summary => return None,
        })
    }

    fn kept_on(&self) -> Option<Place> {
        match self {
            ComposerKind::Rehang { id, body, .. } => Some(Place::Held { id: *id, body: body.clone() }),
            _ => self.on(),
        }
    }

    pub(super) fn stand_on(&mut self, place: &Place) {
        let Place::Lines { anchor: now, head: read } = place else { return };
        match self {
            ComposerKind::Comment { anchor: Some(anchor), head, parent: None } => {
                (*anchor, *head) = (now.clone(), read.clone());
            }
            ComposerKind::Rehang { anchor, head, .. } => (*anchor, *head) = (now.clone(), read.clone()),
            _ => {}
        }
    }

    pub(super) fn is_edit(&self) -> bool {
        !matches!(self, ComposerKind::Comment { .. } | ComposerKind::Summary)
    }
}

pub(super) fn most_lines(window: &Window) -> usize {
    let half = f32::from(window.viewport_size().height) / 2. / LINE_H;
    (half as usize).clamp(2, MOST_LINES)
}

impl Main {
    pub(super) fn session_of(&self, key: &DetailKey) -> Option<Arc<Session>> {
        let &DetailKey::Pr { repo, .. } = key else { return None };
        self.repos.session(repo)
    }

    pub(super) fn still(&self, key: &DetailKey, from: &Arc<Session>) -> bool {
        self.session_of(key).is_some_and(|now| Arc::ptr_eq(&now, from))
    }

    pub(super) fn edit_drafts(
        &mut self,
        from: &Arc<Session>,
        key: &DetailKey,
        cx: &mut Context<Self>,
        edit: impl Fn(&mut Drafts) + Send + 'static,
    ) {
        if self.still(key, from) {
            let mut now = Drafts { drafts: self.drafts_of(key).to_vec() };
            edit(&mut now);
            self.lay_on(key, cx, |c| c.set_drafts(now.drafts));
        }
        self.file_drafts(from, key, cx, move |lib, scope| lib.edit(scope, edit));
    }

    pub(super) fn read_drafts(&mut self, key: &DetailKey, cx: &mut Context<Self>) {
        let Some(from) = self.session_of(key) else { return };
        self.file_drafts(&from, key, cx, |lib, scope| Ok(lib.load(scope)?.unwrap_or_default()));
    }

    fn file_drafts(
        &mut self,
        from: &Arc<Session>,
        key: &DetailKey,
        cx: &mut Context<Self>,
        job: impl FnOnce(&drafts::Library, &Scope) -> anyhow::Result<Drafts> + Send + 'static,
    ) {
        let &DetailKey::Pr { id, .. } = key else { return };
        let (session, from) = (from.clone(), from.clone());
        let kept = Arc::new(Mutex::new(None));
        let (said, jobs, key) = (kept.clone(), self.drafts.jobs.clone(), key.clone());
        let asked = self.drafts.asked.entry(key.clone()).or_default();
        *asked += 1;
        let mine = *asked;
        jobs.push(None, move || {
            let now = session.drafts().and_then(|lib| job(&lib, &Scope::PullRequest(id)));
            *said.lock().unwrap() = Some(now);
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().off(move || jobs.run()).await;
            let Some(now) = kept.lock().unwrap().take() else { return };
            this.update(cx, |this, cx| match now {
                Ok(_) if !this.still(&key, &from) => {}
                Ok(_) if this.drafts.asked.get(&key) != Some(&mine) => {}
                Ok(now) => {
                    this.lay_on(&key, cx, |c| c.drafts_read(now.drafts));
                }
                Err(e) => this.fail_with("keeping the draft", &e),
            })
            .ok();
        })
        .detach();
    }

    /// The lines somebody writes on, on the page of `key`, in a box, in a comment that waits to be sent, or in words
    /// that were kept, maybe since the page was read.
    pub(super) fn written_on(&self, key: &DetailKey) -> impl Iterator<Item = Place> {
        let box_open = self.box_on(key).and_then(|open| open.kind.on());
        let held = self.running.held_posts.iter().filter(|h| h.key == *key).filter_map(|h| h.on());
        let kept = self.drafts_of(key).iter().map(|d| d.on.clone());
        let all = box_open.into_iter().chain(held).chain(kept);
        all.filter(|on| matches!(on, Place::Lines { .. })).collect::<Vec<_>>().into_iter()
    }

    fn box_on(&self, key: &DetailKey) -> Option<&Composer> {
        match self.reading.detail_key.as_ref() == Some(key) {
            true => self.composer.as_ref(),
            false => self.tabs.iter().find(|t| &t.key == key)?.composer.as_ref(),
        }
    }

    /// The page of `key` was read again, and the lines written on stand elsewhere: `places`, what was and what is.
    pub(super) fn written_moved(&mut self, key: &DetailKey, places: &[(Place, Place)]) {
        let now = |on: Option<Place>| Some(&places.iter().find(|(was, _)| Some(was) == on.as_ref())?.1);
        let open = match self.reading.detail_key.as_ref() == Some(key) {
            true => self.composer.as_mut(),
            false => self.tabs.iter_mut().find(|t| &t.key == key).and_then(|t| t.composer.as_mut()),
        };
        if let Some(open) = open
            && let Some(now) = now(open.kind.on())
        {
            open.kind.stand_on(now);
        }
        for held in self.running.held_posts.iter_mut().filter(|h| h.key == *key) {
            if let Some(now) = now(held.on()) {
                held.stand_on(now, &mut self.running.sending);
            }
        }
    }

    /// Words kept while the page was read may lie where the lines were.
    pub(super) fn drafts_moved(
        &mut self,
        key: &DetailKey,
        places: Vec<(Place, Place)>,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self.session_of(key).filter(|_| !places.is_empty()) else { return };
        self.edit_drafts(&from, key, cx, move |all| {
            for d in &mut all.drafts {
                if let Some((_, now)) = places.iter().find(|(was, _)| *was == d.on) {
                    d.on = now.clone();
                }
            }
        });
    }

    fn draft_of(&self, c: &Composer, cx: &App) -> Option<Draft> {
        if !c.written(cx) {
            return None;
        }
        Some(Draft {
            id: c.draft,
            on: c.kind.kept_on()?,
            body: c.to_send(cx),
            caret: c.input.read(cx).caret(cx),
            failed: c.told.is_some(),
            stayed: c.told.as_ref().is_some_and(|t| t.stayed),
            sending: None,
            known: c.known.clone(),
            over: matches!(c.kind, ComposerKind::Edit { .. }).then(|| c.over.clone()),
        })
    }

    pub(super) fn keep_draft(&mut self, cx: &mut Context<Self>) {
        let (Some(key), Some(open)) = (self.reading.detail_key.clone(), self.composer.as_ref()) else {
            return;
        };
        let (from, id, draft) = (open.from.clone(), open.draft, self.draft_of(open, cx));
        self.put_draft(&from, &key, id, draft, cx);
    }

    fn put_draft(
        &mut self,
        from: &Arc<Session>,
        key: &DetailKey,
        id: u64,
        draft: Option<Draft>,
        cx: &mut Context<Self>,
    ) {
        let there = self.drafts_of(key);
        match draft {
            Some(draft) if there.contains(&draft) => {}
            Some(draft) => self.edit_drafts(from, key, cx, move |d| d.keep(draft.clone())),
            None if there.iter().any(|d| d.id == id) => self.edit_drafts(from, key, cx, move |d| {
                d.take(id);
            }),
            None => {}
        }
    }

    fn drafts_of(&self, key: &DetailKey) -> &[Draft] {
        self.change_of(key).and_then(|c| c.source.as_ref()).map_or(&[], |s| &s.drafts)
    }

    pub(super) fn keep_draft_soon(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.composer.as_mut() else { return };
        let (id, wait) = (open.draft, cx.background_executor().timer(SETTLED));
        open.keeping = Some(cx.spawn(async move |this, cx| {
            wait.await;
            this.update(cx, |this, cx| {
                if this.composer.as_ref().is_some_and(|c| c.draft == id) {
                    this.keep_draft(cx);
                }
            })
            .ok();
        }));
    }

    pub(super) fn fold_composer(&mut self, cx: &mut Context<Self>) {
        self.keep_draft(cx);
        self.close_composer(cx);
    }

    fn cancel_composer(&mut self, cx: &mut Context<Self>) {
        let (Some(key), Some((from, id))) =
            (self.reading.detail_key.clone(), self.composer.as_ref().map(|c| (c.from.clone(), c.draft)))
        else {
            return;
        };
        self.put_draft(&from, &key, id, None, cx);
        self.close_composer(cx);
    }

    pub(super) fn draft_goes(
        &mut self,
        key: &DetailKey,
        written: &Composer,
        known: Option<Vec<u64>>,
        cx: &mut Context<Self>,
    ) {
        let Some(mut draft) = self.draft_of(written, cx) else { return };
        draft.sending = Some(std::process::id());
        draft.failed = false;
        draft.known = known;
        self.edit_drafts(&written.from, key, cx, move |d| d.keep(draft.clone()));
    }

    pub(super) fn draft_waits(&mut self, key: &DetailKey, written: &Composer, shown: Option<u64>) -> Rc<()> {
        let waits = Rc::new(());
        let (from, draft) = (written.from.clone(), written.draft);
        self.drafts.out.push(Out { from, key: key.clone(), draft, shown, waits: Rc::downgrade(&waits) });
        waits
    }

    fn take_back_unanswered(&mut self, cx: &mut Context<Self>) {
        let (gone, out): (Vec<Out>, Vec<Out>) =
            std::mem::take(&mut self.drafts.out).into_iter().partition(|o| o.waits.strong_count() == 0);
        self.drafts.out = out;
        for Out { from, key, draft, shown, .. } in gone {
            if let Some(shown) = shown.filter(|id| self.running.sending.remove(id).is_some()) {
                self.lay_on(&key, cx, |c| c.lay_comments(|all| all.retain(|c| c.id != shown)));
            }
            let away = !self.still(&key, &from);
            if away || self.drafts_of(&key).iter().any(|d| d.id == draft && d.on_its_way()) {
                self.edit_drafts(&from, &key, cx, move |all| {
                    for d in all.drafts.iter_mut().filter(|d| d.id == draft && d.on_its_way()) {
                        (d.sending, d.failed) = (None, true);
                    }
                });
            }
        }
    }

    pub(super) fn draft_went(&mut self, key: &DetailKey, written: &Composer, cx: &mut Context<Self>) {
        let id = written.draft;
        self.edit_drafts(&written.from, key, cx, move |d| {
            d.take(id);
        });
    }

    pub(super) fn draft_back(&mut self, key: &DetailKey, written: &Composer, cx: &mut Context<Self>) {
        if let Some(draft) = self.draft_of(written, cx) {
            self.edit_drafts(&written.from, key, cx, move |d| d.keep(draft.clone()));
        }
    }

    pub(super) fn drafts_waiting(&self, c: &Change, cx: &App) -> usize {
        let open = self.composer.as_ref().filter(|c| c.written(cx)).map(|c| c.draft);
        let kept = c.source.as_ref().map_or(&[][..], |s| &s.drafts);
        kept.iter().filter(|d| !d.on_its_way() && Some(d.id) != open).count() + usize::from(open.is_some())
    }

    pub(super) fn discard_draft(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(key) = self.reading.detail_key.clone() else { return };
        let Some(from) = self.session_of(&key) else { return };
        let Some(draft) = self.drafts_of(&key).get(ix).cloned() else { return };
        let id = draft.id;
        self.edit_drafts(&from, &key, cx, move |d| {
            d.take(id);
        });
        let act = ToastAct::KeepDraft { from, key, draft: Box::new(draft) };
        self.notice_with(Say::Info, "Draft discarded.", Some(act));
    }

    pub(super) fn resume_draft(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.reading.detail_key.clone() else { return };
        let Some(draft) = self.drafts_of(&key).get(ix).cloned() else { return };
        self.open_on(draft.on.clone(), Some(draft), window, cx);
    }

    pub(super) fn show_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &self.composer {
            return window.focus(&open.input.read(cx).focus_handle.clone(), cx);
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        match c.rows.iter().position(|r| matches!(r, DiffRow::Draft { .. })) {
            Some(row) => self.goto_row(row, cx),
            None => {
                self.reading.show_pane(Pane::Overview, cx);
                self.reading.jump_to_top(cx);
            }
        }
    }

    pub(super) fn place_label(&self, on: &Place) -> SharedString {
        let Some(Load::Ready(c)) = self.reading.detail() else { return "Comment".into() };
        let source = c.source.as_ref();
        let here = |a: &InlineAnchor| {
            let ahead = source.and_then(|s| s.ahead.as_deref());
            anchor_at(&ahead.and_then(|x| x.to_local(a)).unwrap_or_else(|| a.clone()))
        };
        match on {
            Place::Change => "On the change".into(),
            Place::Lines { anchor, .. } => here(anchor),
            Place::Reply { parent, .. } => {
                let root = source.and_then(|s| s.comments.iter().find(|x| x.id == *parent));
                format!("Reply to {}", root.map_or("a comment", |r| r.author.as_str())).into()
            }
            Place::Edit { .. } | Place::Held { .. } => "Edit comment".into(),
        }
    }

    pub(super) fn open_at(&mut self, on: Place, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(open), Some(Load::Ready(c))) = (&self.composer, self.reading.detail())
            && open.kind.on().is_some_and(|o| c.same_place(&o, &on))
        {
            match open.written(cx) {
                true => window.focus(&open.input.read(cx).focus_handle.clone(), cx),
                false => self.fold_composer(cx),
            }
            return;
        }
        self.open_on(on, None, window, cx);
    }

    pub(super) fn move_composer(&mut self, a: usize, b: usize, cx: &mut Context<Self>) {
        if self.composer.as_ref().is_some_and(|c| c.known.is_some()) {
            self.answer("This comment may have been posted. Send it again or discard it first.");
            return crate::frames::notify(cx);
        }
        let Some(Place::Lines { anchor, head }) = self.place_over(a, b, cx) else { return };
        let Some(key) = self.reading.detail_key.clone() else { return };
        let Some(open) = &mut self.composer else { return };
        let ComposerKind::Comment { anchor: on, head: at, parent: None } = &mut open.kind else { return };
        (*on, *at, open.follow) = (Some(anchor), head, true);
        let (from, id) = (open.from.clone(), open.draft);
        if let Some(draft) = self.composer.as_ref().and_then(|o| self.draft_of(o, cx)) {
            self.edit_drafts(&from, &key, cx, move |d| {
                d.take(id);
                d.keep(draft.clone());
            });
        }
        crate::frames::notify(cx);
    }

    fn open_on(&mut self, on: Place, draft: Option<Draft>, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_some() {
            self.fold_composer(cx);
        }
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        if c.pr.is_none() {
            return;
        }
        let Some(source) = c.source.as_ref() else { return };
        let (kind, words) = match &on {
            Place::Change => {
                (ComposerKind::Comment { anchor: None, head: None, parent: None }, String::new())
            }
            Place::Lines { anchor, head } => {
                let (anchor, head) = (Some(anchor.clone()), head.clone());
                (ComposerKind::Comment { anchor, head, parent: None }, String::new())
            }
            Place::Reply { parent, anchor } => (
                ComposerKind::Comment { anchor: anchor.clone(), head: None, parent: Some(*parent) },
                String::new(),
            ),
            Place::Edit { comment } => {
                let Some(x) = source.comments.iter().find(|x| x.id == *comment) else { return };
                (ComposerKind::Edit { comment: *comment }, x.body.clone())
            }
            Place::Held { body, .. } => {
                let id = c.held_at(&on);
                let Some(x) = source.comments.iter().find(|x| Some(x.id) == id) else { return };
                (ComposerKind::PendingEdit { id: x.id, body: body.clone() }, self.read_names(body))
            }
        };
        let held = self.held_for_lines(&kind);
        let on = held.as_ref().map_or(on, |c| Place::Held { id: c.id, body: c.body.clone() });
        let draft = draft
            .or_else(|| source.drafts.iter().find(|d| c.same_place(&d.on, &on) && !d.on_its_way()).cloned());
        let code = c.line_of(&kind.on().unwrap_or(Place::Change)).is_some_and(|r| c.row_file[r].is_some())
            && !self.threads_in_place();
        let most = most_lines(window);
        let (kind, words) = match (held, kind) {
            (Some(Choosing { id, body, .. }), ComposerKind::Comment { anchor: Some(anchor), head, .. }) => {
                let words = self.read_names(&body);
                (ComposerKind::Rehang { id, body, anchor, head }, words)
            }
            (_, kind) => (kind, words),
        };
        self.choosing = None;
        let says = match &kind {
            ComposerKind::Comment { parent: Some(_), .. } => "Write a reply…",
            _ => "Write a comment…",
        };
        let field = |f: TextField| {
            let f = f.bare().at_least(2).at_most(most);
            if code { f.looks(crate::field::on_code) } else { f }
        };
        let Some(mut open) = self.new_composer(&words, kind, says, field, window, cx) else { return };
        if let Some(d) = draft {
            let (text, pictures) = super::pasted::shorten(&self.read_names(&d.body));
            (open.pictured, open.pictures) = (pictures.len(), pictures);
            let caret = d.caret.min(text.len());
            let repo = self.reading.detail_repo().unwrap_or_default();
            open.mentioning.keep(murdock_core::forge::named_in(&text, self.members_of(repo)));
            open.blank = text.trim().is_empty();
            open.input.update(cx, |f, cx| {
                f.set_text(&text, cx);
                f.select(caret..caret, cx);
            });
            open.draft = d.id;
            open.over = d.over.unwrap_or(open.over);
            open.told = match (&d.known, d.failed) {
                (Some(_), _) => Some(Told::plain("Couldn’t confirm delivery.")),
                (None, true) if d.stayed => Some(Told { stayed: true, ..Told::plain(STAYED) }),
                (None, true) => Some(Told::plain("Couldn’t post. Your draft is here.")),
                _ => None,
            };
            open.known = d.known;
        } else {
            let end = open.input.read(cx).text(cx).len();
            open.input.update(cx, |f, cx| f.select(end..end, cx));
        }
        window.focus(&open.input.read(cx).focus_handle.clone(), cx);
        self.composer = Some(open);
        if let Some(repo) = self.reading.detail_repo() {
            self.ensure_members(repo, cx);
        }
        crate::frames::notify(cx);
    }

    fn held_for_lines(&self, kind: &ComposerKind) -> Option<Choosing> {
        let on_lines = matches!(kind, ComposerKind::Comment { anchor: Some(_), parent: None, .. });
        self.choosing.clone().filter(|c| on_lines && self.reading.detail_key.as_ref() == Some(&c.key))
    }

    pub(super) fn sync_writing(&mut self, cx: &mut Context<Self>) {
        self.take_back_unanswered(cx);
        self.make_room(cx);
        self.place_composer();
        self.stand_still();
        let (ready, shut) = match self.reading.detail() {
            Some(Load::Ready(c)) => (true, c.pr.is_none()),
            _ => (false, false),
        };
        if ready && self.composer.is_some() && (shut || self.composer_slot().is_none()) {
            self.fold_composer(cx);
            self.make_room(cx);
        }
    }

    fn stand_still(&mut self) {
        let shown = |b: &Bounds<Pixels>| {
            self.reading.composer_scrolls().iter().all(|(scroll, _)| scroll.bounds().intersects(b))
        };
        let drawn = self.composer.as_ref().and_then(|open| open.stood.at.take().0).filter(shown);
        let Some(open) = &mut self.composer else { return };
        let pane = Some(self.reading.pane);
        let Some((c, view)) = self.reading.front() else { return };
        let scrolled = view.scrolled(c);
        if open.stood.rows.as_ref().is_some_and(|rows| Arc::ptr_eq(rows, &c.rows)) {
            open.stood.scrolled = scrolled;
            return;
        }
        let said: Vec<u64> = c.source.iter().flat_map(|s| &s.comments).map(|x| x.id).collect();
        let depth = match open.slot {
            Some(Slot::Room { row, step }) => view.depth_of(c, row, step),
            _ => None,
        };
        let at = open.stood.at.clone();
        let before = std::mem::replace(
            &mut open.stood,
            Stood { rows: Some(c.rows.clone()), said, pane, depth, scrolled, at },
        );
        let same = before.said == open.stood.said || before.pane != open.stood.pane;
        if before.rows.is_none() || same || drawn.is_none() {
            return;
        }
        if let (Some(was), Some(now)) = (before.depth, depth) {
            view.shift(c, (now - scrolled) - (was - before.scrolled));
        }
        open.stood.at.set((drawn, true));
    }

    fn make_room(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.composer
            && let Some(Load::Ready(c)) = self.reading.detail.as_ref().map(|r| &r.state)
            && let Some(kept) = c.source.as_ref().and_then(|s| s.drafts.iter().find(|d| d.id == open.draft))
        {
            open.kind.stand_on(&kept.on);
        }
        let writing = self
            .composer
            .as_ref()
            .and_then(|w| Some(Writing { on: w.kind.on()?, draft: w.draft, rows: w.rows }));
        let opens = self.composer.as_ref().is_some_and(|w| w.stood.rows.is_none());
        let moved = {
            let Some((c, view)) = self.reading.front_mut() else { return };
            if c.source.as_ref().is_none_or(|s| s.writing == writing) {
                false
            } else {
                let on = writing.as_ref().and_then(|w| c.line_of(&w.on));
                let before = c.rows.clone();
                c.set_writing(writing.clone());
                view.rows_laid(c, &before, on);
                self.code.rows_moved(&Moved::laid(&before, c));
                true
            }
        };
        if moved {
            if opens {
                self.code.lines = None;
                if self.code.selected_rows().is_some() {
                    self.code.selection = None;
                }
            }
            crate::frames::notify(cx);
        }
    }

    pub(super) fn composer_slot(&self) -> Option<Slot> {
        self.composer.as_ref()?.slot
    }

    pub(super) fn place_composer(&mut self) {
        let slot = self.slot_now();
        if let Some(open) = &mut self.composer {
            open.slot = slot;
        }
    }

    fn slot_now(&self) -> Option<Slot> {
        let open = self.composer.as_ref()?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let on = open.kind.on()?;
        if !self.threads_in_place() {
            let row = c.room()?;
            return self.step_with(c, row).map(|step| Slot::Room { row, step });
        }
        let in_thread = |id: u64| {
            let row = c.rows.iter().position(|r| matches!(r, DiffRow::Comment { id: x, .. } if *x == id));
            row.map(Slot::Thread)
        };
        match &on {
            Place::Change => Some(Slot::Discussion),
            Place::Reply { parent, .. } => in_thread(*parent),
            Place::Edit { comment } => in_thread(*comment),
            Place::Held { .. } => c.line_of(&on).map(Slot::Thread),
            Place::Lines { .. } => None,
        }
    }

    fn step_with(&self, c: &Change, row: usize) -> Option<usize> {
        let view = &self.reading.detail_view;
        let shows = |step: &usize| view.showing_rows(*step, c).is_some_and(|rows| rows.contains(&row));
        match view.on_page(c) {
            true => {
                let mut steps = view.focused_ide.into_iter().chain(0..view.page_model.sections.len());
                steps.find(|s| shows(s))
            }
            false => shows(&0).then_some(0),
        }
    }

    pub(super) fn composer_room(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Option<page::Room> {
        let Some(Slot::Room { row, step }) = self.composer_slot() else { return None };
        let (on, card) = (c.written_on(row), self.composer_card(c, row, t.code(), cx)?);
        Some(page::Room { on, over: page::Over { row, step, card: std::cell::RefCell::new(Some(card)) } })
    }

    /// The recordings of the comments beside the code, each where its rows are.
    pub(super) fn comment_films(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Vec<page::Over> {
        let film = |f: &change::FilmRow| {
            let step = self.step_with(c, f.row)?;
            let film = self.comment_recording(f.of, &f.url, &f.alt, t.code(), cx);
            let frame = crate::ui::film_frame(film).max_w(px(f.room as f32)).block_mouse_except_scroll();
            let card = div().pl(px(change::words_left(f.depth))).flex().child(frame).into_any_element();
            Some(page::Over { row: f.row, step, card: std::cell::RefCell::new(Some(card)) })
        };
        c.films.iter().filter_map(film).collect()
    }

    fn composer_card(&self, c: &Change, row: usize, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.composer.as_ref()?;
        let boxed = matches!(c.rows.get(row), Some(DiffRow::Room { boxed: true, .. }));
        let ends =
            matches!(c.rows.get(row + open.rows), Some(DiffRow::Air { at: change::InBox::Bottom, .. }));
        // The rows it stands on are more than the card by this: less than nothing where it goes on into the row
        // the box ends with, up to its border.
        let (air, more) = match (boxed, ends) {
            (true, true) => (0., 1. - change::BOX_END),
            (true, false) => (0., 0.),
            (false, _) => (CARD_AIR, 2. * CARD_AIR),
        };
        let spare = Rc::new(Cell::new(0.));
        let body = self.composer_body(t, true, Some(&spare), cx)?;
        let borders = if boxed { 0. } else { 2. };
        let card = self.measured(open, Some((more + borders, spare)), body, cx);
        let card = card.min_h(px(open.rows as f32 * DIFF_ROW_H - more)).block_mouse_except_scroll();
        let card = match boxed {
            true => {
                let card = card.max_w(change::box_w(crate::change::ch_w(cx)) - px(2.));
                // glyph: inside the one pixel of the box's border, past the rail at the row's edge.
                div().w_full().pl(px(3.)).pr(px(1.)).child(card)
            }
            false => card
                .max_w(px(CARD_W))
                .rounded(px(change::BOX_RADIUS))
                .border_1()
                .border_color(t.border)
                .bg(t.surface),
        };
        let room =
            self.reading.composer_scrolls().first().map_or(0., |(h, _)| f32::from(h.bounds().size.width));
        let narrow = !boxed && room > 0. && room < NARROW;
        Some(
            div()
                .debug_selector(|| "composer-card".into())
                .absolute()
                .top(px(air))
                // scale: 8 px either side where there is no room for the gutter.
                .left(px(if narrow { 8. } else { change::CODE_LEFT }))
                .right(px(if narrow { 8. } else { change::CODE_INSET - change::CODE_LEFT }))
                .font_family(SANS)
                .text_color(t.text)
                .whitespace_normal()
                .child(card)
                .into_any_element(),
        )
    }

    /// `on_rows`: what its rows hold beside it, and what it holds that it does not need.
    fn measured(
        &self,
        open: &Composer,
        on_rows: Option<(f32, Rc<Cell<f32>>)>,
        card: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let (held, follow) = (open.rows, open.follow);
        let main = cx.entity().downgrade();
        let (stood, scroll) = (open.stood.at.clone(), self.reading.composer_scrolls().into_iter().next());
        let measure = canvas(
            move |b: Bounds<Pixels>, window, _| {
                let (at, hold) = stood.replace((Some(b), false));
                if let (Some(at), true, Some((scroll, _))) = (at, hold, &scroll)
                    && at.top() != b.top()
                {
                    let now = scroll.offset();
                    scroll.set_offset(point(now.x, (now.y + at.top() - b.top()).min(px(0.))));
                    stood.set((Some(at), false));
                    window.request_animation_frame();
                }
                let rows = on_rows.as_ref().map_or(held, |(more, spare)| {
                    ((f32::from(b.size.height) - spare.get() + more) / DIFF_ROW_H).ceil() as usize
                });
                if rows != held || follow {
                    let main = main.clone();
                    window.on_next_frame(move |_, cx| {
                        main.update(cx, |this, cx| this.fit_composer(b, rows, cx)).ok();
                    });
                }
            },
            |_, _, _, _| {},
        );
        card.relative().child(measure.absolute().inset_0())
    }

    fn fit_composer(&mut self, b: Bounds<Pixels>, rows: usize, cx: &mut Context<Self>) {
        let Some(open) = self.composer.as_mut() else { return };
        if open.rows != rows {
            open.rows = rows;
            return crate::frames::notify(cx);
        }
        if !std::mem::take(&mut open.follow) {
            return;
        }
        let mut b = b;
        for (handle, over) in self.reading.composer_scrolls() {
            b = bring_into_view(&handle, over, b);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn composer_in_box(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        match self.composer_slot()? {
            Slot::Discussion => {
                let body = self.composer_body(t, false, None, cx)?;
                Some(self.measured(self.composer.as_ref()?, None, body, cx).occlude())
            }
            _ => None,
        }
    }

    pub(super) fn composer_in_thread(
        &self,
        row: usize,
        rewrites: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let edits = self.composer.as_ref()?.kind.is_edit();
        match self.composer_slot()? {
            Slot::Thread(at) if at == row && edits == rewrites => {
                let body = self.composer_body(t, false, None, cx)?;
                Some(self.measured(self.composer.as_ref()?, None, body, cx).occlude())
            }
            _ => None,
        }
    }

    /// `spare` hears how much higher it is made than it needs to be: room under what is written.
    fn composer_body(
        &self,
        t: &Theme,
        code: bool,
        spare: Option<&Rc<Cell<f32>>>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let c = self.composer.as_ref()?;
        let posting = match (self.reading.detail(), self.reading.detail_repo()) {
            (Some(Load::Ready(d)), Some(repo)) => {
                d.pr.as_ref().is_some_and(|p| self.ops.kind_in(repo, OpKind::Host(p.id)))
            }
            _ => false,
        };
        let btn = |id: &'static str, label: &'static str| button(id, label).when(code, |b| b.on_code());
        let on = c.kind.on().unwrap_or(Place::Change);
        let (label, path) = (self.place_label(&on), matches!(on, Place::Lines { .. }));
        let preview = c.preview && !c.blank;
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(32.))
            .pl_3()
            .pr_1()
            .rule(Side::Bottom, Parts::Bar, t.border_variant)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .type_size(Size::Small)
                    .text_color(t.text)
                    .when(path, |d| d.font_family(mono()))
                    .when(!path, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(match path {
                        true => crate::select::read(label).into_any_element(),
                        false => crate::select::label(label).into_any_element(),
                    }),
            )
            .child(
                btn("composer-preview", if preview { "Write" } else { "Preview" })
                    .small()
                    .disabled(c.blank)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        let Some(open) = this.composer.as_mut() else { return };
                        open.preview = !open.preview;
                        open.follow = true;
                        if !open.preview {
                            window.focus(&open.input.read(cx).focus_handle.clone(), cx);
                        }
                        crate::frames::notify(cx);
                    })),
            );
        let writing = match preview {
            true => crate::scroll::y(div().id("composer-preview-text"))
                .max_h(px(LINE_H * MOST_LINES as f32 + 16.))
                .px_3()
                .py_2()
                .bg(t.editor)
                .child(crate::select::plain_page(
                    crate::select::column::PREVIEW,
                    comment_text(
                        t,
                        &c.said(cx),
                        None,
                        |_, p, said| div().child(crate::select::read_prose(p.clone()).says(said)),
                        |drawn, _, _| drawn,
                    ),
                ))
                .into_any_element(),
            false => div()
                .bg(t.editor)
                .px_3()
                .py_2()
                .typeset(t, Role::Body)
                .line_height(px(LINE_H))
                .child(self.with_mentions(c, t, cx))
                .into_any_element(),
        };
        let pasted = self.pasted_row(c, t, code, cx).filter(|_| !preview);
        let writing = self.takes_pasted(div(), &c.input, t, cx).bg(t.editor).child(writing);
        let writing = writing.children(pasted.map(|row| row.px_3().pb_2()));
        let told = c.told.as_ref().map(|told| {
            div().px_3().py_1().rule(Side::Top, Parts::InCard, t.border_variant).child(told.draw(
                t,
                code,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    if let Some(told) = this.composer.as_mut().and_then(|c| c.told.as_mut()) {
                        told.open = !told.open;
                    }
                    crate::frames::notify(cx);
                }),
            ))
        });
        let tool =
            |id: &'static str, icon: Icon, says: SharedString, on: fn(&mut Main, &mut Context<Main>)| {
                btn(id, "").small().icon(icon).tooltip(says).disabled(preview).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| {
                        on(this, cx);
                        if let Some(open) = &this.composer {
                            window.focus(&open.input.read(cx).focus_handle.clone(), cx);
                        }
                    },
                ))
            };
        let tools = div()
            .flex()
            .items_center()
            .gap_1()
            .child(tool("composer-mention", Icon::Mention, "Mention".into(), |this, cx| {
                this.start_mention(cx)
            }))
            .child(tool("composer-code", Icon::Code, "Insert code".into(), |this, cx| this.insert_code(cx)))
            .children(self.files_go().map(|goes| {
                tool("composer-picture", Icon::Picture, goes.on_button().into(), |this, cx| {
                    this.pick_pictures(cx)
                })
            }));
        let foot = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_2()
            .py_2()
            .rule(Side::Top, Parts::Bar, t.border_variant)
            .child(tools)
            .child(div().flex_1())
            .child(self.composer_buttons(c, posting, code, cx));
        let spare = spare.cloned().map(|spare| {
            let says = canvas(move |b, _, _| spare.set(f32::from(b.size.height)), |_, _, _, _| {});
            div().flex_grow(1.).bg(t.editor).child(says.size_full())
        });
        let body = div().w_full().flex().flex_col().child(head).child(writing);
        Some(body.children(spare).children(told).child(foot))
    }

    fn composer_buttons(&self, c: &Composer, posting: bool, code: bool, cx: &mut Context<Self>) -> Div {
        let btn = |id: &'static str, label: &'static str| button(id, label).when(code, |b| b.on_code());
        let denied = self.denied_here(murdock_core::forge::access::Action::Comment);
        let again = c.told.is_some();
        let submit =
            |id: &'static str, label: &'static str| {
                btn(id, label).primary().sends().disabled(c.blank).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.submit_composer(window, cx)),
                )
            };
        let row = div().flex().items_center().gap_2();
        if c.kind.is_edit() {
            let verb = match c.kind {
                ComposerKind::Rehang { .. } => "Use these lines",
                _ if again => "Try again",
                _ => "Save",
            };
            let cancel = btn("cancel", "Cancel")
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_composer(cx)));
            return row.child(cancel).child(submit("post", verb));
        }
        match c.reviewing || self.reviewing() {
            true => {
                let verb = if self.reviewing() { "Add to review" } else { "Start review" };
                row.child(
                    btn("post-now", if again { "Retry post now" } else { "Post now" })
                        .tooltip("Post this comment alone; the review stays here")
                        .pressed(posting)
                        .disabled(c.blank)
                        .disabled_because(denied)
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| this.post_comment(window, cx)),
                        ),
                )
                .child(submit("post", verb))
            }
            false => row
                .child(
                    btn("start-review", "Start review")
                        .tooltip("Keep this comment here until you submit the review")
                        .disabled(c.blank)
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| this.add_to_review(window, cx)),
                        ),
                )
                .child(
                    submit("post", if again { "Try again" } else { "Post now" })
                        .pressed(posting)
                        .disabled_because(denied),
                ),
        }
    }

    /// The text of `c`, and the people its @ can be. They hang by the text, so they never lie on it.
    pub(super) fn with_mentions(&self, c: &Composer, t: &Theme, cx: &mut Context<Self>) -> Div {
        let now = self.mentions(c, cx);
        let up = now.is_some();
        let says = c.mentioning.drawn.shows(up, || now);
        let (t, main, field) = (*t, cx.weak_entity(), c.input.clone());
        let list = crate::popup::under(("people", c.input.entity_id()), up, move || {
            let list = super::people::mention_list(&t, &*says?, &field, &main);
            Some((crate::ui::raised(&t), list.font_family(SANS).whitespace_nowrap()))
        });
        div().relative().w_full().flex().child(c.input.clone()).child(list)
    }

    fn insert_code(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.composer else { return };
        open.input.update(cx, |f, cx| {
            let (text, at) = (f.text(cx), f.selected(cx));
            let (put, select) = as_code(&text, at.clone());
            f.replace(at, &put, cx);
            f.select(select, cx);
        });
    }

    fn start_mention(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.composer else { return };
        open.input.update(cx, |f, cx| {
            let (text, at) = (f.text(cx), f.caret(cx));
            let apart = text[..at].chars().next_back().is_none_or(char::is_whitespace);
            f.replace(at..at, if apart { "@" } else { " @" }, cx);
        });
    }

    pub(super) fn loose_drafts(&self, c: &Change, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let loose = c.loose_drafts();
        if loose.is_empty() {
            return Vec::new();
        }
        let title = div().px_3().pt_2().pb_1().typeset(t, Role::Meta).child("Drafts").into_any_element();
        let rows = loose.into_iter().map(|(ix, d)| {
            let says = self.read_names(d.first_line());
            let lost = d.on != Place::Change && c.line_of(&d.on).is_none();
            let line = div().id(("loose-draft", ix)).flex().items_center().gap_2().h(px(32.)).px_3();
            let body = change::draft_line(
                div().flex_1().min_w_0().flex().gap_2(),
                t,
                d.state().into(),
                says.into(),
                d.failed,
            );
            let at = match &d.on {
                Place::Change => None,
                on @ Place::Lines { .. } => {
                    Some(meta(t, crate::select::read(self.place_label(on)).beside()).flex_shrink_0())
                }
                on => Some(meta(t, self.place_label(on)).flex_shrink_0()),
            };
            let gone = match &d.on {
                Place::Lines { .. } => "its lines are gone",
                _ => "its comment is gone",
            };
            let gone = lost.then(|| meta(t, crate::select::read(gone).beside()).flex_shrink_0());
            let words = self.read_names(&d.body);
            let first = match lost {
                true => button(("copy-draft", ix), "Copy").small().on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| this.copy_text("the draft", words.clone(), cx),
                )),
                false => button(("resume-loose", ix), "Resume").small().on_click(
                    cx.listener(move |this, _: &ClickEvent, window, cx| this.resume_draft(ix, window, cx)),
                ),
            };
            line.child(body)
                .children(at)
                .children(gone)
                .child(first)
                .child(
                    button(("discard-loose", ix), "Discard")
                        .small()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.discard_draft(ix, cx))),
                )
                .into_any_element()
        });
        std::iter::once(title).chain(rows).collect()
    }
}

impl super::state::OnScreen {
    fn composer_scrolls(&self) -> Vec<(ScrollHandle, f32)> {
        let view = &self.detail_view;
        if self.pane == Pane::Overview {
            return vec![(view.overview.clone(), PAGE_AIR)];
        }
        let Some(Load::Ready(c)) = self.detail() else { return Vec::new() };
        let code = view.code_handle(c).map(|h| (h.0.borrow().base_handle.clone(), 0.));
        code.into_iter().chain(view.on_page(c).then(|| (view.page.clone(), 0.))).collect()
    }
}

fn as_code(text: &str, at: Range<usize>) -> (String, Range<usize>) {
    let picked = &text[at.clone()];
    if !picked.contains('\n') {
        let start = at.start + 1;
        return (format!("`{picked}`"), start..start + picked.len());
    }
    let before = if at.start == 0 || text[..at.start].ends_with('\n') { "" } else { "\n" };
    let after = if at.end == text.len() || text[at.end..].starts_with('\n') { "" } else { "\n" };
    let start = at.start + before.len() + 4;
    (
        format!("{before}```\n{}\n```{after}", picked.trim_end_matches('\n')),
        start..start + picked.trim_end_matches('\n').len(),
    )
}

/// Kept free over a box that is brought into view on the page, so the end of what it answers shows.
const PAGE_AIR: f32 = 32.;

fn bring_into_view(handle: &ScrollHandle, over: f32, b: Bounds<Pixels>) -> Bounds<Pixels> {
    let view = handle.bounds();
    let (top, bottom) = (view.top() + px(over + CARD_AIR), view.bottom() - px(CARD_AIR));
    let by = if b.bottom() > bottom {
        bottom - b.bottom()
    } else if b.top() < top {
        (top - b.top()).min(bottom - b.bottom())
    } else {
        px(0.)
    };
    if by == px(0.) {
        return b;
    }
    let was = handle.offset();
    let now = (was.y + by).clamp(-handle.max_offset().y, px(0.));
    handle.set_offset(point(was.x, now));
    Bounds { origin: point(b.origin.x, b.origin.y + now - was.y), size: b.size }
}

/// What a comment shows among its words.
pub(super) enum Shown<'a> {
    Picture(AnyElement),
    /// A recording, by its words.
    Film(&'a str),
}

/// What stands round picture `n` of a comment, by its address.
pub(super) type Framed<'a> = &'a dyn Fn(usize, &str, Shown) -> AnyElement;

/// `line` draws the text at `n`: each block has two, its own and one for a note on it. `over` has the whole block,
/// which may be drawn as a picture. `framed` has
/// a picture and its address, or is none where nothing reads the pictures that are not here.
pub(super) fn comment_text(
    t: &Theme,
    text: &str,
    framed: Option<Framed>,
    line: impl Fn(usize, &Prose, Said) -> Div,
    over: impl Fn(Div, usize, Said) -> Div,
) -> Div {
    let col = div().flex().flex_col().typeset(t, Role::Body).line_height(px(LINE_H));
    col.children(markdown::comment(text.trim()).into_iter().enumerate().map(|(n, (apart, b))| {
        let tie = if apart { Tie::Apart } else { Tie::Line };
        let said = markdown::said_of(&b, tie).unwrap_or_default();
        let note = |says: &str| line(2 * n + 1, &Prose::plain(says.to_string()), says.to_string().into());
        let line = |p: &Prose| line(2 * n, &p.clone().linked(None), said.clone());
        let block = match &b {
            Block::Heading { text, .. } => line(text).font_weight(FontWeight::SEMIBOLD),
            Block::Paragraph(text) => match murdock_core::forge::charts::says(&text.text) {
                Some(says) => note(&says).text_color(t.text_muted),
                None => line(text),
            },
            Block::Diagram(text) if let Some(chart) = chart_picture(t, &text.text, note) => chart,
            Block::Quote(text) => {
                line(text).pl_3().rule(Side::Left, Parts::Quote, t.border).text_color(t.text_muted)
            }
            Block::Diagram(text) if murdock_core::diagram::kept::too_large(&text.text) => {
                super::diagrams::too_large(t, &text.text, note(super::diagrams::TOO_LARGE), || {
                    code_box(t, line(text))
                })
            }
            Block::Code(text) | Block::Diagram(text) | Block::Table { source: text, .. } => {
                code_box(t, line(text))
            }
            Block::Rule => {
                crate::rule::line(crate::rule::Along::Across, crate::rule::Parts::Authored).bg(t.border)
            }
            Block::Picture { url, fallback, caption, .. } => {
                let framed = framed.map(|framed| move |shown: Shown| framed(n, url, shown));
                let caption = caption.as_ref().map(|says| note(says).text_color(t.text_muted));
                comment_picture(t, (url, fallback), framed, line).children(caption)
            }
            Block::Item { under, marker, text, .. } => div()
                .flex()
                .items_start()
                .children(under.iter().map(|digits| crate::ui::list_slot(*digits, 16., 4.)))
                .child(crate::ui::list_mark(t, marker.says(), marker.digits(), 16., 4.))
                .child(line(text).flex_1().min_w_0()),
        };
        over(block, 2 * n, said).when(apart, |d| d.mt_2())
    }))
}

/// A picture of a comment, the room it will take, or its link where it will not come.
pub(super) fn comment_picture(
    t: &Theme,
    (url, fallback): (&str, &Prose),
    framed: Option<impl FnOnce(Shown) -> AnyElement>,
    line: impl Fn(&Prose) -> Div,
) -> Div {
    let alone =
        |el: AnyElement| div().py_1().child(div().flex().child(div().min_w_0().max_w_full().child(el)));
    use murdock_core::artifact_files::{Found, found};
    let film = found(url) == Some(Found::Recording);
    let picture = if film { None } else { crate::ui::hosted_picture(t, url, None) };
    let Some(framed) = framed else { return picture.map_or_else(|| line(fallback), alone) };
    if film {
        return div().py_1().child(framed(Shown::Film(&fallback.text)));
    }
    if let Some(picture) = picture {
        return alone(framed(Shown::Picture(picture)));
    }
    match crate::ui::coming_picture(t, url, None) {
        Some(room) => alone(room),
        None => div()
            .flex()
            .gap_1()
            .text_color(t.text_muted)
            .child(line(fallback))
            .child(crate::select::label(format!("· {}", markdown::UNREAD))),
    }
}

fn code_box(t: &Theme, text: Div) -> Div {
    div().p_2().rounded_md().bg(t.code_ground()).font_family(mono()).type_size(Size::Code).child(text)
}

fn chart_picture(t: &Theme, source: &str, note: impl Fn(&str) -> Div) -> Option<Div> {
    let picture = crate::ui::hosted_picture(t, &murdock_core::diagram::kept::address(source), None)?;
    let here = murdock_core::forge::charts::stays(source);
    Some(
        div()
            .overflow_hidden()
            .child(picture)
            .children(here.map(|says| super::diagrams::aside(t, note(&says)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::detail::read::follows_writes::page_up;

    /// It would go over newer words else, which nobody was shown.
    #[gpui::test]
    fn an_edit_put_aside_is_still_of_what_the_comment_said(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, id, _dir) = page_up(cx);
        let key = DetailKey::Pr { repo: 0, id };
        let on = Place::Edit { comment: 7 };
        let said = |body: &str| murdock_core::forge::Comment {
            id: 7,
            author_is_me: true,
            body: body.into(),
            ..Default::default()
        };
        let opens = |m: &mut Main, window: &mut Window, cx: &mut Context<Main>| {
            m.open_on(on.clone(), None, window, cx);
        };
        main.update_in(cx, |m, window, cx| {
            m.settings = None;
            m.lay_comments_on(&key, cx, |all| all.push(said("old")));
            opens(m, window, cx);
            m.composer.as_ref().unwrap().input.update(cx, |f, cx| f.set_text("mine", cx));
            m.keep_draft(cx);
            m.composer = None;
        });
        cx.run_until_parked();
        main.update_in(cx, |m, window, cx| {
            m.lay_comments_on(&key, cx, |all| *all.last_mut().unwrap() = said("newer"));
            opens(m, window, cx);
            let open = m.composer.as_ref().unwrap();
            assert_eq!((open.said(cx).as_str(), open.over.as_str()), ("mine", "old"));
        });
    }

    #[test]
    fn code_is_marked_for_what_is_selected() {
        assert_eq!(as_code("see  there", 4..4), ("``".into(), 5..5));
        assert_eq!(as_code("see it", 4..6), ("`it`".into(), 5..7));
        let (put, select) = as_code("see a\nb, then", 4..7);
        assert_eq!(put, "\n```\na\nb\n```\n");
        let after = format!("see {put}, then");
        assert_eq!(&after[select], "a\nb");
        assert_eq!(as_code("a\nb", 0..3).0, "```\na\nb\n```");
    }
}
