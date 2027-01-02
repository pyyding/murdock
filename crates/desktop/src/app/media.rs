use super::{Load, Main, artifact_page, diff::DIFF_PAD};
use crate::off::Off;
use crate::pictures::img;
use crate::pictures::still;
use crate::select;
use crate::typo::{Role, Size, Typeset};
use crate::{
    change::Change,
    icon::{self, Icon},
    theme::Theme,
    ui::{Modal, button, large_card, meta, modal_large},
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, div, px};

use gpui::{ElementId, MouseDownEvent, ObjectFit, relative};
use murdock_core::forge::artifacts::page::Stamp;
use std::path::{Path, PathBuf};

/// How much of the window a recording in full screen takes, each way.
const FULL: f32 = 0.9;
/// How often, and how many times, the browser is asked whether the person has allowed what it keeps.
const ALLOW_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
const ALLOW_TRIES: usize = 150;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Video,
    Picture,
    Table,
    File,
    /// The host's, by its place in `Change::artifact_list`.
    Artifact(usize),
    /// A page or a document kept here, by its place in `Change::kept`.
    Kept(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shown {
    pub(super) kind: Kind,
    pub(super) path: PathBuf,
    pub(super) title: String,
    /// Who made it, or what it is used in.
    pub(super) from: Option<String>,
    pub(super) remove: Option<(String, usize)>,
    pub(super) stale: Option<String>,
    /// Kept on this computer only: the reviewers do not see it.
    pub(super) local: bool,
    /// Where the host keeps it, which may not say the file's name.
    pub(super) url: Option<String>,
}

impl Shown {
    /// The page or the document it is, the host's or one kept here.
    pub(super) fn artifact<'a>(&self, c: &'a Change) -> Option<&'a crate::change::ShownArtifact> {
        match self.kind {
            Kind::Artifact(k) => c.artifact_list().get(k),
            Kind::Kept(k) => c.kept.get(k),
            _ => None,
        }
    }
}

fn a_picture(path: &Path) -> bool {
    murdock_core::review::attachments::FileKind::of(&path.to_string_lossy())
        == Some(murdock_core::review::attachments::FileKind::Image)
}

/// What a recording's face is known to be. It is found off the drawing thread: drawing only reads
/// it, and asks for it once the face is on screen.
#[derive(Clone)]
pub(super) enum Face {
    Asked(u32),
    Made { file: PathBuf, frame: Option<PathBuf>, width: u32 },
    Missing,
}

/// What a face is for: a recording where it plays, or a small picture that leads to a large one.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum FaceFor {
    Playing,
    Small,
}

thread_local! {
    static FACES: std::cell::RefCell<std::collections::HashMap<(String, FaceFor), Face>> = Default::default();
}

pub(super) fn face_of(source: &str) -> Option<Face> {
    face_for(source, FaceFor::Playing)
}

/// What was not here may have come since: it is looked for again.
pub(super) fn forget_missing_faces() {
    FACES.with_borrow_mut(|f| f.retain(|_, face| !matches!(face, Face::Missing)));
}

fn face_for(source: &str, what: FaceFor) -> Option<Face> {
    FACES.with_borrow(|f| f.get(&(source.to_string(), what)).cloned())
}

// grid: frames are made in steps of this many pixels, so a resize does not make one per width.
const FACE_STEP: u32 = 320;

fn face_width(drawn: f32) -> u32 {
    (drawn.max(1.) as u32).div_ceil(FACE_STEP) * FACE_STEP
}

/// The frame a recording's face is cut to, named by the file, when it was written and the width.
fn frame_path(file: &Path, width: u32) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let modified = murdock_core::trace::metadata(file).and_then(|m| m.modified()).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (file, modified, width).hash(&mut h);
    // A picture may be transparent, which a JPEG shows black.
    let ext = if a_picture(file) { "png" } else { "jpg" };
    Some(murdock_core::brand::cache_dir()?.join("thumbs").join(format!("{:016x}.{ext}", h.finish())))
}

/// Finds the file behind a source and cuts its first frame at the width. Off the drawing thread.
fn find_face(source: &str, width: u32) -> Face {
    let file = if source.contains("://") {
        murdock_core::artifact_files::cached(source)
    } else {
        Some(PathBuf::from(source)).filter(|p| p.is_file())
    };
    let Some(file) = file else { return Face::Missing };
    let frame = frame_path(&file, width).filter(|frame| frame.is_file() || cut_frame(&file, frame, width));
    Face::Made { file, frame, width }
}

fn cut_frame(video: &Path, frame: &Path, width: u32) -> bool {
    if let Some(dir) = frame.parent()
        && std::fs::create_dir_all(dir).is_err()
    {
        return false;
    }
    // A video shorter than a second has no frame there: its first one.
    super::player::still(video, &[1000, 0], Some(width), frame).is_ok()
}

/// Asks for a face when it is on screen and none is known at that width or wider.
fn ask_face(source: String, what: FaceFor, width: u32, view: gpui::WeakEntity<Main>, cx: &mut gpui::App) {
    let key = (source, what);
    let known = FACES.with_borrow(|f| match f.get(&key) {
        Some(Face::Asked(w) | Face::Made { width: w, .. }) => *w >= width,
        Some(Face::Missing) => true,
        None => false,
    });
    if known {
        return;
    }
    FACES.with_borrow_mut(|f| f.insert(key.clone(), Face::Asked(width)));
    let task = cx.background_executor().off({
        let source = key.0.clone();
        move || find_face(&source, width)
    });
    cx.spawn(async move |cx| {
        let face = task.await;
        FACES.with_borrow_mut(|f| f.insert(key, face));
        let _ = view.update(cx, |_, cx| crate::frames::notify(cx));
    })
    .detach();
}

/// A small picture's face, made before anything asks to draw it. Not on the window's thread.
pub(super) struct SmallFace(String, Face);

impl SmallFace {
    pub(super) fn of(file: &Path, width: u32) -> Self {
        let source = file.to_string_lossy().into_owned();
        let face = find_face(&source, width);
        SmallFace(source, face)
    }

    /// From now on it is drawn at once. Gives what it is a picture of.
    pub(super) fn stands(self) -> gpui::SharedString {
        let SmallFace(source, face) = self;
        FACES.with_borrow_mut(|f| f.insert((source.clone(), FaceFor::Small), face));
        source.into()
    }
}

/// How many pixels wide a small picture `w` points wide is made.
pub(super) fn small_width(w: f32, window: &gpui::Window) -> u32 {
    (w * window.scale_factor()).ceil().max(1.) as u32
}

/// What an artifact says that commits came after: nobody knows whether it is still right.
pub(super) const OLD: &str = "Maybe out of date";

const LOAD: &str = "Run the page again, now with the network: it may load scripts, styles, fonts and pictures from other sites. Those sites see each request, and the page can put what it shows into one.";

/// Where an artifact is: here only, or where the reviewers see it.
pub(super) fn whereabouts(local: bool) -> &'static str {
    if local { "Only on this computer" } else { "On the pull request" }
}

/// Its mark, and `says` beside it.
pub(super) fn kept(local: bool, says: Div, t: &Theme) -> Div {
    let mark = if local { Icon::Laptop } else { Icon::PrOpen };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .child(icon::draw(mark, t.text_muted).size(px(icon::SIZE_SM)))
        .child(says)
}

fn branch_shown(
    artifacts: &[murdock_core::session::BranchFile],
    kept: &[crate::change::ShownArtifact],
    description: &str,
) -> Vec<Shown> {
    artifacts
        .iter()
        .rev()
        .map(|a| {
            Shown {
                kind: match kept.iter().position(|s| s.file.as_ref() == Some(&a.path)) {
                    Some(k) => Kind::Kept(k),
                    None => kind_of(&a.path),
                },
                path: a.path.clone(),
                title: a.title.clone(),
                from: (!a.used.is_empty()).then(|| a.used.join(" · ")),
                remove: Some((a.branch.clone(), a.number)),
                stale: a.stale.clone(),
                // Sent once and taken out of the text since, the reviewers see it no more.
                local: !a.sent.as_deref().is_some_and(|url| description.contains(url)),
                url: a.sent.clone(),
            }
        })
        .collect()
}

/// The place of the one the command line numbers so.
pub(super) fn numbered(shown: &[Shown], n: usize) -> Option<usize> {
    shown.iter().position(|s| s.remove.as_ref().is_some_and(|(_, at)| *at == n))
}

/// Whether a picture of the description is this artifact's file.
pub(super) fn is_shown_by(a: &Shown, b: &crate::markdown::Block) -> bool {
    let crate::markdown::Block::Picture { url, fallback, caption, .. } = b else { return false };
    let says = [url.as_str(), &fallback.text, caption.as_deref().unwrap_or_default()];
    let named =
        a.path.file_name().and_then(|f| f.to_str()).is_some_and(|f| says.iter().any(|s| s.contains(f)));
    matches!(a.kind, Kind::Picture | Kind::Video) && (named || a.url.as_ref() == Some(url))
}

fn kind_of(path: &Path) -> Kind {
    use murdock_core::review::attachments::FileKind;
    match FileKind::of(&path.to_string_lossy()).unwrap_or(FileKind::File) {
        FileKind::Video => Kind::Video,
        FileKind::Image => Kind::Picture,
        FileKind::Table => Kind::Table,
        FileKind::File => Kind::File,
    }
}

/// What an artifact's text is written on.
pub(super) struct Paper<'a> {
    pub measure: f32,
    /// How many times as large its letters are as they are by themselves.
    pub letters: f32,
    pub lines: &'a murdock_kit::zoom::Lines,
}

impl Main {
    pub(super) fn attachments(&self, c: &Change) -> Vec<Shown> {
        let head = c.pr.as_ref().and_then(|p| p.source_commit.as_deref());
        let mut out: Vec<Shown> = c
            .artifact_list()
            .iter()
            .map(|s| &s.a)
            .enumerate()
            .map(|(k, a)| Shown {
                kind: Kind::Artifact(k),
                path: PathBuf::new(),
                title: a.name.clone(),
                from: Some(format!(
                    "by {}{}",
                    a.author,
                    a.commit
                        .as_deref()
                        .map(|c| format!(" · at {}", murdock_core::forge::artifacts::short(c)))
                        .unwrap_or_default()
                )),
                remove: None,
                stale: a.behind(head).then(|| "possibly out of date · it describes an earlier commit".into()),
                local: false,
                url: None,
            })
            .collect();
        out.extend(branch_shown(&c.kept_files, &c.kept, &c.description));
        out
    }

    pub(super) fn file_actions(
        &self,
        id: impl std::fmt::Display,
        path: &Path,
        picture: bool,
        page: Option<&crate::change::ShownArtifact>,
        remove: Option<(String, usize)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = |what: &str| ElementId::Name(format!("{id}-{what}").into());
        let what = if picture { "the picture" } else { "the file" };
        let (opened, copied, shown) = (path.to_path_buf(), path.to_path_buf(), path.to_path_buf());
        let open = match page {
            Some(page) => Self::in_browser(page, cx),
            None => button(id("open"), "")
                .icon(Icon::External)
                .small()
                .tooltip("Open it with the system's app")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_outside(&opened, cx))),
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .child(open)
            .child(
                button(id("copy"), "")
                    .icon(Icon::Copy)
                    .small()
                    .tooltip(if picture {
                        "Copy the picture, to paste into the pull request"
                    } else {
                        "Copy the file, to paste where a page takes one; or drag it from Finder"
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let done = if picture {
                            crate::clip::copy_image(&copied, cx)
                        } else {
                            crate::clip::copy_file(&copied)
                        };
                        match done {
                            Ok(()) => this.answer(format!("copied {what}")),
                            Err(e) => this.fail(format!("could not copy {what}: {e:#}")),
                        }
                        crate::frames::notify(cx);
                    })),
            )
            .child(
                button(id("reveal"), "")
                    .icon(Icon::Folder)
                    .small()
                    .tooltip(crate::clip::REVEAL)
                    .on_click(move |_, _, cx| cx.reveal_path(&shown)),
            )
            .children(remove.map(|(branch, n)| {
                button(id("remove"), "")
                    .icon(Icon::Delete)
                    .small()
                    .tooltip(
                        "Remove it from the change's artifacts; a description that shows it keeps the file",
                    )
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_kept_file(&branch, n, cx)),
                    )
            }))
    }

    fn remove_kept_file(&mut self, branch: &str, n: usize, cx: &mut Context<Self>) {
        let Some(git) = self.detail_session().and_then(|s| s.git().ok().cloned()) else { return };
        match murdock_core::review::kept_files::remove(&git, branch, &n.to_string()) {
            Ok(a) => {
                tracing::info!(target: "murdock::ui", "artifact {} of {branch} removed", a.name);
                self.answer(format!("removed {} from the artifacts", a.name));
                self.reload_detail(cx);
            }
            Err(e) => self.fail(format!("could not remove the artifact: {e:#}")),
        }
        crate::frames::notify(cx);
    }

    /// The text of the page's `nth` artifact, as its blocks are drawn in a description, to be read and not
    /// changed.
    pub(super) fn artifact_prose(
        &self,
        nth: usize,
        blocks: &[crate::markdown::Block],
        paper: Paper<'_>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        use crate::app::detail::head::{lettered_block, markdown_gap};
        use crate::markdown::Block;
        let on = self.on_select(cx);
        let within = crate::select::Within {
            column: crate::select::column::artifact(nth),
            sel: self.code.selection.as_ref(),
            on: &on,
        };
        let ground = crate::scroll::Ground::of(t.editor);
        let k = paper.letters;
        let col = crate::select::ground(div(), within.column, &on)
            .flex()
            .flex_col()
            .min_w_0()
            .type_grown(Size::Prose, k)
            .line_height(px(crate::theme::DESCRIPTION_LINE * k));
        let mut parts = Vec::with_capacity(blocks.len());
        let mut last: Option<&Block> = None;
        for (n, b) in blocks.iter().enumerate() {
            let written = |p: &crate::inline::Prose| {
                let said = crate::markdown::said(blocks, n).unwrap_or_default();
                crate::select::written(t, within, (crate::select::Place::new(0, n, 0), said), p)
            };
            let el = match b {
                Block::Table { table, .. } => self.editing.table_view(
                    table,
                    crate::app::tables::Place {
                        editable: false,
                        full: false,
                        room: Some(paper.measure),
                        letters: k,
                        tracker: None,
                        ground: ground.clone(),
                        within,
                        at: (0, n),
                    },
                    t,
                    cx,
                ),
                Block::Picture { fallback, .. } => written(fallback).text_color(t.text_muted),
                _ => lettered_block(t, n, b, &written, &ground, k, |s| s).unwrap_or_else(div),
            };
            parts.push(el.mt(px(markdown_gap(last, b) * k)).into_any_element());
            last = Some(b);
        }
        col.child(paper.lines.column(parts))
    }

    /// Over an HTML artifact: what is known of its page, and what can be done about it.
    pub(super) fn page_says(
        &self,
        s: &crate::change::ShownArtifact,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use artifact_page::Shown;
        let run = self.media.page.as_ref().filter(|r| r.key == s.key);
        if let Some(Shown::NotAllowed(why)) = run.map(|r| &r.shown) {
            return Some(self.allow_strip(s, why, t, cx).into_any_element());
        }
        let runs = artifact_page::runs(&s.a);
        let remote = runs && run.is_some_and(|r| r.offers_the_web());
        let again = runs && run.is_none_or(|r| matches!(r.shown, Shown::Refused(_) | Shown::Stopped(_)));
        let says = match run {
            Some(r) => artifact_page::says(r),
            None => runs.then(|| "This is its text. The page itself runs when you ask for it.".to_string()),
        };
        let says = says?;
        let (shown, wider) = (s.clone(), s.clone());
        let line = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x_2()
            // grid: a small button, so the page stays where it is once there is none.
            .min_h(px(20.))
            .child(meta(t, select::read(says)).max_w_full().whitespace_normal())
            .when(run.is_some_and(artifact_page::lacks_something), |d| {
                d.child(
                    button("artifact-setup", "See Settings")
                        .small()
                        .tooltip(
                            "How HTML artifacts open on this system, and what would open them inside the app",
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.open_artifact_settings(crate::settings::html::OPENS.into(), window, cx);
                        })),
                )
            })
            .when(remote, |d| {
                d.child(button("artifact-remote", "Load them").outlined().small().tooltip(LOAD).on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.start_page(&wider, true, cx)),
                ))
            })
            .when(again, |d| {
                d.child(button("artifact-run", "Show the page").small().on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.start_page(&shown, false, cx)),
                ))
            });
        let unread =
            run.and_then(|r| r.unread.clone()).map(|line| meta(t, select::read(line)).whitespace_normal());
        Some(div().flex().flex_none().flex_col().gap_1().child(line).children(unread).into_any_element())
    }

    /// Asks for what the browser keeps the artifact adapter from, where the person wanted the page.
    fn allow_strip(
        &self,
        s: &crate::change::ShownArtifact,
        why: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown = s.clone();
        div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(t.warning_bg)
            .type_size(Size::Small)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(t.warning)
                    .font_weight(FontWeight::MEDIUM)
                    .child(select::read(why.to_string())),
            )
            .child(
                button("artifact-allow", "Allow")
                    .primary()
                    .small()
                    .tooltip("Open the page in the browser that asks for this")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.allow_page(&shown, cx))),
            )
    }

    /// Has the adapter ask in the browser, and shows `s`'s page once that is allowed there.
    fn allow_page(&mut self, s: &crate::change::ShownArtifact, cx: &mut Context<Self>) {
        let Some(adapter) =
            self.page_through().conn.as_ref().and_then(murdock_core::artifact_files::for_connection)
        else {
            return;
        };
        let Some((run, remote)) = self.media.page.as_ref().map(|r| (r.run, r.remote)) else { return };
        let s = s.clone();
        cx.spawn(async move |this, cx| {
            let asks = adapter.clone();
            let asked = cx.background_executor().off(move || asks.allow()).await;
            if let Err(e) = asked {
                let _ = this.update(cx, |this, cx| {
                    this.fail(format!("the browser was not asked: {e:#}"));
                    crate::frames::notify(cx);
                });
                return;
            }
            // Until it is allowed, or the person does something else here.
            for _ in 0..ALLOW_TRIES {
                cx.background_executor().timer(ALLOW_EVERY).await;
                let asks = adapter.clone();
                let open = cx.background_executor().off(move || asks.blocked()).await;
                let open = open.is_ok_and(|sites| sites.is_empty());
                let waits = this
                    .update(cx, |this, cx| {
                        let here = this.media.page.as_ref().is_some_and(|r| r.run == run);
                        if here && open {
                            this.start_page(&s, remote, cx);
                        }
                        here && !open
                    })
                    .unwrap_or(false);
                if !waits {
                    return;
                }
            }
        })
        .detach();
    }

    /// The way to load what comes from other sites for any page, as what its scripts ask for is known only to them.
    pub(super) fn with_the_web(
        &self,
        s: &crate::change::ShownArtifact,
        cx: &mut Context<Self>,
    ) -> Option<crate::ui::Button> {
        let goes = |r: &artifact_page::PageRun| {
            matches!(r.shown, artifact_page::Shown::Starting(_) | artifact_page::Shown::Running(_))
        };
        let on = self.media.page.as_ref().is_some_and(|r| r.key == s.key && r.remote && goes(r));
        let shown = s.clone();
        artifact_page::runs(&s.a).then(|| {
            button("artifact-web", "")
                .icon(Icon::Web)
                .small()
                .selected(on)
                .spoken("Load remote content")
                .tooltip(if on { "Run the page again with other sites kept out" } else { LOAD })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.start_page(&shown, !on, cx)))
        })
    }

    /// The way to an HTML artifact's page in the system's browser.
    pub(super) fn in_browser(s: &crate::change::ShownArtifact, cx: &mut Context<Self>) -> crate::ui::Button {
        let opened = s.clone();
        button("artifact-browser", "")
            .icon(Icon::External)
            .small()
            .tooltip("Open the page in the system's browser, out of this app")
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let (s, through) = (opened.clone(), this.page_through());
                cx.spawn(async move |this, cx| {
                    let got =
                        cx.background_executor().off(move || artifact_page::open_page(&s, &through)).await;
                    let _ = this.update(cx, |this, cx| {
                        match got {
                            Ok(artifact_page::Opened::Url(url)) => cx.open_url(&url),
                            Ok(artifact_page::Opened::File(file)) => cx.open_with_system(&file),
                            Err(e) => this.fail(format!("could not open the page: {e:#}")),
                        }
                        crate::frames::notify(cx);
                    });
                })
                .detach();
            }))
    }

    /// Where the open change's pages are read from.
    pub(super) fn page_through(&self) -> artifact_page::Through {
        let session = self.reading.detail_repo().and_then(|r| self.repos.session(r));
        let pr = match self.reading.detail() {
            Some(Load::Ready(c)) => c.pr.as_ref().map(|p| p.id),
            _ => None,
        };
        artifact_page::Through {
            forge: session.as_ref().map(|s| s.forge.clone()),
            conn: session.and_then(|s| s.config.connection_of(&s.repo).ok()),
            pr,
        }
    }

    /// Start `s`'s page: a new page for every run, so the network a page was given ends with it.
    /// The one running before is stopped.
    pub(super) fn start_page(
        &mut self,
        s: &crate::change::ShownArtifact,
        remote: bool,
        cx: &mut Context<Self>,
    ) {
        use artifact_page::{Page, PageRun, Shown};
        if let Some(r) = self.media.page.as_ref()
            && r.key == s.key
            && r.remote == remote
            && matches!(r.shown, Shown::Starting(_) | Shown::Running(_))
        {
            return;
        }
        let (fresh, stop) = PageRun::new(s.key, remote);
        let (run, card) =
            (fresh.run, self.prefs.ui.pages_on_graphics_card() && !artifact_page::card_failed());
        self.media.page = Some(fresh);
        crate::frames::notify(cx);
        let through = self.page_through();
        let (s, again) = (s.clone(), s.clone());
        let window = self.window.handle;
        let (w, h) = self.reading.artifact_stage();
        let title = format!("{} · {}", s.a.name, murdock_core::brand::NAME);
        cx.spawn(async move |this, cx| {
            let closed = stop.clone();
            let looks = cx.update_window(window, |_, window, _| {
                ((gpui::size(px(w), px(h)), window.scale_factor()), crate::theme::dark(window))
            });
            let (room, dark) = looks.unwrap_or_default();
            let launched = cx
                .background_executor()
                .off(move || {
                    let stamp = Stamp::of(s.file.as_deref().unwrap_or(Path::new("")));
                    let html = artifact_page::html_of(&s, &through);
                    let elsewhere = s.a.body.is_empty() && s.read_from().is_some();
                    let others = html.as_ref().is_ok_and(|html| artifact_page::from_other_sites(html));
                    let text = html.as_ref().ok().filter(|_| elsewhere);
                    let text = text.map(|html| {
                        let says = murdock_core::forge::artifacts::reading(html);
                        match s.file {
                            Some(_) => crate::change::as_read(&says),
                            None => std::sync::Arc::new(crate::markdown::blocks(&says)),
                        }
                    });
                    let unread = artifact_page::whereabouts(&s).filter(|_| html.is_err() && elsewhere);
                    let page =
                        html.and_then(|html| Page::launch(title, html, remote, card, room, dark, &stop));
                    (text.map(|says| (says, stamp)), unread, others, page)
                })
                .await;
            let (text, unread, others, launched) = launched;
            if closed.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            // In the window, where its view goes.
            let started = launched.and_then(|it| {
                cx.update_window(window, |_, window, cx| Page::open(it, window, cx)).and_then(|opened| opened)
            });
            let running = this
                .update(cx, |this, cx| {
                    let Some(r) = this.media.page.as_mut().filter(|r| r.run == run) else { return false };
                    if let Some((says, stamp)) = &text {
                        this.reading.arts.read_by_its_run(&again, says.clone(), *stamp);
                    } else {
                        // Its file could not be read: what it said before is not what it says.
                        this.reading.arts.look_again(&again);
                    }
                    (r.text, r.unread, r.dark) = (text.map(|(says, _)| says), unread, dark);
                    r.elsewhere = others;
                    let (shown, running) = match started {
                        Ok(p) => {
                            tracing::info!(target: "murdock::ui", "artifact page runs, remote {remote}");
                            (Shown::Running(p), true)
                        }
                        Err(e) => {
                            tracing::warn!(target: "murdock::ui", "artifact page cannot run: {e:#}");
                            r.no_engine = artifact_page::for_the_system(&e);
                            let asks = artifact_page::not_allowed(&e).map(Shown::NotAllowed);
                            (asks.unwrap_or_else(|| Shown::Refused(format!("{e:#}"))), false)
                        }
                    };
                    r.shown = shown;
                    crate::frames::notify(cx);
                    running
                })
                .unwrap_or(false);
            // While it runs, hear when it shows and when it stops: its process ended, its window
            // was closed, or it did not show in time.
            let (mut going, mut shown) = (running, false);
            while going {
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                going = this
                    .update(cx, |this, cx| {
                        let Some(r) = this.media.page.as_mut().filter(|r| r.run == run) else { return false };
                        let Shown::Running(p) = &mut r.shown else { return false };
                        if let Some(why) = p.news() {
                            tracing::info!(target: "murdock::ui", "artifact page stopped: {why}");
                            let card_lost = p.card_lost();
                            r.shown = if p.shows() { Shown::Stopped(why) } else { Shown::Refused(why) };
                            if card_lost {
                                // Once: the next one has no card to lose.
                                artifact_page::give_up_the_card();
                                this.start_page(&again, remote, cx);
                            }
                            crate::frames::notify(cx);
                            return false;
                        }
                        if p.shows() != shown {
                            shown = true;
                            crate::frames::notify(cx);
                        }
                        true
                    })
                    .unwrap_or(false);
            }
        })
        .detach();
    }

    /// A page runs only while its artifact is shown large. While the change is being read it is kept, hidden;
    /// once another artifact or none is in front, it is stopped. Before every frame.
    pub(super) fn settle_page(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let Some(key) = self.media.page.as_ref().map(|r| r.key) else { return };
        let reading = matches!(self.reading.detail(), Some(Load::Loading));
        let shown = self.on_the_page() && self.reading.artifact_in_front().is_some_and(|s| s.key == key);
        if !shown && !reading {
            self.media.page = None;
        } else if let Some(r) = self.media.page.as_mut() {
            if let artifact_page::Shown::Running(p) = &r.shown {
                p.show(shown, cx);
            }
            r.look(crate::theme::dark(window), cx);
        }
    }

    /// What is shown large, over the window: its title, what can be done with it, and itself.
    pub(super) fn modal(
        &self,
        title: String,
        actions: Div,
        body: Div,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Modal {
        let head = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(t.text)
                    .font_weight(FontWeight::MEDIUM)
                    .child(select::read(title)),
            )
            .child(div().flex_1())
            .child(actions)
            .child(
                button("artifact-close", "")
                    .icon(Icon::Close)
                    .small()
                    .tooltip("Close (esc)")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.media.leave_full(cx))),
            );
        let card = large_card(t)
            .id("artifact-modal")
            .flex()
            .flex_col()
            .gap_3()
            .w(relative(FULL))
            .h(relative(FULL))
            .p(px(DIFF_PAD))
            .child(head)
            .child(body);
        modal_large(t, card, crate::layer::DIALOG)
            .shuts(cx.listener(|this, _: &MouseDownEvent, _, cx| this.media.leave_full(cx)))
    }

    /// A picture, or a recording's first frame, `w` wide: made at that size, as the screen would skip most
    /// of a large one's pixels. Empty until it is made; a picture nothing can be made of is drawn itself.
    pub(super) fn small_face(
        &self,
        source: &str,
        w: f32,
        fit: ObjectFit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = match face_for(source, FaceFor::Small) {
            Some(Face::Made { frame: Some(frame), .. }) => Some(frame),
            Some(Face::Made { file, .. }) if a_picture(&file) => Some(file),
            _ => None,
        };
        let (source, view) = (source.to_string(), cx.entity().downgrade());
        let ask = gpui::canvas(
            move |_, window, cx| {
                let width = small_width(w, window);
                ask_face(source.clone(), FaceFor::Small, width, view.clone(), cx);
            },
            |_, _, _, _| {},
        );
        div()
            .size_full()
            .relative()
            .children(
                shown.map(|file| still(file).absolute().inset_0().size_full().rounded_lg().object_fit(fit)),
            )
            .child(ask.absolute().size_full())
            .into_any_element()
    }

    /// A recording's face: its first frames with the play mark over them, or the mark alone until
    /// that frame is made.
    pub(super) fn recording_face(
        &self,
        source: &str,
        fit: ObjectFit,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let play = play_mark(40., t);
        let view = cx.entity().downgrade();
        let wanted = source.to_string();
        let ask = gpui::canvas(
            move |bounds, window, cx| {
                let whole = gpui::Bounds { origin: Default::default(), size: window.viewport_size() };
                if window.content_mask().bounds.intersect(&whole).intersects(&bounds) {
                    let drawn = f32::from(bounds.size.width) * window.scale_factor();
                    ask_face(wanted.clone(), FaceFor::Playing, face_width(drawn), view.clone(), cx);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        match face_of(source) {
            Some(Face::Made { frame: Some(frame), .. }) => div()
                .size_full()
                .relative()
                .child(img(frame).size_full().object_fit(fit))
                .child(div().absolute().inset_0().flex().items_center().justify_center().child(play))
                .child(ask)
                .into_any_element(),
            _ => div()
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .bg(t.background)
                .child(play)
                .child(div().typeset(t, Role::Meta).child("recording"))
                .child(ask)
                .into_any_element(),
        }
    }

    /// Left and right: a second in a recording, and else the artifact before or after.
    pub(super) fn nudge_player(&mut self, by_ms: i64, cx: &mut Context<Self>) {
        if self.media.film_full || self.film_has_keys() {
            return self.media.film_do(cx, |p| p.seek(p.pos_ms.saturating_add_signed(by_ms)));
        }
        self.step_artifact(by_ms.signum() as isize, cx);
    }
}

/// The mark that says a picture is a recording.
pub(super) fn play_mark(size: f32, t: &Theme) -> Div {
    div()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        // tone: a control over a picture, which must show through.
        .bg(t.background.opacity(0.85))
        .child(icon::draw(Icon::Play, t.text).size(px(if size < 40. { icon::SIZE_SM } else { icon::SIZE })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artifact(name: &str, number: usize) -> murdock_core::session::BranchFile {
        murdock_core::session::BranchFile {
            path: PathBuf::from(format!("/a/{name}.png")),
            title: name.into(),
            branch: "feat".into(),
            number,
            used: Vec::new(),
            stale: None,
            sent: None,
        }
    }

    #[test]
    fn a_sent_file_is_on_the_pull_request_while_its_text_shows_it() {
        let mut sent = artifact("after", 1);
        sent.sent = Some("https://host/7f3a".into());
        let at = |text: &str| branch_shown(&[sent.clone()], &[], text).remove(0);
        assert!(!at("![It works](https://host/7f3a)").local);
        assert!(at("Its picture was taken out.").local, "the reviewers see it no more");
    }

    #[test]
    fn an_artifact_link_counts_as_artifact_list_does() {
        let shown = branch_shown(&[artifact("before", 1), artifact("after", 2)], &[], "");
        assert_eq!(shown[0].title, "after", "the newest is first");
        let at = |n| numbered(&shown, n).map(|i| shown[i].title.clone());
        assert_eq!(at(1).as_deref(), Some("before"));
        assert_eq!(at(2).as_deref(), Some("after"));
        assert_eq!(at(0), None);
    }
}
