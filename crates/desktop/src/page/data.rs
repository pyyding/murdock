use super::{
    ide::ide,
    layout::PAD,
    model::{PageItem, PageModel, StepPane},
    prose::head,
    tabs::TabScroll,
};
use crate::theme::*;
use crate::{
    app::{FileAction, Handler, LineDrag, MenuFor, StepAction},
    change::DiffRow,
    find,
    highlight::Highlights,
    select::{self, Selection},
};
use gpui::prelude::*;
use gpui::{AnyElement, Div, Pixels, Point, ScrollHandle, UniformListScrollHandle, div, px};
use std::{cell::Cell, collections::HashSet, ops::Range, rc::Rc, sync::Arc};

/// What the files of a repository's page have that a change's do not.
pub struct InRepo {
    /// The file that is read now.
    pub front: Option<gpui::SharedString>,
    /// Its files stand on the page's own ground, beside a text and not beside code.
    pub ground: Option<gpui::Hsla>,
    pub find: Handler<()>,
}

pub struct PageData {
    pub model: Arc<PageModel>,
    pub panes: Vec<StepPane>,
    pub focused: Option<usize>,
    pub browsing: bool,
    /// The keyboard stands on the tab in front.
    pub on_tabs: bool,
    /// The keyboard's place on Changes and Files.
    pub switch: gpui::FocusHandle,
    pub tab_scroll: Vec<TabScroll>,
    pub code_scroll: Vec<UniformListScrollHandle>,
    pub files_scroll: Vec<ScrollHandle>,
    pub code_across: Vec<Rc<Cell<Pixels>>>,
    pub ch: Pixels,
    pub rows: Arc<Vec<DiffRow>>,
    pub row_file: Arc<Vec<Option<usize>>>,
    pub highlights: Arc<Highlights>,
    pub room: Option<Room>,
    /// The recordings of comments, over the rows held for them.
    pub films: Vec<Over>,
    pub span: Option<(usize, usize)>,
    /// The line the keys are on.
    pub at: Option<usize>,
    /// The row where the thread gone to last begins, and the keyboard's place in its answer.
    pub answer: Option<(usize, gpui::FocusHandle)>,
    /// The keyboard is in the list of files, and whether that shows on the open one too.
    pub in_tree: Option<bool>,
    pub lit: Arc<HashSet<usize>>,
    pub struck: Arc<HashSet<usize>>,
    /// A push standing for the branch sent the commit the page was read at: no line is drawn as
    /// not pushed, though the rows read say so (`PushShown`).
    pub pushed: crate::change::Pushed,
    pub commentable: bool,
    pub expandable: bool,
    pub fills: bool,
    /// The commit came since the page was last read, and the host does not have it.
    pub marks: (bool, bool),
    /// What it says where no file is changed.
    pub bare: &'static str,
    /// The files are a repository's, and no change's.
    pub in_repo: Option<InRepo>,
    pub paper: gpui::Hsla,
    pub statuses: bool,
    pub sel: Option<Selection>,
    pub finds: Vec<Option<find::Lit>>,
    pub link: Option<(select::Column, select::Place, Range<usize>)>,
    /// A commit's message is shown whole, and how wide it is.
    pub body_open: bool,
    pub prose_w: f32,
}

pub struct Room {
    pub on: Option<(usize, usize)>,
    pub over: Over,
}

/// What lies over the rows of an editor, from `row` on.
pub struct Over {
    pub row: usize,
    pub step: usize,
    pub card: std::cell::RefCell<Option<AnyElement>>,
}

pub struct PageHandlers {
    pub step: Handler<StepAction>,
    pub file: Handler<FileAction>,
    pub line: Handler<usize>,
    pub resolve: Handler<usize>,
    pub own: Handler<(usize, crate::change::RowAct)>,
    pub drag: Handler<LineDrag>,
    pub text: Handler<select::Drag>,
    pub menu: Handler<(MenuFor, Point<Pixels>)>,
    pub peek: Handler<select::Link>,
}

pub fn page_item(t: &Theme, d: &Rc<PageData>, h: &Rc<PageHandlers>, ix: usize) -> AnyElement {
    let m = &d.model;
    match m.items.get(ix) {
        Some(PageItem::Head) => head(t, m, d, h).into_any_element(),
        Some(PageItem::Ide(i)) => match m.sections.get(*i) {
            Some(s) => ide(t.code(), d, h, s, *i).into_any_element(),
            None => div().into_any_element(),
        },
        Some(PageItem::Tail) | None => div().h(px(PAD)).flex_shrink_0().into_any_element(),
    }
}

pub fn column(w: f32, content: impl Styled + IntoElement) -> Div {
    div().w_full().flex().justify_start().px(px(PAD)).child(content.w(px(w)).min_w_0())
}
