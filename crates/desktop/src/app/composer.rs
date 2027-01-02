use super::undo;
use super::{
    Load, Main,
    people::Mentioning,
    review::Told,
    runner::{OpKind, OpSpec},
    tabs::DetailKey,
    toasts::ToastAct,
    unsaved::{Before as WasShown, saving},
};
use crate::off::Off;
use crate::session::Session;
use crate::typo::{Size, Typeset};
use crate::{
    change::{Change, DiffRow, RowAct, Stage, anchor_at, put_comment},
    field::{InputEvent, TextField},
    theme::Theme,
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, FocusHandle, SharedString, Subscription, Task, Window, div};
use murdock_core::{
    artifact_files::{
        goes::{Goes, Why},
        scan,
    },
    diagram::kept,
    forge::{AsOf, Before, Comment, InlineAnchor, NewComment, PrState, ProviderKind, ReadAt, Unsure},
    notice::{self, Tone},
    review::{
        Scope,
        drafts::Place,
        kept_files::{PictureStayed, stayed_for},
        pending,
        words::{self, Edit, Unsent, WrittenSince},
    },
    stack::{PrField, refuse_open, set_pr_text},
    text::plural,
};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};

pub(super) const STAYED: &str = "Couldn’t upload picture. Your draft is here.";

pub(super) struct Composer {
    pub(super) from: Arc<Session>,
    pub(super) input: Entity<TextField>,
    opened_on: String,
    /// The whole of it, which an edit of a comment goes over and no other.
    pub(super) over: String,
    pub(super) kind: ComposerKind,
    pub(super) mentioning: Mentioning,
    pub(super) blank: bool,
    pub(super) pictures: Vec<super::pasted::Pasted>,
    pub(super) pictured: usize,
    pub(super) note: Option<SharedString>,
    pub(super) reviewing: bool,
    pub(super) told: Option<Told>,
    pub(super) known: Option<Vec<u64>>,
    pub(super) draft: u64,
    pub(super) keeping: Option<Task<()>>,
    pub(super) rows: usize,
    pub(super) follow: bool,
    pub(super) slot: Option<super::writing::Slot>,
    pub(super) stood: super::writing::Stood,
    pub(super) preview: bool,
    pub(super) _events: Subscription,
}

impl Composer {
    pub(super) fn written(&self, cx: &App) -> bool {
        let text = self.input.read(cx).text(cx);
        !text.trim().is_empty() && text.trim() != self.opened_on.trim()
    }
}

pub(super) struct PrEdit {
    pub(super) key: DetailKey,
    pub(super) field: PrField,
    pub(super) input: Entity<TextField>,
    pub(super) pictures: Vec<EditPicture>,
    /// How this host writes a caption the editor sets.
    pub(super) style: murdock_core::artifact_files::caption::Style,
    pub(super) focused: usize,
    pub(super) start: String,
    /// What the page had as it was opened: the page may read another under it.
    read: String,
    pub(super) asking: bool,
    /// It is here because it could not be saved.
    pub(super) unsaved: bool,
    _events: Vec<Subscription>,
}

/// A picture of the description being edited: its line, with the caption line under it if it has
/// one, the caption's field under the picture, and the text after it.
pub(super) struct EditPicture {
    pub(super) line: String,
    pub(super) caption: Entity<TextField>,
    /// The caption's markdown as it was read, so an untouched one keeps the bytes it was written in.
    was: String,
    pub(super) text: Entity<TextField>,
}

impl EditPicture {
    fn new(line: String, text: Entity<TextField>, cx: &mut Context<Main>) -> Self {
        let was = murdock_core::artifact_files::caption::source_of_chunk(&line)
            .map(|c| murdock_core::artifact_files::caption::normal(&c))
            .unwrap_or_default();
        let caption = cx.new(|cx| {
            let mut f = TextField::new("Add a caption…", cx).bare().submit_on_enter();
            f.set_text(&was, cx);
            f
        });
        Self { line, caption, was, text }
    }

    fn line(&self, style: murdock_core::artifact_files::caption::Style, cx: &App) -> String {
        use murdock_core::artifact_files::caption;
        let typed = caption::normal(&self.caption.read(cx).text(cx));
        match typed == self.was {
            true => self.line.clone(),
            false => caption::set_chunk(&self.line, style, &typed),
        }
    }
}

impl PrEdit {
    pub(super) fn text(&self, cx: &App) -> String {
        let first = self.input.read(cx).text(cx);
        let rest: Vec<(String, String)> =
            self.pictures.iter().map(|p| (p.line(self.style, cx), p.text.read(cx).text(cx))).collect();
        crate::markdown::join_pictures(&first, rest.iter().map(|(p, t)| (p.as_str(), t.as_str())))
    }

    pub(super) fn field(&self, i: usize) -> Option<&Entity<TextField>> {
        match i {
            0 => Some(&self.input),
            n => self.pictures.get(n - 1).map(|p| &p.text),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum ComposerKind {
    Comment { anchor: Option<InlineAnchor>, head: Option<ReadAt>, parent: Option<u64> },
    PendingEdit { id: u64, body: String },
    Edit { comment: u64 },
    Rehang { id: u64, body: String, anchor: InlineAnchor, head: Option<ReadAt> },
    Summary,
}

pub(super) struct Deleting {
    key: DetailKey,
    comment: u64,
    asking: Task<()>,
}

/// How a held comment is sent once its page is read again.
type SendHeld = Box<dyn FnOnce(&mut Main, NewComment, &mut Window, &mut Context<Main>)>;

/// A comment on its way to the host of the page `key`: as it is shown, and as it goes out.
pub(super) struct Sent {
    pub(super) key: DetailKey,
    shown: Comment,
    new: NewComment,
    /// Mine that are another: there before it, or landed since.
    others: Vec<u64>,
    host: ProviderKind,
}

impl Sent {
    fn is(&self, there: &Comment, all: &[Comment]) -> bool {
        // A picture is a file of this machine until it is sent.
        let bare = |text: &str| {
            let mut text = text.to_string();
            for shown in scan::scan(&text.clone()).into_iter().rev() {
                scan::put_href(&mut text, shown.href, "");
            }
            text
        };
        let new = pending::as_kept(&self.new, self.host, all);
        let new = NewComment { body: bare(&new.body), ..new };
        let raw = there.body_raw.as_ref().unwrap_or(&there.body);
        let there = Comment { body_raw: Some(bare(raw)), ..there.clone() };
        there.author_is_me && !self.others.contains(&there.id) && pending::is_posted(&new, &there, self.host)
    }
}

/// In `all`, the comments of the page `key` as its host has them, stands what is still being sent, but for one the
/// host has already.
pub(super) fn with_sending(all: &mut Vec<Comment>, key: &DetailKey, sending: &BTreeMap<u64, Sent>) {
    all.retain(|c| Stage::of(c.id) != Stage::Sending);
    let mut came: Vec<u64> = Vec::new();
    for s in sending.values().filter(|s| s.key == *key) {
        let is = |c: &&Comment| Stage::of(c.id) == Stage::Host && !came.contains(&c.id) && s.is(c, all);
        match all.iter().find(is).map(|c| c.id) {
            Some(id) => came.push(id),
            None => put_comment(all, s.shown.clone()),
        }
    }
}

/// A line comment posted while the host's head moved, and the send, run once the page is read again
/// (`Main::send_held`).
pub(super) struct HeldPost {
    pub(super) key: DetailKey,
    new: NewComment,
    /// As it is shown (`Running::sending`).
    temp: u64,
    window: gpui::AnyWindowHandle,
    send: SendHeld,
}

impl HeldPost {
    pub(super) fn on(&self) -> Option<Place> {
        let anchor = self.new.inline.clone().filter(|_| self.new.parent.is_none())?;
        Some(Place::Lines { anchor, head: self.new.head.clone() })
    }

    /// The page was read again, and its line stands at `place`. One whose line is gone goes as it is: the host is
    /// past the commit it names, refuses it, and the words are back.
    pub(super) fn stand_on(&mut self, place: &Place, sending: &mut BTreeMap<u64, Sent>) {
        let Place::Lines { anchor, head } = place else { return };
        let now = NewComment { inline: Some(anchor.clone()), head: head.clone(), ..self.new.clone() };
        if now.lost() {
            return;
        }
        tracing::info!(target: "murdock::ui", "held comment placed again: {}", anchor_at(anchor));
        self.new = now;
        if let Some(sent) = sending.get_mut(&self.temp) {
            sent.shown.inline.clone_from(&self.new.inline);
            sent.new = self.new.clone();
        }
    }
}

const NOT_PUSHED: &str = "Not pushed yet: push the branch to comment on these lines";

fn for_host(
    c: &Change,
    rows: RangeInclusive<usize>,
    anchor: InlineAnchor,
) -> Result<(InlineAnchor, Option<ReadAt>), &'static str> {
    let ahead = c.source.as_ref().and_then(|s| s.ahead.as_deref());
    let head = c.source.as_ref().and_then(|s| s.read_at.clone());
    let Some(ahead) = ahead else { return Ok((anchor, head)) };
    if rows.into_iter().any(|r| matches!(c.rows.get(r), Some(DiffRow::Line { unpushed: true, .. }))) {
        return Err(NOT_PUSHED);
    }
    Ok((ahead.to_host(&anchor).ok_or(NOT_PUSHED)?, head))
}

fn names_people<T>(wants: bool, members: Option<&Load<T>>) -> bool {
    wants && !matches!(members, Some(Load::Failed(_)))
}

impl Main {
    pub(super) fn comment_on(
        &mut self,
        a: usize,
        b: usize,
        picked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = match self.reading.detail() {
            Some(Load::Ready(c)) => c.room().and_then(|r| c.written_on(r)),
            _ => None,
        };
        let moves = picked && here.is_some_and(|(x, y)| (x, y) != (a, b) && a <= y && x <= b);
        let new = |w: &&Composer| matches!(w.kind, ComposerKind::Comment { .. }) && w.written(cx);
        if moves && self.composer.as_ref().filter(new).is_some() {
            return self.move_composer(a, b, cx);
        }
        match a == b {
            true => self.open_composer(Some(a), window, cx),
            false => {
                if let Some(on) = self.place_over(a, b, cx) {
                    self.open_at(on, window, cx);
                }
            }
        }
    }

    pub(super) fn place_over(&mut self, a: usize, b: usize, cx: &mut Context<Self>) -> Option<Place> {
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        c.pr.as_ref()?;
        let file = c.row_file.get(b).copied().flatten()?;
        let path = c.file_list[file].path.to_string();
        let lines: Vec<(Option<u32>, Option<u32>)> = (a..=b)
            .filter_map(|ix| match c.rows.get(ix) {
                Some(DiffRow::Line { old_no, new_no, .. }) => Some((*old_no, *new_no)),
                _ => None,
            })
            .collect();
        match for_host(c, a..=b, InlineAnchor::over(path, &lines)?) {
            Ok((anchor, head)) => Some(Place::Lines { anchor, head }),
            Err(why) => {
                self.answer(why);
                crate::frames::notify(cx);
                None
            }
        }
    }

    pub(super) fn open_composer(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        if c.pr.is_none() {
            return;
        }
        let inside = row
            .zip(c.room().and_then(|r| c.written_on(r)))
            .is_some_and(|(ix, (a, b))| a < b && (a..=b).contains(&ix));
        if inside
            && matches!(row.and_then(|r| c.rows.get(r)), Some(DiffRow::Line { .. }))
            && let Some(open) = self.composer.as_ref().filter(|w| w.written(cx))
        {
            window.focus(&open.input.read(cx).focus_handle.clone(), cx);
            return;
        }
        let on = match row.map(|r| (r, &c.rows[r])) {
            None => Place::Change,
            Some((ix, DiffRow::Line { old_no, new_no, .. })) => {
                let Some(file) = c.row_file[ix] else { return };
                let path = c.file_list[file].path.to_string();
                let anchor = InlineAnchor::line(path, *new_no, if new_no.is_none() { *old_no } else { None });
                match for_host(c, ix..=ix, anchor) {
                    Ok((anchor, head)) => Place::Lines { anchor, head },
                    Err(why) => {
                        self.answer(why);
                        crate::frames::notify(cx);
                        return;
                    }
                }
            }
            Some((ix, DiffRow::Comment { .. } | DiffRow::Resolved { .. })) => {
                let id = c.comment_at(ix);
                let Some(target) =
                    c.source.as_ref().and_then(|s| s.comments.iter().find(|x| Some(x.id) == id))
                else {
                    return;
                };
                if target.pending {
                    return self.edit_comment(ix, window, cx);
                }
                if Stage::of(target.id) != Stage::Host {
                    self.answer("that comment is still on its way to the host");
                    crate::frames::notify(cx);
                    return;
                }
                Place::Reply { parent: target.id, anchor: target.inline.clone() }
            }
            Some(_) => return,
        };
        self.open_at(on, window, cx);
    }

    pub(super) fn pending_batch(&self) -> Option<(pending::Library, Scope, u64)> {
        let lib = self.detail_session()?.pending().ok()?;
        let Some(Load::Ready(c)) = self.reading.detail() else { return None };
        let id = c.pr.as_ref()?.id;
        Some((lib, Scope::PullRequest(id), id))
    }

    pub(super) fn read_names(&self, body: &str) -> String {
        let repo = self.reading.detail_repo().unwrap_or_default();
        murdock_core::forge::with_names(body, self.members_of(repo))
    }

    pub(super) fn reviewing(&self) -> bool {
        match self.reading.detail() {
            Some(Load::Ready(c)) => self.held_back(c) > 0 || c.review_summary(),
            _ => false,
        }
    }

    pub(super) fn add_to_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = self.composer.as_ref().filter(|c| !c.blank) else { return };
        let ComposerKind::Comment { anchor, head, parent } = composer.kind.clone() else { return };
        let body = composer.to_send(cx);
        tracing::info!(target: "murdock::ui", "add to review");
        let written = self.sends_composer(cx);
        let why = "Couldn’t add to review. Your draft is here.";
        self.edit_pending(why, written, window, cx, move |batch| {
            batch.comments.push(NewComment { body, inline: anchor, parent, head });
            Ok("Added to review".into())
        });
    }

    fn sends_composer(&mut self, cx: &mut Context<Self>) -> Option<Composer> {
        let (key, written) = (self.reading.detail_key.clone()?, self.composer.take()?);
        self.draft_goes(&key, &written, None, cx);
        self.close_composer(cx);
        Some(written)
    }

    fn save_pending_edit(&mut self, id: u64, was: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(body) = self.composer.as_ref().map(|c| c.to_send(cx)) else { return };
        let written = self.sends_composer(cx);
        self.rewrite_pending(id, was, body, written, window, cx);
    }

    pub(super) fn rewrite_pending(
        &mut self,
        id: u64,
        was: String,
        body: String,
        written: Option<Composer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if body.is_empty() {
            return self.discard_pending(id, was, window, cx);
        }
        self.edit_pending("Couldn’t save. Your changes are here.", written, window, cx, move |batch| {
            let at = batch.find(id, &was).map_err(|e| e.to_string())?;
            batch.comments[at].body = body;
            Ok("Comment saved".into())
        });
    }

    pub(super) fn discard_pending(
        &mut self,
        id: u64,
        was: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.reading.detail_key.clone() else { return };
        let Some(from) = self.detail_session() else { return };
        let gone = Arc::new(Mutex::new(None));
        let took = gone.clone();
        self.edit_pending_then(
            "Couldn’t discard the comment",
            None,
            window,
            cx,
            move |batch| {
                let at = batch.find(id, &was).map_err(|e| e.to_string())?;
                *took.lock().unwrap() = Some((at, batch.comments.remove(at)));
                Ok(String::new())
            },
            move |this, _| {
                let Some((at, comment)) = gone.lock().unwrap().take() else { return };
                let act = ToastAct::Unhold { from, key, at, comment: Box::new(comment) };
                this.notice_with(Tone::Info, "Comment discarded.", Some(act));
            },
        );
    }

    pub(super) fn hold_again(
        &mut self,
        from: Arc<Session>,
        key: DetailKey,
        at: usize,
        comment: NewComment,
        cx: &mut Context<Self>,
    ) {
        let DetailKey::Pr { id, .. } = key else { return };
        cx.spawn(async move |this, cx| {
            let held = from.clone();
            let kept = cx.background_executor().off(move || {
                held.pending()?.edit(&Scope::PullRequest(id), |b| {
                    b.comments.insert(at.min(b.comments.len()), comment);
                    Ok(())
                })
            });
            let kept = kept.await;
            this.update(cx, |this, cx| match kept {
                Ok((_, batch)) => {
                    this.lay_pending(&from, &key, batch, cx);
                    this.answer("Comment back in the review");
                }
                Err(e) => this.fail_with("putting the comment back", &e),
            })
            .ok();
        })
        .detach();
    }

    fn rehang(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = self.composer.as_ref() else { return };
        let ComposerKind::Rehang { id, body: was, anchor, head } = composer.kind.clone() else { return };
        let body = composer.to_send(cx);
        let written = self.sends_composer(cx);
        self.edit_pending("Couldn’t save. Your changes are here.", written, window, cx, move |batch| {
            let at = batch.find(id, &was).map_err(|e| e.to_string())?;
            let held = &mut batch.comments[at];
            (held.body, held.inline, held.head) = (body, Some(anchor), head);
            Ok("The comment is on the new lines".into())
        });
    }

    fn edit_pending(
        &mut self,
        why: &'static str,
        written: Option<Composer>,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut pending::PendingComments) -> Result<String, String> + Send + 'static,
    ) {
        self.edit_pending_then(why, written, window, cx, edit, |_, _| {});
    }

    fn edit_pending_then(
        &mut self,
        why: &'static str,
        written: Option<Composer>,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut pending::PendingComments) -> Result<String, String> + Send + 'static,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let (Some((lib, scope, _)), Some(key), Some(from)) =
            (self.pending_batch(), self.reading.detail_key.clone(), self.detail_session())
        else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let done = cx
                .background_executor()
                .off(move || lib.edit(&scope, |batch| edit(batch).map_err(anyhow::Error::msg)))
                .await;
            this.update_in(cx, |this, window, cx| {
                match done {
                    Ok((said, batch)) => {
                        if !said.is_empty() {
                            this.note(said);
                        }
                        if let Some(written) = &written {
                            this.draft_went(&key, written, cx);
                        }
                        this.lay_pending(&from, &key, batch, cx);
                        then(this, cx);
                    }
                    Err(e) if written.is_some() => this.hand_back(&key, written, why, &e, window, cx),
                    Err(e) => this.fail(format!("{why}: {e:#}")),
                }
                crate::frames::notify(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn lay_pending(
        &mut self,
        from: &Arc<Session>,
        key: &DetailKey,
        batch: pending::PendingComments,
        cx: &mut Context<Self>,
    ) {
        if self.still(key, from) {
            if let DetailKey::Pr { repo, id } = *key {
                match batch.comments.len() {
                    0 => self.home.unsent.remove(&(repo, id)),
                    n => self.home.unsent.insert((repo, id), n),
                };
                self.home.unsent_laid.insert(repo, std::time::Instant::now());
            }
            self.lay_on(key, cx, move |c| c.set_pending(batch));
            self.read_comment_pictures(key, cx);
        }
    }

    pub(super) fn save_description(&mut self, text: String, cx: &mut Context<Self>) {
        let (Some(key), Some(Load::Ready(c))) = (self.reading.detail_key.clone(), self.reading.detail())
        else {
            return;
        };
        if !self.pr_text_editable(c) {
            return;
        }
        self.save_pr_text(&key, PrField::Description, (text, None), false, cx);
    }

    /// Whether a new `field` of the page waits for the push of its commits (`review::words`).
    pub(super) fn text_waits_for_push(c: &Change, field: PrField) -> bool {
        let ahead = c.source.as_ref().and_then(|s| s.ahead.as_deref());
        let changed = c.words.as_ref().and_then(|w| w.of(field)).is_some_and(|w| w.changed);
        c.pr.as_ref().is_some_and(|p| words::waits_for(p, ahead) || (changed && p.state == PrState::Open))
    }

    pub(super) fn toggle_task(&mut self, nth: usize, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        match crate::markdown::toggle_task(&written_description(c), nth) {
            Some(text) => self.save_description(text, cx),
            None => self.answer("that task is not in the description as written; open it to edit"),
        }
        crate::frames::notify(cx);
    }

    pub(super) fn pr_text_editable(&self, c: &Change) -> bool {
        let rules =
            |pr: u64| self.rules_held(self.reading.detail_repo()?, pr)?.answer.as_ref()?.rules.as_ref();
        c.local.is_some() || c.pr.as_ref().is_some_and(|p| words::editable(p, rules(p.id)))
    }

    pub(super) fn open_pr_edit(&mut self, field: PrField, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(key), Some(Load::Ready(c))) = (self.reading.detail_key.clone(), self.reading.detail())
        else {
            return;
        };
        if !self.pr_text_editable(c) {
            return;
        }
        if self.editing.pr_edit.as_ref().is_some_and(|e| e.key == key && e.field == field) {
            return;
        }
        tracing::info!(target: "murdock::ui", "edit {} of {}", field.label(), key.target());
        let saved = match field {
            PrField::Title => c.title().to_string(),
            PrField::Description => written_description(c),
        };
        let text = self.editing.take_waiting(&key, field);
        let current = text.clone().unwrap_or_else(|| saved.clone());
        let (first, after) = match field {
            PrField::Title => (current.clone(), Vec::new()),
            PrField::Description => crate::markdown::split_pictures(&current),
        };
        let input = cx.new(|cx| {
            let mut input = TextField::new(
                match field {
                    PrField::Title => "Title",
                    PrField::Description => "Describe the change…",
                },
                cx,
            );
            if field == PrField::Title {
                input = input.submit_on_enter();
            }
            input = input.bare();
            input.set_text(&first, cx);
            input
        });
        let handle = input.read(cx).focus_handle.clone();
        let mut events = Self::edit_field_events(&input, window, cx);
        let mut pictures = Vec::new();
        for (picture, text) in after {
            let f = Self::edit_part(&text, cx);
            events.extend(Self::edit_field_events(&f, window, cx));
            let p = EditPicture::new(picture, f, cx);
            events.extend(Self::edit_field_events(&p.caption, window, cx));
            pictures.push(p);
        }
        let kind = match c.pr {
            Some(_) => self.detail_session().map(|s| s.forge.kind()),
            None => None,
        };
        let style = murdock_core::artifact_files::caption::Style::of(
            kind.unwrap_or(murdock_core::forge::ProviderKind::Local),
        );
        // Out, not blur: the keyboard sits in gpui-base's field inside this handle, so the handle
        // itself is never the one that loses it.
        if field == PrField::Title {
            events.push(cx.on_focus_out(&handle, window, |this, _, _, cx| this.leave_title(cx)));
        }
        self.code.selection = None;
        window.focus(&handle, cx);
        let mut edit = PrEdit {
            key,
            field,
            input,
            pictures,
            style,
            focused: 0,
            start: String::new(),
            read: pr_text(c, field),
            asking: false,
            unsaved: text.is_some(),
            _events: events,
        };
        edit.start = match text {
            Some(_) => saved,
            None => edit.text(cx),
        };
        self.editing.pr_edit = Some(edit);
        self.editing.media_note = None;
        crate::frames::notify(cx);
    }

    pub(super) fn drop_moved_pr_edit(&mut self, cx: &mut Context<Self>) {
        let moved =
            self.editing.pr_edit.as_ref().is_some_and(|e| self.reading.detail_key.as_ref() != Some(&e.key));
        if !moved {
            return;
        }
        let Some(edit) = self.editing.pr_edit.take() else { return };
        let text = edit.text(cx);
        if text.trim() == edit.start.trim() {
            return;
        }
        tracing::info!(target: "murdock::ui", "edit of {} {} discarded on leaving it", edit.field.label(), edit.key.target());
        let what = format!("Changes to the {} discarded", edit.field.label());
        let act = ToastAct::RestoreEdit { key: edit.key, field: edit.field, text };
        self.warn(what, Some(act));
    }

    fn edit_part(text: &str, cx: &mut Context<Self>) -> Entity<TextField> {
        cx.new(|cx| {
            let mut f = TextField::new("", cx).bare();
            f.set_text(text, cx);
            f
        })
    }

    fn edit_field_events(
        field: &Entity<TextField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let handle = field.read(cx).focus_handle.clone();
        let me = field.clone();
        let sub = cx.subscribe_in(field, window, |this, emitter, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => this.save_pr_edit(window, cx),
            InputEvent::Cancel => this.escape_pr_edit(window, cx),
            InputEvent::Changed => {
                if let Some(edit) = this.editing.pr_edit.as_mut() {
                    edit.focused = (0..=edit.pictures.len())
                        .find(|i| edit.field(*i) == Some(emitter))
                        .unwrap_or(edit.focused);
                    if edit.asking {
                        edit.asking = false;
                        crate::frames::notify(cx);
                    }
                }
            }
            InputEvent::Complete(_) => {}
        });
        let focus = cx.on_focus_in(&handle, window, move |this, _, _| {
            if let Some(edit) = this.editing.pr_edit.as_mut()
                && let Some(i) = (0..=edit.pictures.len()).find(|i| edit.field(*i) == Some(&me))
            {
                edit.focused = i;
            }
        });
        vec![sub, focus]
    }

    pub(super) fn escape_pr_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.editing.pr_edit else { return };
        let typed = edit.text(cx);
        match typed.trim() == edit.start.trim() {
            true => self.close_pr_edit(window, cx),
            false if edit.field == PrField::Description => {
                let asked = edit.asking;
                if asked {
                    self.close_pr_edit(window, cx);
                } else if let Some(edit) = self.editing.pr_edit.as_mut() {
                    edit.asking = true;
                    crate::frames::notify(cx);
                }
            }
            false => {
                let act = ToastAct::RestoreEdit { key: edit.key.clone(), field: edit.field, text: typed };
                self.close_pr_edit(window, cx);
                self.warn("Changes to the title discarded", Some(act));
            }
        }
    }

    /// Leaving the title's field sends nothing: with nothing typed it closes, else it stays open.
    fn leave_title(&mut self, cx: &mut Context<Self>) {
        let same =
            |e: &mut PrEdit| e.field == PrField::Title && !e.unsaved && e.text(cx).trim() == e.start.trim();
        if self.editing.pr_edit.take_if(same).is_some() {
            crate::frames::notify(cx);
        }
    }

    pub(super) fn close_pr_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing.media_note = None;
        if self.editing.pr_edit.take().is_some() {
            self.leave_field(window, cx);
            crate::frames::notify(cx);
        }
    }

    pub(super) fn save_pr_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_pr_edit_as(false, window, cx);
    }

    /// `now`: it does not wait for the push.
    pub(super) fn save_pr_edit_as(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Where its page cannot be saved to now it stays open, and one whose page was left is taken by
        // `drop_moved_pr_edit`, which offers it again.
        let Some(edit) = self.editing.pr_edit.take_if(|e| {
            self.reading.detail_key.as_ref() == Some(&e.key)
                && matches!(self.reading.detail(), Some(Load::Ready(_)))
        }) else {
            return;
        };
        self.editing.media_note = None;
        self.leave_field(window, cx);
        crate::frames::notify(cx);
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let text = edit.text(cx).trim().to_string();
        let wrote = text != pr_text(c, edit.field) && text != edit.start.trim();
        if wrote || (now && c.words.as_ref().is_some_and(|w| w.of(edit.field).is_some())) {
            self.save_pr_text(&edit.key, edit.field, (text, Some(edit.read)), now, cx);
        }
    }

    /// Writes the title or the description of the page in front, which is that of `key`. `on`: the text it was
    /// written on, where that is not what the page has now.
    fn save_pr_text(
        &mut self,
        key: &DetailKey,
        field: PrField,
        (text, on): (String, Option<String>),
        now: bool,
        cx: &mut Context<Self>,
    ) {
        let (Some(Load::Ready(c)), Some(session), Some(repo)) =
            (self.reading.detail(), self.detail_session(), self.reading.detail_repo())
        else {
            return;
        };
        let current = pr_text(c, field);
        let read = self.editing.may_stand(key, field, on.unwrap_or_else(|| current.clone()));
        let mut spec = OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "pr-text",
            target: key.target(),
            label: saving(key, field),
            kind: c.pr.as_ref().map_or(OpKind::Act, |p| OpKind::Host(p.id)),
            repo,
            branch: None,
        };
        let (host, page) = (c.pr.as_ref().map(|p| p.id), key.clone());
        let local = c.local.as_ref().map(|l| (l.branch.clone(), l.parent.clone().unwrap_or_default()));
        let waits = !now && Self::text_waits_for_push(c, field);
        let typed = self.text_is_saved(key, field, &text, waits);
        let ticket = match (field, host) {
            (PrField::Title, Some(id)) if !waits => {
                Some(self.edit_pr(repo, id, super::guess::PrEdit::Title(text.clone())))
            }
            _ => None,
        };
        spec.guesses.push(typed);
        spec.guesses.extend(ticket.as_ref().map(|t| t.guess()));
        self.run_op(
            spec,
            move || match (host, local) {
                (Some(id), _) => write_text(&page.git(&session)?, &session, id, (field, &text), &read, now),
                (None, Some(local)) => write_local(&session, local, (field, &text), &current),
                (None, None) => anyhow::bail!("nothing to write the {} to", field.label()),
            },
            move |this, result, cx| match result {
                Ok(msg) => {
                    if let Some(t) = ticket {
                        this.settle_pr(t, true);
                    }
                    this.text_went(typed);
                    this.note(msg);
                    this.reload_detail(cx);
                    this.after_write(repo, host.is_some(), cx);
                }
                Err(e) => {
                    if let Some(t) = ticket {
                        this.settle_pr(t, false);
                    }
                    this.text_stayed(typed, &e, cx);
                    // The page was read before the one it was not written on.
                    if e.is::<WrittenSince>() {
                        this.reload_detail(cx);
                    }
                }
            },
            cx,
        );
    }

    pub(super) fn delete_picture(&mut self, n: usize, cx: &mut Context<Self>) {
        self.editing.picked_picture = None;
        self.edit_description_chunks(n, |raw, from| Some(crate::markdown::drop_chunk(raw, from)), cx);
    }

    pub(super) fn delete_picked_picture(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((key, n)) = self.editing.picked_picture.take() else { return false };
        if self.reading.detail_key.as_ref() != Some(&key) {
            return false;
        }
        self.edit_description_chunks(n, |raw, from| Some(crate::markdown::drop_chunk(raw, from)), cx);
        true
    }

    pub(super) fn move_picture(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let target = self.reading.description_chunk(to);
        self.editing.picked_picture = None;
        self.edit_description_chunks(
            from,
            move |raw, from| Some(crate::markdown::move_chunk(raw, from, target?)),
            cx,
        );
    }

    fn edit_description_chunks(
        &mut self,
        n: usize,
        edit: impl FnOnce(&str, usize) -> Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let raw = written_description(c).trim().to_string();
        let changed =
            self.reading.description_chunk(n).and_then(|from| edit(&raw, from)).filter(|t| *t != raw);
        match changed {
            Some(text) => self.save_description(text, cx),
            None => {
                self.answer(
                    "this description's layout could not be changed here; edit its text instead".to_string(),
                );
                crate::frames::notify(cx);
            }
        }
    }

    pub(super) fn paste_picture(&mut self, cx: &mut Context<Self>) -> bool {
        let copied = cx.read_from_clipboard();
        let Some(image) = copied.and_then(super::pasted::picture_in) else { return false };
        let path = match pasted_file(&image) {
            Ok(path) => path,
            Err(e) => {
                self.fail(format!("pasting the picture failed: {e:#}"));
                crate::frames::notify(cx);
                return true;
            }
        };
        tracing::info!(target: "murdock::ui", "picture pasted into the description ({} bytes)", image.bytes.len());
        self.drop_pictures(vec![path], cx);
        true
    }

    pub(super) fn drop_pictures(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.drop_pictures_at(paths, None, cx)
    }

    /// While something is dragged over the description's editor, the caret goes where it would
    /// land under the pointer, in the part of the text there.
    pub(super) fn aim_drop(
        &mut self,
        at: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.editing.pr_edit.as_mut().filter(|e| e.field == PrField::Description) else {
            return;
        };
        let hit = (0..=edit.pictures.len()).find_map(|i| {
            let field = edit.field(i)?;
            let f = field.read(cx);
            let off = f.offset_at(at, cx)?;
            Some((i, field.clone(), crate::markdown::caret_at(&f.text(cx), off)))
        });
        let Some((i, field, off)) = hit else { return };
        edit.focused = i;
        let handle = field.read(cx).focus_handle.clone();
        if field.read(cx).selected(cx) != (off..off) {
            field.update(cx, |f, cx| f.select(off..off, cx));
        }
        if !handle.is_focused(window) {
            window.focus(&handle, cx);
        }
    }

    /// Where the caret is in the description's editor, and what has the keyboard.
    pub(super) fn caret(&self, window: &Window, cx: &App) -> Caret {
        let edit = self.editing.pr_edit.as_ref();
        let at = edit.and_then(|e| Some((e.focused, e.field(e.focused)?.read(cx).selected(cx))));
        Caret { at, keyboard: window.focused(cx) }
    }

    pub(super) fn put_caret(&mut self, back: Caret, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((part, selected)) = back.at
            && let Some(edit) = self.editing.pr_edit.as_mut()
            && let Some(field) = edit.field(part).cloned()
        {
            edit.focused = part;
            field.update(cx, |f, cx| f.select(selected, cx));
        }
        if let Some(had) = back.keyboard {
            window.focus(&had, cx);
        }
    }

    /// `land`: in the description as read, the block the drop goes before.
    pub(super) fn drop_pictures_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        land: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        use murdock_core::review::kept_files;
        let editing = self.editing.pr_edit.as_ref().is_some_and(|e| e.field == PrField::Description);
        let chunk = land.filter(|_| !editing).and_then(|n| self.reading.description_chunk(n));
        if land.is_some() && !editing && chunk.is_none() {
            self.answer("this description's layout could not be changed here; edit its text instead");
            crate::frames::notify(cx);
            return;
        }
        let (Some(key), Some(Load::Ready(c)), Some(session), Some(repo)) = (
            self.reading.detail_key.clone(),
            self.reading.detail(),
            self.detail_session(),
            self.reading.detail_repo(),
        ) else {
            return;
        };
        if !self.pr_text_editable(c) {
            return;
        }
        let pictures: Vec<std::path::PathBuf> =
            paths.into_iter().filter(|p| kept_files::description_media(p).is_ok()).collect();
        if pictures.is_empty() {
            self.answer(
                "only pictures (png, jpg, gif, webp) and recordings (mp4, webm, mov) go in a description"
                    .to_string(),
            );
            crate::frames::notify(cx);
            return;
        }
        let host = c.pr.as_ref().map(|p| p.id);
        // A host that takes no upload from here: the file is kept as the change's artifact, to go
        // up once it can, and the editor says so rather than putting in a line that shows nothing.
        let nowhere = || Goes::Nowhere(Why::NoPlace);
        let goes = host.map(|_| c.source.as_ref().map_or_else(nowhere, |s| s.files_go.clone()));
        let why = goes.and_then(|goes| goes.why_not().cloned());
        let refused = why.is_some();
        let raw = written_description(c).trim().to_string();
        let Some(branch) =
            c.pr.as_ref()
                .map(|p| p.source_branch.clone())
                .or_else(|| c.local.as_ref().map(|l| l.branch.clone()))
        else {
            return;
        };
        let local = c.local.as_ref().map(|l| (l.branch.clone(), l.parent.clone().unwrap_or_default()));
        // In the read page, before the block under the pointer, or after the last one.
        let at = chunk.unwrap_or(usize::MAX);
        let target = key.target();
        let spec = OpSpec {
            guesses: Vec::new(),
            also: Vec::new(),
            flow: "picture-drop",
            target: target.clone(),
            label: format!("adding {} picture{} to {target}", pictures.len(), plural(pictures.len())),
            kind: host.map_or(OpKind::Act, OpKind::Host),
            repo,
            branch: None,
        };
        let sent = pictures.clone();
        let note_key = key.clone();
        // A drop only files the dropped files as the branch's artifacts and puts their stored lines
        // in; they go up with the text, through the one way a description is written.
        self.run_op(
            spec,
            move || {
                let git = session.git()?;
                let mut lines = Vec::new();
                for p in &pictures {
                    match refused {
                        true => kept_files::add(git, &branch, p, None, false).map(|_| ())?,
                        false => lines.push(kept_files::attach_local(git, &branch, p, None)?.1),
                    }
                }
                if refused || editing {
                    return Ok((lines, None));
                }
                let put = |was: &str| crate::markdown::put_chunks(was, at, &lines);
                let field = PrField::Description;
                let said = match (host, local) {
                    (Some(id), _) => {
                        let pr = session.forge.get_pr(id)?;
                        let unsent = words::unsent(git, session.forge.as_ref(), &pr)?;
                        let was =
                            unsent.as_ref().map_or_else(|| pr.written(), |u| u.stands(&pr, field)).trim();
                        write_text(git, &session, id, (field, &put(was)), &[was.to_string()], false)?
                    }
                    (None, Some(local)) => write_local(&session, local, (field, &put(&raw)), &raw)?,
                    (None, None) => anyhow::bail!("nothing to write the description to"),
                };
                Ok((lines, Some(said)))
            },
            move |this, result, cx| {
                if let (Some(why), Ok(_)) = (&why, &result) {
                    let names: Vec<String> = sent
                        .iter()
                        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                        .collect();
                    match editing {
                        true => this.editing.media_note = Some((note_key, refused_note(why, &names))),
                        false => this.answer(refused_note(why, &names)),
                    }
                    crate::frames::notify(cx);
                    return;
                }
                match result {
                    Ok((lines, None)) => {
                        this.editing.edit_inserts.extend(lines.iter().cloned());
                        this.answer(format!(
                            "{} file{} put in, to go up when you save{}",
                            lines.len(),
                            plural(lines.len()),
                            if host.is_some() { "" } else { ", and to the host when it is pushed" }
                        ));
                        crate::frames::notify(cx);
                    }
                    Ok((_, Some(said))) => {
                        this.note(said);
                        this.reload_detail(cx);
                        this.after_write(repo, host.is_some(), cx);
                        crate::frames::notify(cx);
                    }
                    Err(e) => {
                        this.fail_with("adding pictures", &e);
                        this.reload_detail(cx);
                        crate::frames::notify(cx);
                    }
                }
            },
            cx,
        );
    }

    pub(super) fn new_composer(
        &mut self,
        text: &str,
        kind: ComposerKind,
        placeholder: &'static str,
        dress: impl FnOnce(TextField) -> TextField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Composer> {
        let from = self.detail_session()?;
        let over = text.to_string();
        let (text, pictures) = super::pasted::shorten(text);
        let text = &text;
        let input = cx.new(|cx| {
            let mut input = dress(TextField::new(placeholder, cx));
            input.set_text(text, cx);
            input
        });
        let events = cx.subscribe_in(&input, window, |this, field, ev: &InputEvent, window, cx| match ev {
            // In the sheet the key is its button's.
            InputEvent::Submit if this.in_sheet(field) => {}
            InputEvent::Submit => this.submit_composer(window, cx),
            InputEvent::Cancel if this.in_sheet(field) => this.escape_review(window, cx),
            InputEvent::Cancel => this.fold_composer(cx),
            InputEvent::Changed => {
                this.composer_typed(field, cx);
                let blank = field.read(cx).text(cx).trim().is_empty();
                if let Some(c) = this.writer_mut(field) {
                    let was = std::mem::replace(&mut c.blank, blank);
                    if c.count_pictures(cx) | c.note.take().is_some() || was != blank {
                        crate::frames::notify(cx);
                    }
                }
                match this.in_sheet(field) {
                    true => this.keep_summary(super::review::SETTLED, cx),
                    false => {
                        if let Some(open) = &mut this.composer {
                            open.follow = true;
                        }
                        this.keep_draft_soon(cx);
                    }
                }
            }
            InputEvent::Complete(key) => this.mention_key(field, *key, cx),
        });
        let mut mentioning = Mentioning::default();
        if let Some(repo) = self.reading.detail_repo() {
            mentioning.keep(murdock_core::forge::named_in(text, self.members_of(repo)));
        }
        Some(Composer {
            from,
            input,
            opened_on: text.clone(),
            over,
            blank: text.trim().is_empty(),
            pictured: pictures.len(),
            pictures,
            note: None,
            kind,
            mentioning,
            reviewing: self.reviewing(),
            told: None,
            known: None,
            draft: murdock_core::review::drafts::new_id(),
            keeping: None,
            rows: super::writing::FIRST_ROWS,
            follow: true,
            slot: None,
            stood: Default::default(),
            preview: false,
            _events: events,
        })
    }

    pub(super) fn writers(&mut self) -> impl Iterator<Item = &mut Composer> {
        let sheet = self.sheet.as_mut().map(|s| [s.edit.as_mut(), Some(&mut s.summary)]);
        sheet.into_iter().flatten().flatten().chain(self.composer.as_mut())
    }

    pub(super) fn writer_mut(&mut self, field: &Entity<TextField>) -> Option<&mut Composer> {
        self.writers().find(|c| &c.input == field)
    }

    pub(super) fn submit_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.composer.as_ref().map(|c| c.kind.clone()) {
            Some(ComposerKind::Comment { .. })
                if self.reviewing() || self.composer.as_ref().is_some_and(|c| c.reviewing) =>
            {
                self.add_to_review(window, cx)
            }
            Some(ComposerKind::Comment { .. }) => self.post_comment(window, cx),
            Some(ComposerKind::PendingEdit { id, body }) => self.save_pending_edit(id, body, window, cx),
            Some(ComposerKind::Edit { comment }) => self.save_comment_edit(comment, window, cx),
            Some(ComposerKind::Rehang { .. }) => self.rehang(window, cx),
            Some(ComposerKind::Summary) | None => {}
        }
    }

    pub(super) fn toggle_resolved(&mut self, row: usize, cx: &mut Context<Self>) {
        let (Some(session), Some(repo), Some(Load::Ready(c))) =
            (self.detail_session(), self.reading.detail_repo(), self.reading.detail())
        else {
            return;
        };
        let (Some(id), Some(comment)) = (c.pr.as_ref().map(|p| p.id), c.comment_at(row)) else { return };
        let was = c.source.as_ref().is_some_and(|s| s.comments.iter().any(|x| x.id == comment && x.resolved));
        let spec = OpSpec::on_pr(
            repo,
            id,
            "comment-resolve",
            if was { "reopening the thread" } else { "resolving the thread" },
        );
        if let Some((c, _)) = self.reading.front_mut() {
            c.fold_thread(comment);
        }
        self.lay_comments_now(cx, move |all| set_resolved(all, comment, !was));
        self.run_op(
            spec,
            move || session.forge.resolve_comment(id, comment, !was),
            move |this, result, cx| match result {
                Ok(()) => {
                    this.note(if was { "thread reopened" } else { "thread resolved" });
                    this.reread_comments(cx);
                }
                Err(e) => {
                    this.lay_comments_now(cx, move |all| set_resolved(all, comment, was));
                    this.fail_with(if was { "Couldn’t reopen." } else { "Couldn’t resolve." }, &e);
                    crate::frames::notify(cx);
                }
            },
            cx,
        );
    }

    pub(super) fn own_row(&mut self, row: usize, act: RowAct, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        match (c.rows.get(row), act) {
            (_, RowAct::More) => {
                let column = match c.row_file.get(row) {
                    Some(Some(_)) => crate::select::column::code_of(&c.row_file, row),
                    _ => crate::select::column::PAGE,
                };
                let items = self.menu_items(super::MenuFor::Row(column, row));
                self.raise_menu(crate::popup::pressed(window), items, window, cx);
            }
            (_, act @ (RowAct::Copy | RowAct::CopyThread)) => {
                if let Some(id) = c.comment_at(row) {
                    self.copy_comment(id, act == RowAct::CopyThread, cx);
                }
            }
            (Some(DiffRow::Line { text, .. }), RowAct::CopyLine) => {
                let whole = text.whole().to_string();
                self.copy_text("the line", whole, cx);
            }
            (Some(DiffRow::Line { new_no, .. }), RowAct::OpenLine) => {
                let (path, line) = (c.file_at(row).map(|f| f.path.to_string()), *new_no);
                if let Some(path) = path {
                    self.open_in_editor(&path, line, None, cx);
                }
            }
            (_, RowAct::CopyLine | RowAct::OpenLine) => {}
            (Some(DiffRow::Resolved { ids, open, .. }), RowAct::Unfold) => {
                let (Some(&root), show) = (ids.first(), !*open) else { return };
                self.show_thread(root, show, cx);
            }
            (_, RowAct::Unfold) => {}
            (Some(line), act @ (RowAct::Picture | RowAct::PictureMenu)) => {
                let Some(url) = line.picture().cloned() else { return };
                let head = |row: &usize| matches!(c.rows[*row], DiffRow::Comment { .. });
                let of = (0..row).rev().find(head).and_then(|head| c.comment_at(head));
                if act == RowAct::Picture {
                    self.view_picture(&url, of, cx);
                } else if let Some(path) = murdock_core::artifact_files::cached(&url) {
                    // by hand: the pointer has just pressed the picture.
                    self.picture_menu(path, window.mouse_position(), window, cx);
                }
            }
            (None, RowAct::Picture | RowAct::PictureMenu) => {}
            (Some(&DiffRow::Draft { ix, .. }), RowAct::Drop) => self.discard_draft(ix, cx),
            (Some(&DiffRow::Draft { ix, .. }), RowAct::Edit) => self.resume_draft(ix, window, cx),
            (Some(&DiffRow::Comment { id, pending: true, .. }), RowAct::Drop) => {
                let body = c.source.as_ref().and_then(|s| s.comments.iter().find(|x| x.id == id));
                if let Some(body) = body.map(|x| x.body.clone()) {
                    self.discard_pending(id, body, window, cx);
                }
            }
            (_, RowAct::Drop) => self.delete_comment(row, cx),
            (_, RowAct::Edit) => self.edit_comment(row, window, cx),
        }
    }

    pub(super) fn show_thread(&mut self, root: u64, show: bool, cx: &mut Context<Self>) {
        if self.lay_front(|c| c.unfold(root, show)) {
            crate::frames::notify(cx);
        }
    }

    pub(super) fn name_people(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.reading.detail_repo() else { return };
        let wants = matches!(self.reading.detail(), Some(Load::Ready(c)) if c.wants_people());
        if !names_people(wants, self.members.get(&repo)) {
            return;
        }
        self.ensure_members(repo, cx);
        let all = self.members_of(repo).to_vec();
        self.lay_front(|c| c.set_people(&all));
    }

    pub(super) fn edit_comment(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(DiffRow::Comment { id, .. }) = c.rows.get(row) else { return };
        let Some(target) = c.source.as_ref().and_then(|s| s.comments.iter().find(|x| x.id == *id)) else {
            return;
        };
        if target.pending {
            if self.reading.detail_key.as_ref().is_some_and(|key| self.review_out(key).is_some()) {
                self.answer("That comment is being sent");
                return crate::frames::notify(cx);
            }
            let on = Place::Held { id: target.id, body: target.body.clone() };
            return self.open_at(on, window, cx);
        }
        if !target.author_is_me || Stage::of(target.id) != Stage::Host {
            return;
        }
        let on = Place::Edit { comment: target.id };
        self.open_at(on, window, cx);
    }

    fn save_comment_edit(&mut self, comment: u64, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some(repo), Some(key), Some(Load::Ready(c))) = (
            self.detail_session(),
            self.reading.detail_repo(),
            self.reading.detail_key.clone(),
            self.reading.detail(),
        ) else {
            return;
        };
        let Some(id) = c.pr.as_ref().map(|p| p.id) else { return };
        let all = self.members_of(repo).to_vec();
        if let Some(open) = &mut self.composer {
            let kept = murdock_core::forge::named_in(&open.opened_on, &all);
            open.mentioning.keep(kept);
        }
        let body = self.composer.as_ref().map(|c| c.to_send(cx)).unwrap_or_default();
        if body.is_empty() {
            return;
        }
        if !self.composer.as_ref().is_some_and(|c| c.written(cx)) {
            return self.fold_composer(cx);
        }
        let Some(before) = c
            .source
            .as_ref()
            .and_then(|s| s.comments.iter().find(|x| x.id == comment))
            .map(|x| x.body.clone())
        else {
            return;
        };
        let spec = OpSpec::on_pr(repo, id, "comment-edit", "saving the comment");
        let typed = self.composer.as_ref().map(|c| c.said(cx)).unwrap_or_default();
        let over = self.composer.as_ref().map(|c| c.over.clone()).unwrap_or_default();
        let mut written = self.sends_composer(cx);
        let waits = written.as_ref().map(|w| self.draft_waits(&key, w, None));
        self.lay_comments_on(&key, cx, move |all| set_body(all, comment, typed));
        let from = session.clone();
        self.run_op_in(
            spec,
            move || session.rewrite(id, comment, &over, &body),
            move |this, result, window, cx| {
                drop(waits);
                match result {
                    Ok(saved) => {
                        this.note("comment saved");
                        if let Some(written) = &written {
                            this.draft_went(&key, written, cx);
                        }
                        if !this.still(&key, &from) {
                            return;
                        }
                        this.lay_comments_on(&key, cx, move |all| {
                            if let Some(c) = all.iter_mut().find(|c| c.id == saved.id) {
                                *c = saved;
                            }
                        });
                        this.reread_comments_of(&key, cx);
                    }
                    Err(e) => {
                        // The box says what it says now, so the next save may go over that.
                        let since = e.downcast_ref::<words::CommentChanged>().map(|c| c.now.clone());
                        let newer = since.is_some();
                        if let (Some(written), Some(now)) = (&mut written, &since) {
                            written.over = now.clone();
                        }
                        if this.still(&key, &from) {
                            let before = since.unwrap_or(before);
                            this.lay_comments_on(&key, cx, move |all| set_body(all, comment, before));
                        }
                        let says = match newer {
                            true => "Changed on the host. Yours is here, and saving it again replaces that.",
                            false => "Couldn’t save. Your changes are here.",
                        };
                        this.hand_back(&key, written, says, &e, window, cx);
                        crate::frames::notify(cx);
                    }
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn delete_comment(&mut self, row: usize, cx: &mut Context<Self>) {
        let (Some(key), Some(Load::Ready(c))) = (self.reading.detail_key.clone(), self.reading.detail())
        else {
            return;
        };
        let Some(DiffRow::Comment { id: comment, mine: true, .. }) = c.rows.get(row) else { return };
        let comment = *comment;
        if self.keep_comment(&key, comment, cx) {
            return;
        }
        let (then, wait) = (key.clone(), cx.background_executor().timer(notice::TAKES_BACK));
        let asking = cx.spawn(async move |this, cx| {
            wait.await;
            this.update(cx, |this, cx| {
                if this.deleting.iter().any(|d| d.key == then && d.comment == comment) {
                    this.delete_on_host(then, comment, cx);
                }
            })
            .ok();
        });
        self.deleting.push(Deleting { key: key.clone(), comment, asking });
        let undo = ToastAct::KeepComment { key, comment };
        self.notice_with(Tone::Info, "Comment deleted.", Some(undo));
        crate::frames::notify(cx);
    }

    pub(super) fn keep_comment(&mut self, key: &DetailKey, comment: u64, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.deleting.iter().position(|d| &d.key == key && d.comment == comment) else {
            return false;
        };
        self.deleting.remove(at);
        crate::frames::notify(cx);
        true
    }

    pub(super) fn mark_deleting(&mut self) {
        let key = self.reading.detail_key.as_ref();
        let ids = self.deleting.iter().filter(|d| Some(&d.key) == key).map(|d| d.comment).collect();
        self.lay_front(|c| c.set_removing(ids));
    }

    /// The first row of the box that is written in, of the page in front.
    pub(super) fn room_written(&self) -> Option<usize> {
        self.composer.as_ref()?;
        let Load::Ready(c) = self.reading.detail()? else { return None };
        c.room()
    }

    /// Lays the rows of the page in front anew, and leaves what is on the screen there.
    pub(super) fn lay_front(&mut self, lay: impl FnOnce(&mut Change) -> bool) -> bool {
        let threads = self.reading.threads_stood();
        let room = self.room_written();
        let Some((c, view)) = self.reading.front_mut() else { return false };
        let before = c.rows.clone();
        let laid = lay(c);
        if laid {
            view.rows_laid(c, &before, room);
            self.rows_moved(&before);
            self.threads_stay(threads);
        }
        laid
    }

    pub(super) fn delete_on_host(&mut self, key: DetailKey, comment: u64, cx: &mut Context<Self>) {
        if let Some(at) = self.deleting.iter().position(|d| d.key == key && d.comment == comment) {
            self.deleting.remove(at).asking.detach();
        }
        self.notices.deleted(&key, comment);
        let DetailKey::Pr { repo, id } = key else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let spec = OpSpec::on_pr(repo, id, "comment-delete", "deleting the comment");
        let gone = move |gone: bool| {
            move |all: &mut Vec<murdock_core::forge::Comment>| {
                if let Some(c) = all.iter_mut().find(|c| c.id == comment) {
                    c.deleted = gone;
                }
            }
        };
        self.lay_comments_on(&key, cx, gone(true));
        self.run_op(
            spec,
            move || session.forge.delete_comment(id, comment),
            move |this, result, cx| {
                if let Err(e) = result {
                    this.lay_comments_on(&key, cx, gone(false));
                    this.fail_with("deleting the comment", &e);
                }
                this.reread_comments_of(&key, cx);
            },
            cx,
        );
    }

    pub(super) fn close_composer(&mut self, cx: &mut Context<Self>) {
        self.composer = None;
        crate::frames::notify(cx);
    }

    pub(super) fn post_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some(repo), Some(key), Some(composer)) = (
            self.detail_session(),
            self.reading.detail_repo(),
            self.reading.detail_key.clone(),
            self.composer.as_ref(),
        ) else {
            return;
        };
        let Some(Load::Ready(c)) = self.reading.detail() else { return };
        let Some(id) = c.pr.as_ref().map(|p| p.id) else { return };
        let body = composer.to_send(cx);
        if body.is_empty() {
            return;
        }
        let ComposerKind::Comment { anchor, head, parent } = composer.kind.clone() else { return };
        // The host numbers lines by the head it last said it has. While that moves (a push on its
        // way, or one the page has not read yet), a line comment waits for the page's next read.
        let hold = anchor.is_some()
            && (c.here.moved()
                || c.opening
                || c.branch().is_some_and(|b| self.cards.guesses.pushing(repo, b)));
        let moved = c.here.moved() || c.opening;
        let spec = OpSpec::on_pr(
            repo,
            id,
            super::runner::COMMENT,
            if parent.is_some() { "posting reply" } else { "posting comment" },
        );
        let new = NewComment { body, inline: anchor.clone(), parent, head };
        let known = composer.known.clone();
        let temp = next_sending();
        let shown = c.sending(temp, composer.said(cx), anchor, parent);
        let mine = c.source.as_ref().map_or(&[][..], |s| &s.comments).iter();
        let there = mine.filter(|x| x.author_is_me && !x.pending && Stage::of(x.id) == Stage::Host);
        let there: Vec<u64> = there.map(|x| x.id).collect();
        let others = known.clone().unwrap_or(there);
        let written = self.composer.take();
        if let Some(written) = &written {
            self.draft_goes(&key, written, Some(others.clone()), cx);
        }
        let host = session.forge.kind();
        let sent = Sent { key: key.clone(), shown: shown.clone(), new: new.clone(), others, host };
        self.running.sending.insert(temp, sent);
        let waits = written.as_ref().map(|w| self.draft_waits(&key, w, Some(temp)));
        self.lay_on(&key, cx, |c| {
            // A resolved thread that was open to be answered stays open with the answer in it.
            let root = parent.and_then(|p| c.thread_of(p).first().filter(|r| r.resolved).map(|r| r.id));
            root.is_some_and(|root| c.unfold(root, true)) | c.lay_comments(|all| put_comment(all, shown))
        });
        let (from, forge) = (session.clone(), session.forge.clone());
        let held_for = key.clone();
        let send = move |this: &mut Self, new: NewComment, window: &mut Window, cx: &mut Context<Self>| {
            this.run_op_in(
                spec,
                move || {
                    let mut posted =
                        session.post(id, &new, known.as_deref().map_or(Before::Unread, Before::Tried))?;
                    // A host answers a reply without the line its thread is on.
                    posted.inline = posted.inline.or(new.inline);
                    // It is up, so nothing more is asked of a host before it is said to be. A picture sent from here
                    // is here, and the read after it brings any other.
                    kept::make(&posted.body, kept::Place::Comment);
                    Ok(posted)
                },
                move |this, result, window, cx| {
                    drop(waits);
                    match result {
                        Ok(posted) => {
                            this.note("comment posted");
                            this.running.sending.remove(&temp);
                            for s in this.running.sending.values_mut().filter(|s| s.key == key) {
                                s.others.push(posted.id);
                            }
                            if let Some(written) = &written {
                                this.draft_went(&key, written, cx);
                            }
                            if !this.still(&key, &from) {
                                return;
                            }
                            this.reading.comment_landed(temp, posted.id);
                            this.lay_comments_on(&key, cx, move |all| land(all, temp, posted));
                            this.reread_comments_of(&key, cx);
                        }
                        Err(e) => {
                            this.running.sending.remove(&temp);
                            this.lay_comments_on(&key, cx, move |all| all.retain(|c| c.id != temp));
                            this.hand_back(
                                &key,
                                written,
                                "Couldn’t post. Your draft is here.",
                                &e,
                                window,
                                cx,
                            );
                            crate::frames::notify(cx);
                        }
                    }
                },
                window,
                cx,
            )
        };
        if !hold {
            return send(self, new, window, cx);
        }
        tracing::info!(target: "murdock::ui", "comment held until the page is read again");
        self.answer("Sending once this page is read again: the host is taking new commits");
        self.running.held_posts.push(HeldPost {
            key: held_for,
            new,
            temp,
            window: window.window_handle(),
            send: Box::new(send),
        });
        if moved && self.reading.rereading.is_none() {
            // What was heard of the host of late is from before the push.
            forge.invalidate_pr(id);
            self.reload_detail(cx);
        }
        crate::frames::notify(cx);
    }

    /// The page of `key` was read again: the comments held for it (`HeldPost`) are sent, on the lines that read has
    /// them on. Where its head is still moving they wait for the next.
    pub(super) fn send_held(&mut self, key: &DetailKey, cx: &mut Context<Self>) {
        let Some(Load::Ready(c)) =
            self.reading.detail().filter(|_| self.reading.detail_key.as_ref() == Some(key))
        else {
            return;
        };
        let pushing = c.branch().is_some_and(|b| self.cards.guesses.pushing(key.repo(), b));
        if c.here.moved() || c.opening || pushing || !self.running.held_posts.iter().any(|h| h.key == *key) {
            return;
        }
        let (held, kept): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.running.held_posts).into_iter().partition(|h| h.key == *key);
        self.running.held_posts = kept;
        for h in held {
            let new = h.new;
            let (window, send) = (h.window, h.send);
            cx.spawn(async move |this, cx| {
                window
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| send(this, new, window, cx)).ok();
                    })
                    .ok();
            })
            .detach();
        }
    }
}

pub(super) fn pasted_file(image: &gpui::Image) -> anyhow::Result<std::path::PathBuf> {
    let ext = match image.format {
        gpui::ImageFormat::Png => "png",
        gpui::ImageFormat::Jpeg => "jpg",
        gpui::ImageFormat::Webp => "webp",
        gpui::ImageFormat::Gif => "gif",
        _ => anyhow::bail!("only png, jpg, gif and webp pictures can be used"),
    };
    let path = std::env::temp_dir().join(format!("{}-paste-{:x}.{ext}", murdock_core::brand::ID, image.id));
    std::fs::write(&path, &image.bytes)?;
    Ok(path)
}

/// A picture of the description that is taken to another block of it.
pub(super) struct MovedPicture(pub(super) usize);

/// Beside the pointer while something is dragged.
pub(super) fn chip(t: &Theme, says: &'static str) -> impl Fn() -> AnyElement + Clone + use<> {
    let t = *t;
    move || {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(t.accent)
            .text_color(t.text_on_accent)
            .type_size(Size::Small)
            .child(says)
            .into_any_element()
    }
}

pub(super) struct Caret {
    at: Option<(usize, std::ops::Range<usize>)>,
    keyboard: Option<FocusHandle>,
}

pub(super) fn written_description(c: &Change) -> String {
    if let Some(new) = c.words.as_ref().and_then(|w| w.description.as_ref()) {
        return new.text.clone();
    }
    c.pr.as_ref().and_then(|p| p.description_raw.clone()).unwrap_or_else(|| c.description.to_string())
}

fn next_sending() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    crate::change::SENDING_ID_BASE + NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn land(all: &mut Vec<murdock_core::forge::Comment>, temp: u64, posted: murdock_core::forge::Comment) {
    if all.iter().any(|c| c.id == posted.id) {
        all.retain(|c| c.id != temp);
        return;
    }
    match all.iter_mut().find(|c| c.id == temp) {
        Some(c) => *c = posted,
        None => put_comment(all, posted),
    }
}

fn set_body(all: &mut [murdock_core::forge::Comment], comment: u64, body: String) {
    if let Some(c) = all.iter_mut().find(|c| c.id == comment) {
        c.body = body;
    }
}

fn set_resolved(all: &mut [murdock_core::forge::Comment], root: u64, resolved: bool) {
    for c in all.iter_mut().filter(|c| c.id == root || c.parent == Some(root)) {
        c.resolved = resolved;
    }
}

impl Main {
    fn lay_comments_now(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Vec<murdock_core::forge::Comment>),
    ) -> bool {
        let Some(key) = self.reading.detail_key.clone() else { return false };
        self.lay_comments_on(&key, cx, edit)
    }

    pub(super) fn lay_comments_on(
        &mut self,
        key: &DetailKey,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Vec<murdock_core::forge::Comment>),
    ) -> bool {
        self.lay_on(key, cx, |c| c.lay_comments(edit))
    }

    pub(super) fn lay_on(
        &mut self,
        key: &DetailKey,
        cx: &mut Context<Self>,
        lay: impl FnOnce(&mut Change) -> bool,
    ) -> bool {
        let laid = match self.reading.detail_key.as_ref() == Some(key) {
            true => self.lay_front(lay),
            false => {
                let tab = self.tabs.iter_mut().find(|t| &t.key == key);
                let Some((Load::Ready(c), view)) = tab.map(|t| (&mut t.read.state, &mut t.view)) else {
                    return false;
                };
                let before = c.rows.clone();
                let laid = lay(c);
                if laid {
                    view.rows_laid(c, &before, None);
                }
                laid
            }
        };
        if laid {
            crate::frames::notify(cx);
        }
        laid
    }

    fn hand_back(
        &mut self,
        key: &DetailKey,
        written: Option<Composer>,
        why: &'static str,
        e: &anyhow::Error,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unsure = e.downcast_ref::<Unsure>();
        let says: SharedString = match (unsure, stayed_for(e)) {
            (Some(u), _) if !u.looked => "Couldn’t confirm delivery.".into(),
            (None, Some(named)) => named.into(),
            (None, _) if e.is::<PictureStayed>() => STAYED.into(),
            _ => why.into(),
        };
        match murdock_core::forge::ErrorKind::of(e).is_credentials() {
            true => self.fail_with("sending the comment", e),
            false => self.record(format!("{says} {e:#}").into(), true),
        }
        let Some(mut written) = written else { return };
        written.known = unsure.map(|u| u.known.clone()).or(written.known);
        written.told = Some(Told { stayed: e.is::<PictureStayed>(), ..Told::new(says.clone(), e) });
        self.box_back(key, written, says, window, cx);
    }

    /// The box is opened again on its lines, as the page has them now: it may have been read again since.
    fn box_back(
        &mut self,
        key: &DetailKey,
        mut written: Composer,
        says: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read = self.change_of(key).and_then(|c| c.source.as_ref()?.read_at.clone());
        if let (Some(now), Some(on), &DetailKey::Pr { id, .. }) = (read, written.kind.on(), key)
            && let Place::Lines { anchor, head: Some(head) } = &on
            && !head.still(anchor, &now)
        {
            let (key, session) = (key.clone(), written.from.clone());
            return cx
                .spawn_in(window, async move |this, cx| {
                    let placed =
                        cx.background_executor().off(move || session.placed_now(id, &[on], &now)).await;
                    placed.iter().for_each(|(_, now)| written.kind.stand_on(now));
                    this.update_in(cx, |this, window, cx| {
                        this.box_opens_again(&key, written, says, window, cx)
                    })
                    .ok();
                })
                .detach();
        }
        self.box_opens_again(key, written, says, window, cx);
    }

    fn box_opens_again(
        &mut self,
        key: &DetailKey,
        mut written: Composer,
        says: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.still(key, &written.from) {
            self.draft_back(key, &written, cx);
            return self.warn(says, None);
        }
        let listed = |id: u64| {
            let Some(Load::Ready(c)) = self.reading.detail() else { return false };
            c.source.as_ref().is_some_and(|s| s.comments.iter().any(|x| x.id == id))
        };
        if self.sheet.as_ref().is_some_and(|s| &s.key == key)
            && self.review_up()
            && matches!(written.kind, ComposerKind::PendingEdit { id, .. } if listed(id))
            && let Some(sheet) = self.sheet.as_mut().filter(|s| s.edit.is_none())
        {
            window.focus(&written.input.read(cx).focus_handle.clone(), cx);
            sheet.edit = Some(written);
            return crate::frames::notify(cx);
        }
        self.draft_back(key, &written, cx);
        let elsewhere = self.composer.is_some() || crate::field::typing(window, cx);
        if self.reading.detail_key.as_ref() != Some(key) || elsewhere {
            self.warn(says, None);
            return crate::frames::notify(cx);
        }
        let writes = written.input.read(cx).focus_handle.clone();
        written.follow = true;
        self.composer = Some(written);
        // One whose line is not on the screen is closed at once, with what it says.
        self.sync_writing(cx);
        match &self.composer {
            Some(_) => window.focus(&writes, cx),
            None => self.warn(says, None),
        }
        crate::frames::notify(cx);
    }

    pub(super) fn reread_comments(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.reading.detail_key.clone() {
            self.reread_comments_of(&key, cx);
        }
    }

    /// What the host said to a read of the page's comments. One asked for before a later write may lack what that
    /// wrote, so nothing asked for before what the page shows is laid on it.
    pub(super) fn comments_read(
        &mut self,
        key: &DetailKey,
        asked: AsOf,
        host: Vec<murdock_core::forge::Comment>,
        cx: &mut Context<Self>,
    ) {
        let later = |c: &Change| c.source.as_ref().is_some_and(|s| s.comments_asked.is_after(asked));
        if self.change_of(key).is_some_and(later) {
            return;
        }
        let mut now = host;
        with_sending(&mut now, key, &self.running.sending);
        self.lay_comments_on(key, cx, move |all| {
            now.extend(all.drain(..).filter(|c| c.pending));
            *all = now;
        });
        if let Some(shown) = self.change_of_mut(key).and_then(|c| c.source.as_mut()) {
            (shown.comments_as_of, shown.comments_asked) = (asked, asked);
        }
        self.read_seen(key, cx);
        self.read_comment_pictures(key, cx);
    }

    /// Reads the pictures the comments of `key` show and that are not here. Room is held for them until then.
    pub(super) fn read_comment_pictures(&self, key: &DetailKey, cx: &mut Context<Self>) {
        let Some(session) = self.repos.session(key.repo()) else { return };
        let Some((c, source)) = self.change_of(key).and_then(|c| Some((c, c.source.as_ref()?))) else {
            return;
        };
        let ((pictures, films), ask) =
            (crate::markdown::pictures_in(&source.comments), c.last_read.is_none());
        let key = key.clone();
        cx.spawn(async move |this, cx| {
            for urls in [pictures, films].into_iter().filter(|urls| !urls.is_empty()) {
                let session = session.clone();
                cx.background_executor().off(move || session.read_pictures(&urls, ask)).await;
                super::media::forget_missing_faces();
                // Always: another read may have brought one after the rows were laid out for it.
                this.update(cx, |this, cx| this.lay_on(&key, cx, Change::pictures_came)).ok();
            }
        })
        .detach();
    }

    pub(super) fn reread_comments_of(&mut self, key: &DetailKey, cx: &mut Context<Self>) {
        let &DetailKey::Pr { repo, id } = key else { return };
        let Some(session) = self.repos.session(repo) else { return };
        let key = key.clone();
        // Dated now and not once it is read: a page read asked for before this holds what was there before the write,
        // whatever becomes of this one.
        let asked = AsOf::asked();
        match self.change_of_mut(&key).and_then(|c| c.source.as_mut()) {
            Some(shown) => shown.comments_asked = asked,
            // It was left, and what is kept of it lacks the write.
            None => self.reading.drop_kept(|k| *k == key),
        }
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .off(move || {
                    murdock_core::trace::Flow::run("comments", format!("#{id}"), || {
                        let mut comments = session.forge.comments(id)?;
                        murdock_core::forge::avatar::fetch(
                            comments.iter().filter_map(|c| c.author_avatar.clone()),
                        );
                        session.comment_charts(id, &mut comments);
                        anyhow::Ok(comments)
                    })
                })
                .await;
            this.update(cx, |this, cx| match read {
                Ok(host) => this.comments_read(&key, asked, host, cx),
                Err(e) => tracing::warn!(target: "murdock::ui", "comments #{id}: {e:#}"),
            })
            .ok();
        })
        .detach();
    }
}

impl super::state::OnScreen {
    /// Shows `text` as what stands, for the push to take along where it `waits`.
    pub(super) fn show_pr_text(&mut self, field: PrField, text: &str, waits: bool) -> WasShown {
        let Some(Load::Ready(c)) = self.detail_mut() else { return Default::default() };
        let mut before = WasShown { words: c.words.clone(), ..WasShown::default() };
        match field {
            // The host's title is pressed through `Main::edit_pr`, onto the page's copy.
            PrField::Title => {
                before.drawn = c.title().to_string();
                if c.pr.is_none() {
                    c.name(text.to_string());
                }
            }
            PrField::Description => {
                before.drawn = std::mem::replace(&mut c.description, text.to_string().into()).to_string();
                before.raw = c.pr.as_ref().and_then(|p| p.description_raw.clone());
                if let Some(p) = c.pr.as_mut().filter(|_| !waits) {
                    p.description_raw = Some(text.to_string());
                }
            }
        }
        if let Some(pr) = &c.pr {
            c.words = Unsent::after(c.words.as_ref(), pr, field, waits.then_some(text));
        }
        before
    }

    pub(super) fn put_pr_text_back(&mut self, field: PrField, before: WasShown) {
        let Some(Load::Ready(c)) = self.detail_mut() else { return };
        c.words = before.words;
        match field {
            PrField::Title if c.pr.is_none() => c.name(before.drawn),
            PrField::Title => {}
            PrField::Description => {
                c.description = before.drawn.into();
                if let Some(p) = c.pr.as_mut() {
                    p.description_raw = before.raw;
                }
            }
        }
    }
}

impl super::state::Editing {
    pub(super) fn insert_edit_pictures(
        &mut self,
        lines: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Main>,
    ) {
        let Some(edit) = self.pr_edit.as_ref().filter(|e| e.field == PrField::Description) else {
            return;
        };
        let at = edit.focused.min(edit.pictures.len());
        let Some(field) = edit.field(at).cloned() else { return };
        let (text, caret) = {
            let f = field.read(cx);
            (f.text(cx), f.caret(cx))
        };
        let (before, after) = crate::markdown::caret_split(&text, caret);
        let (before, after) = (before.to_string(), after.to_string());
        field.update(cx, |f, cx| f.set_text(&before, cx));
        let n = lines.len();
        let mut new = Vec::new();
        let mut events = Vec::new();
        for (i, line) in lines.into_iter().enumerate() {
            let rest = if i + 1 == n { after.as_str() } else { "" };
            let f = Main::edit_part(rest, cx);
            events.extend(Main::edit_field_events(&f, window, cx));
            let p = EditPicture::new(line, f, cx);
            events.extend(Main::edit_field_events(&p.caption, window, cx));
            new.push(p);
        }
        let last = new.last().map(|p| p.text.read(cx).focus_handle.clone());
        let Some(edit) = self.pr_edit.as_mut() else { return };
        edit.pictures.splice(at..at, new);
        edit._events.extend(events);
        edit.focused = at + n;
        edit.asking = false;
        if let Some(h) = last {
            window.focus(&h, cx);
        }
        crate::frames::notify(cx);
    }

    pub(super) fn remove_edit_picture(&mut self, i: usize, window: &mut Window, cx: &mut Context<Main>) {
        let Some(edit) = self.pr_edit.as_mut() else { return };
        if i >= edit.pictures.len() {
            return;
        }
        let gone = edit.pictures.remove(i).text;
        let tail = gone.read(cx).text(cx);
        let Some(prev) = edit.field(i).cloned() else { return };
        edit.focused = i;
        prev.update(cx, |f, cx| {
            let head = f.text(cx);
            let joined = match (head.trim().is_empty(), tail.trim().is_empty()) {
                (_, true) => head.clone(),
                (true, false) => tail.clone(),
                (false, false) => format!("{}\n\n{}", head.trim_end(), tail.trim_start()),
            };
            f.set_text(&joined, cx);
        });
        window.focus(&prev.read(cx).focus_handle.clone(), cx);
        crate::frames::notify(cx);
    }

    pub(super) fn keep_pr_edit(&mut self, cx: &mut Context<Main>) {
        if let Some(edit) = self.pr_edit.as_mut() {
            edit.asking = false;
            crate::frames::notify(cx);
        }
    }
}

impl super::state::OnScreen {
    pub(super) fn description_chunk(&self, n: usize) -> Option<usize> {
        let Some(Load::Ready(c)) = self.detail() else { return None };
        let drawn = c.description.trim();
        let raw = written_description(c);
        if crate::markdown::chunks(drawn).len() != crate::markdown::chunks(raw.trim()).len() {
            return None;
        }
        crate::markdown::block_chunks(drawn).get(n).copied()
    }
}

/// What the description's editor says when nothing takes a file from here, with what became of the files.
fn refused_note(why: &Why, names: &[String]) -> String {
    let files = match names {
        [one] => one.clone(),
        many => format!("{} files", many.len()),
    };
    why.not_in_text(&files)
}

/// What the page has written as its title or its description.
fn pr_text(c: &Change, field: PrField) -> String {
    match field {
        PrField::Title => c.title().trim().to_string(),
        PrField::Description => written_description(c).trim().to_string(),
    }
}

/// To the pull request `id`, or here until its commits are pushed (`review::words`). What went up with a description
/// is named, even when a later file stopped the rest.
fn write_text(
    git: &murdock_core::git::Git,
    session: &Session,
    id: u64,
    (field, text): (PrField, &str),
    read: &[String],
    now: bool,
) -> anyhow::Result<String> {
    let mut sent: Vec<String> = Vec::new();
    let read: Vec<&str> = read.iter().map(String::as_str).collect();
    let edit = Edit { field, text, read: &read, now, cwd: git.root() };
    let wrote = words::write(git, session.forge.as_ref(), id, &edit, &mut |f| {
        if f.new {
            sent.push(f.name.clone())
        }
    });
    match wrote {
        Ok(wrote) => {
            let here = match field {
                PrField::Title => Vec::new(),
                PrField::Description => murdock_core::forge::charts::left_here(text),
            };
            let here: String = here.iter().map(|l| format!("; {l}")).collect();
            Ok(format!("{}{here}", wrote.says(id, field)))
        }
        Err(e) if sent.is_empty() => Err(e),
        Err(e) => {
            Err(e.context(format!("the description was not saved; sent to the host: {}", sent.join(", "))))
        }
    }
}

/// To a local PR, with its media filed as the branch's artifacts, to go up when it is pushed.
fn write_local(
    session: &Session,
    (branch, parent): (String, String),
    (field, text): (PrField, &str),
    before: &str,
) -> anyhow::Result<String> {
    use murdock_core::review::kept_files;
    let git = session.git()?;
    let what = if field == PrField::Title { "title" } else { "describe" };
    undo::recorded(git, format!("{what} {branch}"), |git| {
        refuse_open(git, session.forge.as_ref(), &branch)?;
        let takes = kept_files::Takes { cwd: git.root(), before: Some(before) };
        let text = match field {
            PrField::Title => text.to_string(),
            PrField::Description => kept_files::take_in(git, &branch, text, &takes)?,
        };
        set_pr_text(git, &branch, &parent, field, &text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use murdock_core::forge::Comment;

    #[test]
    fn a_refused_member_list_is_not_asked_for_again_on_every_frame() {
        assert!(!names_people(true, Some(&Load::<()>::Failed("403".into()))));
        assert!(names_people(true, None::<&Load<()>>));
        assert!(names_people(true, Some(&Load::Ready(()))));
        assert!(!names_people(false, None::<&Load<()>>));
    }

    fn comment(id: u64, body: &str) -> Comment {
        Comment { id, author: "me".into(), author_is_me: true, body: body.into(), ..Default::default() }
    }

    #[test]
    fn the_hosts_answer_takes_the_place_of_the_comment_shown_for_it() {
        let temp = next_sending();
        let mut all = vec![comment(1, "first"), comment(temp, "typed"), comment(2, "after")];
        land(&mut all, temp, comment(7, "typed"));
        assert_eq!(all.iter().map(|c| c.id).collect::<Vec<_>>(), [1, 7, 2]);
    }

    #[test]
    fn an_answer_a_read_already_brought_is_not_shown_twice() {
        let temp = next_sending();
        let mut all = vec![comment(7, "typed"), comment(temp, "typed")];
        land(&mut all, temp, comment(7, "typed"));
        assert_eq!(all.iter().map(|c| c.id).collect::<Vec<_>>(), [7]);
        let mut all = vec![comment(1, "first")];
        land(&mut all, temp, comment(8, "typed"));
        assert_eq!(all.iter().map(|c| c.id).collect::<Vec<_>>(), [1, 8]);
    }

    #[test]
    fn a_sending_id_is_no_hosts_and_no_pending_comments() {
        let id = next_sending();
        assert_eq!(Stage::of(id), Stage::Sending);
    }
}
