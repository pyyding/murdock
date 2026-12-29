use crate::typo::{Role, Size, Typeset};
use std::ops::Range;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Div, HighlightStyle, ScrollHandle, SharedString, Stateful, UnderlineStyle,
    div, point, prelude::*, px,
};
use murdock_core::git::Git;
use murdock_core::intel::click::Pressed;
use murdock_core::intel::deps::Unresolved;
use murdock_core::intel::exact;
use murdock_core::intel::index::Progress;
use murdock_core::intel::nothing;
use murdock_core::intel::peek::{Declaration, How, Peeked, STEP, Side, Why};
use murdock_core::intel::symbols::Kind;
use murdock_core::text::{plural, visible};

use crate::app::Handler;
use crate::highlight::{self, Span};
use crate::icon::{self, Icon};
use crate::long_line::start;
use crate::popup::Popup;
use crate::select;
use crate::settings::CLICK;
use crate::theme::{DIFF_ROW_H, Theme, mono};
use crate::ui::{Tips, button, meta, popover, spinner};

pub type Body = Vec<Vec<Span>>;

pub struct Peek {
    pub name: SharedString,
    pub state: State,
    pub pick: usize,
    pub scroll: ScrollHandle,
    /// Where it is looked up.
    pub git: Option<Arc<Git>>,
    pub read: Arc<Progress>,
    /// What was looked up, for a tool that is asked again.
    pub pressed: Option<Pressed>,
    /// The person said yes to the tool here, so its answer is what they wait for.
    pub said_yes: bool,
    /// They picked another in it or opened it up, and it stays as it is.
    pub touched: bool,
}

pub enum State {
    Looking,
    Found(Box<Found>),
    Failed(SharedString),
    NoClone(NoClone),
}

/// The repository has no clone here to look the name up in.
pub struct NoClone {
    pub repo: murdock_core::config::RepoRef,
    /// What is looked up as soon as there is one.
    pub asked: Asked,
    /// What is being done about it.
    pub doing: Option<SharedString>,
    pub wrong: Option<SharedString>,
}

/// A name, and where it was pressed: the file, what it is a member of, and its place there.
#[derive(Clone)]
pub struct Asked {
    pub name: String,
    pub from: Option<String>,
    pub on: Option<String>,
    pub spot: Option<murdock_core::intel::peek::Spot>,
    /// The line it is on, or the one in its place where that was taken away.
    pub line: Option<u32>,
}

impl Asked {
    /// A name that was read in no file.
    pub fn of(name: &str) -> Asked {
        Asked { name: name.to_string(), from: None, on: None, spot: None, line: None }
    }
}

/// A place in a file, both counted from 1.
#[derive(Debug, Clone, PartialEq)]
pub struct At {
    pub path: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

pub struct Found {
    pub peeked: Peeked,
    pub searching: bool,
    pub body: Body,
    pub uses: Vec<murdock_core::intel::Mention>,
    /// Where it was pressed, where nothing was found and its file is on disk.
    pub place: Option<At>,
    /// What was asked, where nothing was found: a language that arrives may answer it.
    pub asked: Option<Asked>,
    pub tool: Option<Tool>,
    /// How it stands with the code of the library it is from, where that was not here.
    pub code: Option<Tool>,
}

/// Puts the question itself.
const TURN_ON: &str = "Turn on exact…";

/// How it stands with the language's own tool, where it has not answered.
pub enum Tool {
    /// It runs only after a yes, which is one for all of them. `open`: what that means is said in full.
    Asks {
        title: SharedString,
        repository: SharedString,
        /// The repositories it lies in, for which the yes is too.
        around: Vec<String>,
        /// The row of the person's own that it is.
        mine: Option<exact::Mine>,
        open: bool,
        wrong: Option<SharedString>,
    },
    /// `title`: which one the card waits for.
    Waits {
        title: SharedString,
        says: SharedString,
    },
    /// The library's code is fetched from `host` after one more press. `says`: what that tells whom.
    Offers {
        says: SharedString,
        host: SharedString,
        wrong: Option<SharedString>,
    },
    /// It answered when the person was at something else in the card.
    Found(SharedString, Box<Peeked>),
    Over(SharedString),
}

impl Found {
    /// The whole answer, to a card that shows declaration `pick` already: where that is still it, it stays as the
    /// person opened it up. Whether it did.
    pub fn finish(&mut self, pick: usize, mut whole: Found) -> bool {
        let place = |d: &Declaration| (d.path.clone(), d.line, d.rev.clone(), d.library.clone());
        let shown = self.peeked.found.get(pick);
        let stays = match (shown, whole.peeked.found.get_mut(pick)) {
            (Some(shown), Some(same)) if place(shown) == place(same) => {
                *same = Declaration { why: same.why, ..shown.clone() };
                whole.body = std::mem::take(&mut self.body);
                true
            }
            _ => false,
        };
        *self = whole;
        stays
    }

    /// What an answer says of code that one more press fetches, or that nobody may fetch.
    pub fn code_of(peeked: &Peeked) -> Option<Tool> {
        let offers = peeked.offers().map(|(says, want)| {
            let (says, host) = (says.into(), want.host().to_string().into());
            Tool::Offers { says, host, wrong: None }
        });
        offers.or_else(|| Some(Tool::Over(peeked.is_not_followed()?.into())))
    }

    /// Shows the answer with the library's code read. The tool is still offered only where that is no clear one.
    pub fn fill(&mut self, whole: Peeked, body: Body) {
        self.tool.take_if(|_| whole.tool.is_none());
        self.code = Found::code_of(&whole);
        self.peeked = whole;
        (self.body, self.place, self.asked) = (body, None, None);
    }

    /// The line on the tool, which is held back while the library's code may be the answer.
    fn tool_line(&self) -> Option<&Tool> {
        let is_held = matches!(self.code, Some(Tool::Waits { .. } | Tool::Found(..)));
        self.tool.as_ref().filter(|tool| !is_held || matches!(tool, Tool::Found(..)))
    }
}

impl Peek {
    pub fn looking(name: SharedString) -> Self {
        Self {
            name,
            state: State::Looking,
            pick: 0,
            scroll: ScrollHandle::new(),
            git: None,
            read: Arc::default(),
            pressed: None,
            said_yes: false,
            touched: false,
        }
    }

    fn waits_for(&self) -> String {
        match self.read.now() {
            (_, 0 | 1) => format!("Looking for {}…", self.name),
            (read, of) => format!("Looking for {} in {of} files, {read} read…", self.name),
        }
    }

    pub fn hold_place(&self, added: usize) {
        let o = self.scroll.offset();
        let added_above = px(added as f32 * DIFF_ROW_H);
        self.scroll.set_offset(point(o.x, o.y - added_above));
    }

    pub fn to_the_top(&self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// More of what it shows may still come.
    pub fn searches(&self) -> bool {
        match &self.state {
            State::Looking => true,
            State::Found(f) => f.searching,
            State::Failed(_) | State::NoClone(_) => false,
        }
    }

    fn uses(&self) -> usize {
        match &self.state {
            State::Found(f) => f.uses.len(),
            _ => 0,
        }
    }

    pub fn showing(&self) -> Option<&Declaration> {
        match &self.state {
            State::Found(f) => f.peeked.found.get(self.pick),
            _ => None,
        }
    }

    /// What the editor opens: the declaration that shows, else where it was pressed.
    pub fn place(&self) -> Option<At> {
        let State::Found(f) = &self.state else { return None };
        let Some(d) = self.showing() else { return f.place.clone() };
        let path = match &d.library {
            Some(l) => l.file.display().to_string(),
            None => d.path.clone(),
        };
        Some(At { path, line: Some(d.line), column: None })
    }
}

impl Peek {
    /// The tool of that title is what the card waits for.
    pub fn waits_for_tool(&self, of: &str) -> bool {
        let State::Found(shown) = &self.state else { return false };
        matches!(&shown.tool, Some(Tool::Waits { title, .. }) if title.as_ref() == of)
    }

    /// The language's own tool found it. The card fills in by itself only where it had nothing to show or the person
    /// said yes in it, and only while it `is_untouched`. Any other says so and is one press away.
    pub fn tell(&mut self, title: &str, exact: Peeked, body: Body, is_untouched: bool) {
        let is_untouched = is_untouched && !self.touched;
        let State::Found(shown) = &mut self.state else { return };
        let place = |d: &Declaration| (d.path.clone(), d.line, d.library.is_some());
        let is_same = shown.peeked.found.get(self.pick).map(place) == exact.found.first().map(place);
        if is_same {
            shown.tool = Some(Tool::Over(format!("{title}’s own tool says it is this one.").into()));
        } else if is_untouched && (self.said_yes || shown.peeked.is_empty()) {
            self.pick = 0;
            shown.peeked = Peeked { indexed: shown.peeked.indexed, ..exact };
            (shown.body, shown.tool, shown.code) = (body, None, None);
            (shown.place, shown.asked) = (None, None);
        } else {
            shown.tool =
                Some(Tool::Found(format!("{title}’s own tool says it is another.").into(), Box::new(exact)));
        }
    }
}

impl Peek {
    /// The person pressed to fetch while the repository was still being read. Nothing is fetched by itself before that.
    pub fn has_pressed(&self) -> bool {
        matches!(&self.state, State::Found(shown) if shown.searching && matches!(shown.code, Some(Tool::Waits { .. })))
    }

    /// The library it wants is being fetched, or the one it offered.
    pub fn waits_for_code(&mut self) {
        let State::Found(shown) = &mut self.state else { return };
        let offered = || shown.peeked.offers().map(|(_, want)| want);
        let Some(want) = shown.peeked.wants().or_else(offered) else { return };
        let says = format!("Fetching {} {} from {}…", want.package, want.version, want.host());
        shown.code = Some(Tool::Waits { title: want.package.clone().into(), says: says.into() });
    }

    /// `whole`: the same answer with that library's code read. It fills a card by itself as the tool's answer does, and
    /// what did not come is said where the wait was. `is_pressed`: the person asked for it in the card.
    pub fn tell_code(&mut self, whole: Peeked, body: Body, is_pressed: bool, is_untouched: bool) {
        let is_untouched = is_untouched && !self.touched;
        let State::Found(shown) = &mut self.state else { return };
        // The tool answered meanwhile, and its answer stays first.
        let Some(Tool::Waits { title, .. }) = &shown.code else { return };
        let missed = whole.library.as_ref();
        let failed = missed.and_then(|m| m.lock.as_ref()).and_then(|l| Some((l, l.failed.as_ref()?)));
        if let Some((lock, why)) = failed {
            let says = format!("The code of {} did not come: {why}.", lock.package);
            shown.code = Some(Tool::Over(says.into()));
            return;
        }
        let Some(library) = whole.found.first().and_then(|d| d.library.as_ref()) else {
            let says = match missed {
                Some(missed) => Unresolved { fetch: None, ..missed.clone() }.says(),
                None => format!("{title} was fetched, and does not declare it."),
            };
            shown.code = Some(Found::code_of(&whole).unwrap_or(Tool::Over(says.into())));
            // It is what the button in the card asks for now.
            shown.peeked.library = whole.library;
            return;
        };
        if is_untouched && (is_pressed || shown.peeked.is_empty()) {
            self.pick = 0;
            shown.fill(whole, body);
        } else {
            let says = match missed.is_some_and(|missed| missed.is_handed_on) {
                true => format!("{} has it from another library.", library.label()),
                false => format!("{} declares it.", library.label()),
            };
            shown.code = Some(Tool::Found(says.into(), Box::new(whole)));
        }
    }
}

pub fn colours(git: &Git, d: &Declaration) -> Body {
    let Some(text) = d.whole(git) else { return Vec::new() };
    let Some(lang) = d.lang else { return Vec::new() };
    let lines = highlight::highlight(lang, &text);
    d.text
        .iter()
        .enumerate()
        .map(|(i, line)| match lines.get(d.start as usize - 1 + i) {
            Some(h) if h.len == line.len() => h.spans.to_vec(),
            _ => Vec::new(),
        })
        .collect()
}

pub fn underline() -> HighlightStyle {
    HighlightStyle {
        underline: Some(UnderlineStyle { thickness: px(1.), color: None, wavy: false }),
        ..Default::default()
    }
}

/// How many letters of a line of code the card shows in a window `window_w` wide.
pub fn letters_in(window_w: f32, cx: &App) -> usize {
    let card = CARD_W.min(window_w - 2. * murdock_kit::popup::MARGIN);
    ((card - NUMBER_W - 3. * CODE_AIR) / f32::from(crate::change::ch_w(cx))).max(0.) as usize
}

pub fn card(t: &Theme, popup: &Popup, peek: &Peek, letters: usize, on: &Handler<Act>) -> AnyElement {
    let code = t.code();
    let body = match &peek.state {
        State::Looking => div()
            .flex()
            .items_center()
            .gap_2()
            .p_3()
            .text_color(t.text_muted)
            .child(spinner(t.text_muted))
            .child(select::label(peek.waits_for())),
        State::Failed(why) => {
            div().p_3().max_w(px(CARD_W)).text_color(t.text_muted).child(select::read(why.clone()))
        }
        State::NoClone(no) => no_clone(t, &peek.name, no, on),
        State::Found(f) if f.peeked.is_empty() => nothing(t, &peek.name, f, on),
        State::Found(f) => found(t, code, peek, f, letters, on),
    };
    popover(t, popup, body)
}

#[derive(Debug, Clone)]
pub enum Act {
    Pick(usize),
    Grow(Side),
    Open,
    Show,
    Use(usize),
    Folder,
    Clone,
    Close,
    /// Says in full what the tool is.
    Ask,
    /// The person's yes to it.
    Allow,
    /// What it found instead of what shows.
    Exact,
    /// The same of the library's code.
    Code,
    /// The person's yes to that code being fetched.
    Fetch,
}

const CARD_W: f32 = 660.;
/// Of a card that says a sentence.
const SAYS_W: f32 = 370.;
const CODE_H: f32 = 320.;
/// A line's number, and the air round it and the line.
const NUMBER_W: f32 = 44.;
const CODE_AIR: f32 = 12.;
const PART_H: f32 = 20.;
/// Of the row of the person's own tool, whole where it is a usual one.
const ROW_H: f32 = 160.;
/// So many letters of it fit there in the narrowest card.
const ROW_FITS: usize = 150;
/// Of a list longer than this, at least so many rows and half of the next one stay in sight.
const FEW: usize = 3;

/// What stands under the head. Its lists get lower where the window has little room, and at their lowest all of
/// it scrolls.
fn parts(all: impl IntoIterator<Item = Div>) -> crate::scroll::Area {
    crate::scroll::y(div().id("peek-parts").debug_selector(|| "peek-parts".into()))
        .flex()
        .flex_col()
        .min_h_0()
        .children(all)
}

/// `el` holds a list of `rows`, each `high`, that scrolls, and `rest` over it.
fn gives_way(el: Div, rows: usize, high: f32, rest: f32) -> Div {
    match rows > FEW {
        true => el.min_h(px(rest + (FEW as f32 + 0.5) * high)),
        false => el.flex_shrink_0(),
    }
}

fn press(id: &'static str, label: impl Into<SharedString>, act: Act, on: &Handler<Act>) -> crate::ui::Button {
    let on = on.clone();
    button(id, label).on_click(move |_: &ClickEvent, window, cx| {
        cx.stop_propagation();
        on(&act, window, cx)
    })
}

/// The name, and what closes the card.
fn name_and_close(t: &Theme, name: &SharedString, on: &Handler<Act>) -> Div {
    let name = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .font_family(mono())
        .text_color(t.text)
        .child(select::read(name.clone()));
    let close = press("peek-close", "Close", Act::Close, on).small().shortcut("back");
    div().flex().items_center().gap_2().child(name).child(close)
}

fn nothing(t: &Theme, name: &SharedString, f: &Found, on: &Handler<Act>) -> Div {
    let own = |code: &Tool| own_tool(t, code, true, Act::Code, on);
    // Nothing else is in it that would move when the code comes, or be pressed instead of what stood there.
    if let Some(code @ Tool::Waits { .. }) = &f.code {
        let says = div().p_3().flex().flex_col().gap_2().child(name_and_close(t, name, on)).child(own(code));
        return div().w(px(CARD_W)).max_w_full().child(says);
    }
    let uses = (!f.uses.is_empty()).then(|| usages(t, f, on)).flatten();
    let why = f.peeked.nothing.clone().unwrap_or_default();
    let editor = f.place.is_some().then(|| {
        press("peek-open", format!("Open in {}", crate::editor::picked().name), Act::Open, on).outlined()
    });
    let docs = f.peeked.library.as_ref().and_then(|miss| miss.docs.clone()).map(|url| {
        let tip = tells(&url);
        button("peek-docs", "Open docs").outlined().tooltip(tip).on_click(move |_: &ClickEvent, _, cx| {
            cx.stop_propagation();
            cx.open_url(&url);
        })
    });
    let fetch = f.code.as_ref().and_then(|code| fetch(code, on)).map(|fetch| fetch.outlined());
    let allow = f.tool_line().and_then(|tool| allow(tool, on));
    let ways = (fetch.is_some() || allow.is_some() || editor.is_some() || docs.is_some()).then(|| {
        let ways = div().flex().flex_wrap().items_center().gap_2().pt_1();
        ways.children(fetch).children(allow).children(editor).children(docs)
    });
    let is_new = |tool: &&Tool| !matches!(tool, Tool::Over(over) if nothing::says_already(&why, over));
    let tool = f.tool_line().filter(is_new).map(|tool| own_tool(t, tool, true, Act::Exact, on));
    let code = f.code.as_ref().map(own);
    let says = div()
        .p_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(name_and_close(t, name, on))
        .child(
            div()
                .debug_selector(|| "peek-why".into())
                .text_color(t.text_muted)
                .child(select::read_ticked(why)),
        )
        .children(code)
        .children(tool)
        .children(ways);
    let width = if uses.is_some() || f.code.is_some() { CARD_W } else { SAYS_W };
    let all = parts([says.flex_shrink_0()].into_iter().chain(uses));
    div().w(px(width)).max_w_full().min_h_0().flex().flex_col().child(all)
}

/// Which site a link to a library's docs leads to, and what that site learns.
fn tells(url: &str) -> SharedString {
    let site = url.split('/').nth(2).unwrap_or(url);
    format!("Opens {site}, which then sees the library’s name").into()
}

/// What is said of the language's own tool, or of a library's code. `alone`: nothing else was found. `show`: puts what it
/// found in the card.
fn own_tool(t: &Theme, tool: &Tool, alone: bool, show: Act, on: &Handler<Act>) -> Div {
    let line = || div().flex().items_center().gap_2().text_color(t.text_muted);
    let says = |says: SharedString| div().min_w_0().child(select::read(says));
    let el = match tool {
        Tool::Asks { title, around, mine, open: true, wrong, .. } => {
            let can = if alone { "may find it" } else { "can say which one is meant" };
            let asks = match mine {
                Some(_) => exact::asks(&format!("{title}’s own tool {can}."), around, mine.as_ref()),
                None => exact::asks_in_short(&crate::settings::exact_click(), around),
            };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .text_color(t.text_muted)
                .child(says(asks.into()))
                .children(mine.as_ref().map(|mine| row_of(t, mine)))
                .children(wrong.clone().map(|wrong| div().text_color(t.error).child(select::read(wrong))))
        }
        Tool::Asks { title, .. } => {
            let can = if alone { "may find it." } else { "can say which one is meant." };
            line()
                .child(says(format!("{title}’s own tool {can}").into()))
                .child(press("peek-ask", TURN_ON, Act::Ask, on).small())
        }
        Tool::Offers { says, wrong, .. } => {
            let words = div().flex_1().min_w_0().flex().flex_col().gap_1();
            let words = words.child(select::read_ticked(says.clone()));
            let wrong = wrong.clone().map(|wrong| div().text_color(t.error).child(select::read(wrong)));
            // Alone, it stands in the row of what can be done.
            let fetch =
                fetch(tool, on).filter(|_| !alone).map(|fetch| div().flex_none().child(fetch.small()));
            line().child(words.children(wrong)).children(fetch)
        }
        Tool::Waits { says: waits, .. } => line().child(spinner(t.text_muted)).child(says(waits.clone())),
        Tool::Found(found, _) => {
            let id = if matches!(show, Act::Code) { "peek-code" } else { "peek-exact" };
            line().child(says(found.clone())).child(press(id, "Show", show, on).small())
        }
        Tool::Over(over) => line().child(says(over.clone())),
    };
    el.debug_selector(|| "peek-tool".into())
}

/// All of the person's own row, in a box that stays low: the words over it and the button under it are read whatever is in
/// it. Where some of it may be out of sight, that is said.
fn row_of(t: &Theme, mine: &exact::Mine) -> Div {
    let parts = mine.says();
    let letters: usize = parts.iter().map(|(_, is)| is.chars().count()).sum();
    let all = parts.into_iter().map(|(what, is)| {
        let is = div().font_family(mono()).text_color(t.text).child(select::read(is.to_string()));
        div().flex().flex_col().flex_shrink_0().child(select::read(what)).child(is)
    });
    let rows = div().id("peek-row").debug_selector(|| "peek-row".into());
    let rows = crate::scroll::y(rows).hands_on().flex().flex_col().gap_1().max_h(px(ROW_H));
    let more = (letters > ROW_FITS).then(|| {
        let says =
            format!("It is {letters} letters long. Scroll in it to read all of it before you say yes.");
        div().debug_selector(|| "peek-row-more".into()).text_color(t.text).child(select::read(says))
    });
    div().flex().flex_col().gap_2().child(rows.type_size(Size::Meta).children(all)).children(more)
}

/// What fetches the code that the card offers, beside or under the words that say who is told what.
fn fetch(tool: &Tool, on: &Handler<Act>) -> Option<crate::ui::Button> {
    let Tool::Offers { host, .. } = tool else { return None };
    Some(press("peek-fetch", format!("Fetch from {host}"), Act::Fetch, on))
}

/// The yes itself, which stands only under what it means.
fn allow(tool: &Tool, on: &Handler<Act>) -> Option<crate::ui::Button> {
    let Tool::Asks { repository, around, mine, open: true, .. } = tool else { return None };
    let all: Vec<_> = std::iter::once(repository.to_string()).chain(around.iter().cloned()).collect();
    let all = murdock_core::text::some(&all, usize::MAX);
    let says = match mine {
        Some(_) => format!("Use exact {CLICK} in {all}"),
        None => format!("Turn on in {all}"),
    };
    Some(press("peek-allow", says, Act::Allow, on).outlined())
}

fn no_clone(t: &Theme, name: &SharedString, no: &NoClone, on: &Handler<Act>) -> Div {
    let says = format!(
        "{} is not cloned on this computer, and a name can only be followed in a clone.",
        no.repo.repo
    );
    let busy = no.doing.is_some();
    let ways = div()
        .flex()
        .items_center()
        .gap_2()
        .pt_1()
        .child(press("peek-folder", "Choose its folder", Act::Folder, on).outlined().disabled(busy))
        .child(press("peek-clone", "Clone", Act::Clone, on).outlined().disabled(busy))
        .children(no.doing.clone().map(|doing| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_color(t.text_muted)
                .child(spinner(t.text_muted))
                .child(select::label(doing))
        }));
    div()
        .p_3()
        .w(px(SAYS_W))
        .max_w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(name_and_close(t, name, on))
        .child(div().text_color(t.text_muted).child(select::read(says)))
        .child(ways)
        .children(no.wrong.clone().map(|wrong| div().text_color(t.error).child(select::read(wrong))))
}

fn found(t: &Theme, code: &Theme, peek: &Peek, f: &Found, letters: usize, on: &Handler<Act>) -> Div {
    let total = f.peeked.found.len() + f.peeked.more;
    let head = head(t, peek, total, f.searching, on).flex_shrink_0();
    let others = (f.peeked.found.len() > 1).then(|| match f.peeked.places.is_some() {
        true => places(t, f, peek.pick, on),
        false => candidates(t, f, peek.pick, on),
    });
    let shown = f.peeked.found.get(peek.pick).map(|d| excerpt(code, d, &f.body, &peek.scroll, letters, on));
    let code = f.code.as_ref().map(|code| (code, Act::Code));
    let lines = code.into_iter().chain(f.tool_line().map(|tool| (tool, Act::Exact)));
    let lines = lines.map(|(tool, show)| {
        div()
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .border_b_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .gap_2()
            .child(own_tool(t, tool, false, show, on))
            .children(allow(tool, on).map(|allow| div().flex().pb_1().child(allow)))
    });
    let all = parts(others.into_iter().chain(lines).chain(shown).chain(usages(t, f, on)));
    div().w(px(CARD_W)).max_w_full().min_h_0().flex().flex_col().child(head).child(all)
}

const USES_SHOWN: usize = 60;
const USES_H: f32 = 180.;
const USE_H: f32 = 22.;
const USES_HEAD_H: f32 = 27.;

fn uses_say(n: usize, files: usize) -> String {
    match n {
        0 => "No uses found".to_string(),
        _ => format!("{n} use{} in {files} file{}", plural(n), plural(files)),
    }
}

fn usages(t: &Theme, f: &Found, on: &Handler<Act>) -> Option<Div> {
    // Of what is declared on the spot no uses are looked for.
    let on_the_spot = f.peeked.found.iter().any(|d| d.kind == Kind::Variable);
    // An answer that goes by word lists its places as what it found.
    if (f.searching || on_the_spot || f.peeked.places.is_some()) && f.uses.is_empty() {
        return None;
    }
    let files = f.uses.iter().map(|m| m.path.as_str()).collect::<std::collections::BTreeSet<_>>().len();
    let says = uses_say(f.uses.len(), files);
    let rows = div().id("peek-uses").debug_selector(|| "peek-uses".into());
    let mut rows = crate::scroll::y(rows).hands_on().flex().flex_col().max_h(px(USES_H));
    for (i, m) in f.uses.iter().take(USES_SHOWN).enumerate() {
        let go = on.clone();
        rows = rows.child(
            div()
                .id(("peek-use", i))
                .flex()
                .items_center()
                .gap_2()
                .h(px(USE_H))
                .flex_shrink_0()
                .px_3()
                .type_size(Size::Meta)
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, select::keep_off)
                .hover(|s| s.bg(t.ghost_hover))
                .child(
                    div()
                        .w(px(220.))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(mono())
                        .text_color(t.text_muted)
                        .child(SharedString::from(tail(&format!("{}:{}", m.path, m.line), 34))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(mono())
                        .text_color(t.text)
                        .child(SharedString::from(m.text.clone())),
                )
                .child(div().flex_shrink_0().text_color(t.text_placeholder).child(m.shape.label()))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    go(&Act::Use(i), window, cx)
                }),
        );
    }
    if f.uses.len() > USES_SHOWN {
        rows = rows.child(div().px_3().py_1().typeset(t, Role::Meta).child(select::read(format!(
            "… and {} more — `{} intel uses {}` lists them all",
            f.uses.len() - USES_SHOWN,
            murdock_core::brand::CLI,
            f.peeked.name
        ))));
    }
    let title = div().h(px(USES_HEAD_H)).flex_shrink_0().flex().items_center().px_3();
    let el = div()
        .debug_selector(|| "peek-used".into())
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(t.border)
        .child(title.typeset(t, Role::Meta).child(select::label(says)))
        .child(rows);
    Some(gives_way(el, f.uses.len(), USE_H, USES_HEAD_H + 1.))
}

/// What the head says there is: the lists under it may be out of sight in a low window.
fn counts(declared: usize, uses: usize) -> Option<String> {
    let declared = (declared > 1).then(|| format!("{declared} declarations"));
    let uses = (uses > 0).then(|| format!("{uses} use{}", plural(uses)));
    let all: Vec<String> = declared.into_iter().chain(uses).collect();
    (!all.is_empty()).then(|| all.join(", "))
}

fn head(t: &Theme, peek: &Peek, total: usize, searching: bool, on: &Handler<Act>) -> Div {
    let showing = peek.showing();
    let what = match showing {
        Some(d) if d.kind == Kind::Word => d.qualified.clone().into(),
        Some(d) => SharedString::from(format!("{} {}", d.kind.label(), d.qualified)),
        None => peek.name.clone(),
    };
    let mut title = div().flex().items_center().gap_2().min_w_0().child(
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .font_family(mono())
            .text_color(t.text)
            .child(select::read(what)),
    );
    let answer = match &peek.state {
        State::Found(f) => Some(&f.peeked),
        _ => None,
    };
    if let Some((how, why)) = showing.zip(answer).map(|(d, answer)| how_says(d.how(), answer)) {
        let how = div().id("peek-how").debug_selector(|| "peek-how".into()).child(meta(t, how.label()));
        title = title.child(how.flex_shrink_0().tip(SharedString::from(why)));
    }
    // One place alone has no row that says why it is shown.
    let places = answer.and_then(|answer| answer.places.as_ref().map(|places| (places, answer)));
    let places = places.map(|(places, answer)| match answer.found.as_slice() {
        [only] if only.why != Why::Written => only.why.label().to_string(),
        _ => places.count(),
    });
    if let Some(says) = places.or_else(|| counts(total, peek.uses())) {
        title = title.child(div().debug_selector(|| "peek-counts".into()).child(meta(t, says)));
    }
    if let Some(url) = showing.and_then(|d| d.library.as_ref()).and_then(|l| l.docs.clone()) {
        let tip = tells(&url);
        title = title.child(button("peek-docs", "Docs").small().tooltip(tip).on_click(
            move |_: &ClickEvent, _, cx| {
                cx.stop_propagation();
                cx.open_url(&url);
            },
        ));
    }
    if showing.is_some_and(|d| d.library.is_none()) {
        title = title.child(press("peek-show", "Open", Act::Show, on).small());
    }
    if showing.is_some() {
        title = title
            .child(
                press("peek-open", format!("Open in {}", crate::editor::picked().name), Act::Open, on)
                    .small(),
            )
            .child(press("peek-close", "Close", Act::Close, on).small().shortcut("back"));
    }
    let mut head = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .px_3()
        .py_2()
        .min_w_0()
        .border_b_1()
        .border_color(t.border)
        .child(title);
    if let Some(d) = showing {
        let at = d.place();
        let tooltip = match &d.library {
            Some(l) => {
                let import = match l.import.is_empty() {
                    true => String::new(),
                    false => format!("{} · ", l.import),
                };
                let editor = crate::editor::picked().name;
                let came = l.fetched.as_ref().map(|from| {
                    let hash = if from.checked { "" } else { ", which has no hash of it" };
                    format!("From {} at the version of {}{hash} · ", from.registry, from.lock)
                });
                let came = came.unwrap_or_default();
                format!("{came}{import}{} — click to open it in {editor}", l.file.display())
            }
            None => format!("{at} — click to open it here"),
        };
        head = head.child(
            div()
                .id("peek-at")
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(mono())
                        .typeset(t, Role::Meta)
                        .child(select::read(short_place(d, PATH_CHARS)).pressed()),
                )
                .cursor_pointer()
                .hover(|s| s.text_color(t.text))
                .tip(SharedString::from(tooltip))
                .on_click({
                    let show = on.clone();
                    move |_: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        show(&Act::Show, window, cx)
                    }
                })
                .children(d.library.as_ref().and_then(|l| l.fetched.as_ref()).map(|from| {
                    let lock = from.lock.rsplit('/').next().unwrap_or(&from.lock);
                    let says =
                        if from.checked { format!("by {lock}") } else { format!("by {lock}, no hash") };
                    meta(t, says).flex_shrink_0()
                }))
                .children(searching.then(|| spinner(t.text_muted)))
                .children(searching.then(|| {
                    meta(
                        t,
                        match d.why {
                            Why::Exact => "still searching for its uses",
                            _ => "this file — still searching the repository",
                        },
                    )
                })),
        );
    }
    head
}

/// How it was found, and what that means.
fn how_says(how: How, answer: &Peeked) -> (How, String) {
    let says = match (how, &answer.places) {
        (How::Exact | How::Ready, _) => "The language’s own tool says it is this one.".to_string(),
        (How::ByName, _) => {
            "Found by its name, among what this project and its libraries declare.".to_string()
        }
        (How::ByWord, Some(places)) if !places.why.is_empty() => {
            format!("{} So these are the lines the word is written on.", places.why)
        }
        (How::ByWord, _) => "These are the lines the word is written on.".to_string(),
    };
    (how, says)
}

fn tail(path: &str, max: usize) -> String {
    if path.chars().count() <= max {
        return path.to_string();
    }
    let mut out = String::new();
    for part in path.rsplit('/') {
        if !out.is_empty() && out.chars().count() + part.chars().count() + 2 > max {
            return format!("…/{out}");
        }
        out = if out.is_empty() { part.to_string() } else { format!("{part}/{out}") };
    }
    out
}

/// Where it is, cut to fit. A library's name stays.
fn short_place(d: &Declaration, max: usize) -> String {
    let Some(library) = &d.library else { return tail(&d.place(), max) };
    let label = library.label();
    let room = max.saturating_sub(label.chars().count() + 3);
    // A stranger chose the file's name.
    format!("{label} › {}", tail(&format!("{}:{}", visible(&d.path), d.line), room))
}

const PATH_CHARS: usize = 64;
const CANDIDATE_H: f32 = 26.;

/// A row of what was found. One pressed is picked, and the picked one is shown.
fn listed(t: &Theme, id: (&'static str, usize), picked: bool, on: &Handler<Act>) -> crate::ui::Control {
    let (i, go) = (id.1, on.clone());
    let row = crate::ui::control(t, div().id(id));
    row.flex()
        .items_center()
        .h(px(CANDIDATE_H))
        .flex_shrink_0()
        .px_3()
        .type_size(Size::Meta)
        .cursor_pointer()
        .on_mouse_down(gpui::MouseButton::Left, select::keep_off)
        .when(picked, |r| r.bg(t.ghost_selected))
        .hover(|s| s.bg(t.ghost_hover))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            go(&if picked { Act::Show } else { Act::Pick(i) }, window, cx)
        })
}

/// `list` over the excerpt, with how many more there are.
fn under(t: &Theme, f: &Found, mut list: murdock_kit::scroll::Area) -> Div {
    if f.peeked.more > 0 {
        let rest = select::label(format!("… and {} more, not listed", f.peeked.more));
        list = list.child(div().flex_shrink_0().px_3().py_1().typeset(t, Role::Meta).child(rest));
    }
    let el = div().flex().flex_col().bg(t.surface).border_b_1().border_color(t.border).child(list);
    gives_way(el, f.peeked.found.len(), CANDIDATE_H, 1.)
}

fn candidates(t: &Theme, f: &Found, pick: usize, on: &Handler<Act>) -> Div {
    let mut list = crate::scroll::y(div().id("peek-cands")).hands_on().flex().flex_col();
    for (i, d) in f.peeked.found.iter().enumerate() {
        list = list.child(
            listed(t, ("peek-cand", i), i == pick, on)
                .gap_2()
                .child(div().w(px(58.)).flex_shrink_0().text_color(t.text_muted).child(d.kind.label()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_family(mono())
                        .text_color(t.text)
                        .child(SharedString::from(short_place(d, PATH_CHARS))),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_color(match d.why {
                            Why::Elsewhere | Why::LibraryWildcard => t.text_placeholder,
                            _ => t.text_accent,
                        })
                        .child(d.why.label()),
                ),
        );
    }
    under(t, f, list)
}

const PLACES_H: f32 = 5.5 * CANDIDATE_H;

/// The lines a word is written on, one of them picked. Why a line is worth a look stands behind it, where there is a why.
fn places(t: &Theme, f: &Found, pick: usize, on: &Handler<Act>) -> Div {
    let list = div().id("peek-places").debug_selector(|| "peek-places".into());
    let mut list = crate::scroll::y(list).hands_on().flex().flex_col().max_h(px(PLACES_H));
    for (i, d) in f.peeked.found.iter().enumerate() {
        let cut =
            || div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_family(mono());
        let line = d
            .text
            .get(d.line.saturating_sub(d.start) as usize)
            .map_or("", |line| start(line.trim(), LINE_MOST));
        let (place, line, why) = match d.why {
            Why::FileName => (d.path.clone(), "", Some(d.why.label())),
            Why::Written => (d.place(), line, None),
            Why::Made | Why::OtherSpelling => (d.place(), line, Some(d.why.label())),
            _ => (d.place(), line, Some(d.kind.label())),
        };
        list = list.child(
            listed(t, ("peek-place", i), i == pick, on)
                .gap_3()
                .child(cut().w(px(220.)).flex_shrink_0().text_color(t.text_muted).child(tail(&place, 31)))
                .child(cut().flex_1().text_color(t.text).child(line.to_string()))
                .children(why.map(|why| div().flex_shrink_0().text_color(t.text_muted).child(why))),
        );
    }
    under(t, f, list)
}

/// So many bytes of a line are drawn in a card. A minified file is one line.
const LINE_MOST: usize = 1000;

fn excerpt(
    code: &Theme,
    d: &Declaration,
    body: &Body,
    scroll: &ScrollHandle,
    letters: usize,
    on: &Handler<Act>,
) -> Div {
    let longest = d
        .text
        .iter()
        .map(|text| start(text, LINE_MOST).chars().map(murdock_kit::wrap::wide).sum::<usize>())
        .max()
        .unwrap_or(0);
    let mut lines = div().flex().flex_col().flex_shrink_0().min_w_full().py_1();
    for (i, text) in d.text.iter().enumerate() {
        let no = d.start as usize + i;
        let shown = start(text, LINE_MOST);
        let drawn = if shown.len() < text.len() { format!("{shown}…") } else { shown.to_string() };
        let styled = select::read(drawn).says(SharedString::from(text.clone()).into()).coloured(runs(
            code,
            shown,
            body.get(i),
        ));
        lines = lines.child(
            div()
                .flex()
                .items_center()
                .h(px(DIFF_ROW_H))
                .px(px(CODE_AIR))
                .gap(px(CODE_AIR))
                .whitespace_nowrap()
                .min_w_full()
                .when(no as u32 == d.line, |r| r.bg(code.ghost_selected))
                .child(
                    div()
                        .w(px(NUMBER_W))
                        .flex_shrink_0()
                        .text_color(code.line_number)
                        .child(SharedString::from(no.to_string())),
                )
                .child(div().flex_shrink_0().child(styled)),
        );
    }
    if d.more > 0 && d.room(Side::Below) == 0 {
        let go = on.clone();
        lines = lines.child(
            div()
                .id("peek-rest")
                .px_3()
                .py_1()
                .type_size(Size::Meta)
                .text_color(code.text_muted)
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, select::keep_off)
                .hover(|s| s.text_color(code.text))
                // pressed: it shows them.
                .child(SharedString::from(format!("… {} more line{}", d.more, plural(d.more))))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    go(&Act::Grow(Side::Below), window, cx)
                }),
        );
    }
    let runs_on = longest > letters;
    let foot = if runs_on { crate::scroll::ROOM } else { 0. };
    // Down to the line that declares it, which stands under its comment.
    let seen = (d.line.saturating_sub(d.start) as usize + 1).clamp(FEW, 7).min(d.text.len());
    let more = [Side::Above, Side::Below].into_iter().filter(|side| d.room(*side) > 0).count();
    div()
        .flex()
        .flex_col()
        .min_h(px(seen as f32 * DIFF_ROW_H + 8. + more as f32 * PART_H + foot))
        .overflow_hidden()
        .rounded_b_lg()
        .bg(code.editor)
        .debug_selector(|| "peek-excerpt".into())
        .children(show_more(code, d, Side::Above, on))
        .child(
            crate::scroll::both(div().id("peek-code").debug_selector(|| "peek-code".into()))
                .hands_on()
                .runs_on(runs_on)
                // A row, not the block a `div` is by default: a block child is laid out at the
                // width of its box, so the column of lines came out exactly as wide as the card
                // and there was never an offset to scroll sideways to. Its lines keep their height where the
                // box is lower, else there is none to scroll down to either.
                .flex()
                .items_start()
                .max_h(px(CODE_H))
                .track(scroll)
                .text_color(code.text)
                .font_family(mono())
                .type_size(Size::Code)
                .child(lines),
        )
        .children(show_more(code, d, Side::Below, on))
}

fn show_more(code: &Theme, d: &Declaration, side: Side, on: &Handler<Act>) -> Option<Stateful<Div>> {
    let room = d.room(side);
    if room == 0 {
        return None;
    }
    let (icon, word, id) = match side {
        Side::Above => (Icon::MoreAbove, "above", "peek-above"),
        Side::Below => (Icon::MoreBelow, "below", "peek-below"),
    };
    let go = on.clone();
    Some(
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .h(px(PART_H))
            .flex_shrink_0()
            .bg(code.surface)
            .when(side == Side::Above, |r| r.border_b_1().border_color(code.border))
            .when(side == Side::Below, |r| r.border_t_1().border_color(code.border))
            .type_size(Size::Meta)
            .text_color(code.text_muted)
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, select::keep_off)
            .hover(|s| s.bg(code.ghost_hover))
            .child(icon::draw(icon, code.text_muted).size(px(icon::SIZE_SM)))
            .child(SharedString::from(format!("Show {} {word}", room.min(STEP))))
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                go(&Act::Grow(side), window, cx)
            }),
    )
}

fn runs(code: &Theme, text: &str, tokens: Option<&Vec<Span>>) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(tokens) = tokens else { return Vec::new() };
    tokens
        .iter()
        .map(|s| (s.range(), s.token()))
        .take_while(|(r, _)| r.end <= text.len())
        .filter(|(r, _)| text.is_char_boundary(r.start) && text.is_char_boundary(r.end))
        .map(|(r, token)| (r, HighlightStyle { color: Some(code.syntax.of(token)), ..Default::default() }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, Context, Pixels, Render, TestAppContext, Window, size};
    use murdock_core::intel::exact::Says;
    use murdock_core::intel::{Lang, Mention, symbols::Shape};
    use proptest::prelude::*;

    #[test]
    fn uses_are_counted_in_words() {
        let says = [(0, 0), (1, 1), (3, 1), (3, 2)].map(|(n, files)| super::uses_say(n, files));
        assert_eq!(says, ["No uses found", "1 use in 1 file", "3 uses in 1 file", "3 uses in 2 files"]);
    }

    #[test]
    fn the_head_counts_what_is_under_it() {
        let says =
            [(1, 0), (0, 0), (4, 0), (1, 1), (5, 47)].map(|(declared, uses)| super::counts(declared, uses));
        let says = says.each_ref().map(|s| s.as_deref().unwrap_or(""));
        assert_eq!(says, ["", "", "4 declarations", "1 use", "5 declarations, 47 uses"]);
    }

    struct Page(Popup, Peek);

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            murdock_kit::edge::new_frame();
            let on: Handler<Act> = Arc::new(|_, _, _| {});
            let letters = letters_in(window.viewport_size().width.into(), cx);
            div().size_full().child(card(Theme::of(window), &self.0, &self.1, letters, &on))
        }
    }

    fn declared(n: usize, rows: usize) -> Declaration {
        Declaration {
            path: format!("src/twin{n}.rs"),
            qualified: "fetch_total".into(),
            kind: Kind::Function,
            lang: Lang::named("rust"),
            line: 7.min(rows as u32),
            start: 1,
            text: (0..rows).map(|i| format!("// {i}")).collect(),
            more: 0,
            lines: rows + 40,
            why: Why::SameFile,
            library: None,
            rev: None,
        }
    }

    fn tool_that(does: usize) -> Option<Tool> {
        let asks = |open, wrong| Tool::Asks {
            title: "Java".into(),
            repository: "a-long-repository-name".into(),
            around: vec!["the-one-it-lies-in".into()],
            mine: None,
            open,
            wrong,
        };
        match does {
            0 => None,
            1 => Some(asks(false, None)),
            2 => Some(asks(true, Some("The settings could not be written".into()))),
            _ => Some(Tool::Waits {
                title: "Java".into(),
                says: "Java’s own tool is reading the project, which takes a while".into(),
            }),
        }
    }

    fn found_with(declared_in: usize, rows: usize, uses: usize) -> Peek {
        let mention = |line| Mention {
            path: "src/added.rs".into(),
            line,
            symbol: None,
            text: "fetch_total(&[1])".into(),
            shape: Shape::Call,
            in_changed_file: true,
        };
        let peeked = Peeked::partial("fetch_total", (0..declared_in).map(|n| declared(n, rows)).collect());
        let uses = (0..uses as u32).map(mention).collect();
        let found = Found {
            peeked,
            searching: false,
            body: Vec::new(),
            uses,
            place: None,
            asked: None,
            tool: None,
            code: None,
        };
        Peek { state: State::Found(Box::new(found)), ..Peek::looking("fetch_total".into()) }
    }

    /// Its uses are looked for while the person opens it up.
    #[test]
    fn a_card_that_was_opened_up_stays_so_when_the_rest_comes() {
        let Peek { state: State::Found(mut shown), .. } = found_with(2, 3, 0) else { unreachable!() };
        let grown = Declaration { text: vec!["// more".into(); 20], ..declared(1, 3) };
        shown.searching = true;
        shown.peeked.found[1] = grown.clone();
        shown.body = vec![Vec::new(); 20];
        let whole = |declared_in| match found_with(declared_in, 3, 4).state {
            State::Found(found) => *found,
            _ => unreachable!(),
        };
        assert!(shown.finish(1, whole(3)));
        assert_eq!((shown.searching, shown.uses.len(), shown.peeked.found.len()), (false, 4, 3));
        assert_eq!((&shown.peeked.found[1], shown.body.len()), (&grown, 20));
        let mut other = whole(3);
        other.peeked.found[1].line += 1;
        assert!(!shown.finish(1, other));
        assert_eq!((shown.peeked.found[1].text.len(), shown.body.len()), (3, 0));
    }

    /// How many declarations there are, the rows of each, the uses, and what the language's own tool does.
    /// The last: how many letters its longest line has.
    type Looks = (usize, usize, usize, usize, usize);
    /// The window's width and height, and how far into each the name is pressed.
    type Pressed = (f32, f32, f32, f32);

    /// The law of the look-up card (the walk of 2026-12-23: its uses were drawn over the code under it): wherever
    /// a name is pressed, in a window of any size, the card is inside the window and all it shows inside the card.
    /// Its lists give way first, and never to nothing.
    #[gpui::test]
    fn the_card_holds_what_it_shows(cx: &mut TestAppContext) {
        let looks = (0..=8usize, 1..=24usize, prop_oneof![0..5usize, 5..90usize], 0..4usize, 0..200usize);
        let at = (500f32..1600., 420f32..1000., 0f32..=1., 0f32..=1.);
        let mut runner = prop::test_runner::TestRunner::new(ProptestConfig {
            cases: 96,
            failure_persistence: None,
            ..Default::default()
        });
        let cx = std::cell::RefCell::new(cx);
        let law = |((declared_in, rows, uses, tool, long), (w, h, x, y)): (Looks, Pressed)| {
            let mut cx = cx.borrow_mut();
            let page = |_: &mut Window, cx: &mut Context<Page>| {
                let pressed = point(px(w * x), px(h * y));
                let mut peek = found_with(declared_in, rows, uses);
                if let State::Found(found) = &mut peek.state {
                    found.tool = tool_that(tool);
                    found.peeked.found.iter_mut().for_each(|d| d.text[0] = "x".repeat(long));
                }
                Page(Popup::open(pressed.into(), cx), peek)
            };
            let (page, cx) = cx.add_window_view(page);
            cx.simulate_resize(size(px(w), px(h)));
            cx.run_until_parked();
            let slack = px(0.6);
            let inside = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                a.left() >= b.left() - slack
                    && a.right() <= b.right() + slack
                    && a.top() >= b.top() - slack
                    && a.bottom() <= b.bottom() + slack
            };
            let window = Bounds { origin: point(px(0.), px(0.)), size: size(px(w), px(h)) };
            let card = cx.debug_bounds("popover").expect("it is up");
            prop_assert!(inside(card, window), "{card:?} in {window:?}");
            let parts = cx.debug_bounds("peek-parts").expect("something is found");
            prop_assert!(inside(parts, card), "{parts:?} in {card:?}");
            prop_assert!(parts.size.height >= px(60.), "{parts:?}");
            prop_assert_eq!(cx.debug_bounds("button peek-allow").is_some(), tool == 2);
            // Its uses may be further down: how many there are is always seen.
            let counts = cx.debug_bounds("peek-counts");
            prop_assert_eq!(counts.is_some(), declared_in > 1 || declared_in == 1 && uses > 0);
            prop_assert!(
                counts.is_none_or(|c| inside(c, card) && c.bottom() <= parts.top() + slack),
                "{counts:?}"
            );
            let mut bar = 0.;
            if let Some(code) = cx.debug_bounds("peek-code") {
                prop_assert!(code.size.height >= px(rows.min(FEW) as f32 * DIFF_ROW_H), "{code:?}");
                let hidden = px(rows as f32 * DIFF_ROW_H) - code.size.height;
                let reached = page.read_with(cx, |p, _| p.1.scroll.max_offset().y);
                prop_assert!(reached >= hidden, "{reached:?} of {hidden:?}");
                let under = cx.debug_bounds("peek-excerpt").unwrap().bottom() - code.bottom();
                // Under both stands what shows more of the file, and the bar where a line runs on. One that fits to
                // half a pixel may have it or not.
                bar = f32::from(under) - PART_H;
                let wide = NUMBER_W
                    + 3. * CODE_AIR
                    + long as f32 * f32::from(cx.update(|_, cx| crate::change::ch_w(cx)));
                let runs_on = px(wide) - code.size.width;
                let is = |room: f32| (bar - room).abs() < 0.6;
                let right = match runs_on.abs() < slack {
                    true => is(0.) || is(crate::scroll::ROOM),
                    false => is(if runs_on > px(0.) { crate::scroll::ROOM } else { 0. }),
                };
                prop_assert!(right, "{under:?} under {long} letters in {code:?}");
                let across = page.read_with(cx, |p, _| p.1.scroll.max_offset().x) > px(0.);
                prop_assert!(
                    runs_on.abs() < slack || across == (runs_on > px(0.)),
                    "{long} letters in {code:?}"
                );
            }
            if let Some(list) = cx.debug_bounds("peek-uses").filter(|_| uses > 0) {
                prop_assert!(list.size.height >= px(uses.min(FEW) as f32 * USE_H), "{list:?}");
                // The card has the room over the name or under it, and all of it at its lowest takes so much, with the
                // bar under a long line. Where there is less, the wheel gets to the rest.
                let margin = murdock_kit::popup::MARGIN;
                let room = (h * y.max(1. - y)).min(h - margin) - margin;
                let least = if tool == 0 && declared_in == 1 && rows <= FEW { 250. } else { 455. };
                let roomy = tool != 2 && room >= least + bar - 0.1;
                prop_assert!(!roomy || inside(list, parts), "{list:?} in {parts:?}");
            }
            // The wheel alone gets to the end of it, wherever the pointer is.
            for _ in 0..8 {
                let delta = gpui::ScrollDelta::Pixels(point(px(0.), px(-5000.)));
                let position = parts.center();
                cx.simulate_event(gpui::ScrollEvent { position, delta, ..Default::default() });
                cx.run_until_parked();
            }
            if let Some(used) = cx.debug_bounds("peek-used").filter(|_| uses > 0) {
                prop_assert!(
                    used.bottom() <= parts.bottom() + slack,
                    "{used:?} in {parts:?} after the wheel"
                );
            }
            cx.update(|window, _| window.remove_window());
            Ok(())
        };
        // Half of a window 910 high, and a bar: the list ended 10 px under what shows (2026-12-29).
        law(((4, 7, 5, 1, 62), (500.0, 909.5723, 0.0, 0.4901828))).unwrap();
        // The least room in which all of it is seen, with a bar and without.
        for (looks, room) in [((4, 7, 5, 1), 455.), ((1, 3, 5, 0), 250.)] {
            for (long, bar) in [(0, 0.), (199, crate::scroll::ROOM)] {
                let (declared_in, rows, uses, tool) = looks;
                let h = 2. * (room + bar + murdock_kit::popup::MARGIN);
                law(((declared_in, rows, uses, tool, long), (500., h, 0., 0.5))).unwrap();
            }
        }
        // A line that fits to half a pixel.
        law(((1, 1, 0, 0, 68), (585.7238, 420., 0., 0.))).unwrap();
        runner.run(&(looks, at), law).unwrap();
    }

    /// The same law for the places of a word: long paths, long lines and reasons are cut, and a list that is longer
    /// than its room says so by a half row and scrolls to its end.
    #[gpui::test]
    fn the_card_holds_the_places_of_a_word(cx: &mut TestAppContext) {
        for (n, reason) in [
            (1, Why::FileName),
            (1, Why::Written),
            (2, Why::OtherSpelling),
            (5, Why::Made),
            (24, Why::Written),
        ] {
            for (w, h) in [(520., 440.), (1440., 900.)] {
                let mut peek = found_with(n, 12, 0);
                let State::Found(found) = &mut peek.state else { unreachable!() };
                for (ix, d) in found.peeked.found.iter_mut().enumerate() {
                    d.path = format!("packages/a-long-name/of-another/{}/file{ix}.zzz", "deep/".repeat(ix));
                    (d.kind, d.lang) = (Kind::Word, None);
                    d.why = if ix == 0 { reason } else { Why::Written };
                    d.text.iter_mut().for_each(|line| *line = "let fetch_total = of(all) ".repeat(9));
                }
                let why = "It is not read.".to_string();
                found.peeked.places =
                    Some(murdock_core::intel::word::Places { places: 1200, files: 40, why });
                found.peeked.more = 1200 - n;
                let (_, cx) = cx.add_window_view(|_, cx| {
                    Page(Popup::open(point(px(w * 0.6), px(h * 0.7)).into(), cx), peek)
                });
                cx.simulate_resize(size(px(w), px(h)));
                cx.run_until_parked();
                let card = cx.debug_bounds("popover").unwrap();
                let within = |what: Bounds<Pixels>| {
                    let slack = px(0.6);
                    what.left() >= card.left() - slack && what.right() <= card.right() + slack
                };
                assert!(card.left() >= px(0.) && card.right() <= px(w) && card.bottom() <= px(h), "{card:?}");
                for part in ["peek-how", "peek-counts", "peek-parts"] {
                    let part = cx.debug_bounds(part).expect(part);
                    assert!(within(part), "{part:?} in {card:?}");
                }
                assert!(cx.debug_bounds("peek-used").is_none(), "its uses are the places");
                let list = cx.debug_bounds("peek-places");
                assert_eq!(list.is_some(), n > 1);
                if let Some(list) = list {
                    assert!(
                        within(list) && list.size.height >= px(n.min(FEW) as f32 * CANDIDATE_H),
                        "{list:?}"
                    );
                    assert!(list.size.height <= px(PLACES_H + 0.6), "{list:?}");
                }
                cx.update(|window, _| window.remove_window());
            }
        }
    }

    fn said(why: &str, uses: usize, place: Option<At>) -> Peek {
        let mut peek = found_with(0, 1, uses);
        if let State::Found(f) = &mut peek.state {
            f.peeked.nothing = Some(why.into());
            f.place = place;
        }
        peek
    }

    /// A card that found nothing: its reason is all in it however long it is, and it opens the place pressed, or
    /// has no such button where the file is not on disk.
    #[gpui::test]
    fn a_card_that_found_nothing_says_why_and_opens_the_place(cx: &mut TestAppContext) {
        let pressed = At { path: "src/app.ts".into(), line: Some(12), column: Some(9) };
        let long = "The library `@acme/a-rather-long-name` is not installed here. To get it: npm install";
        for (why, uses, place) in [
            ("`Promise` is built into TypeScript, so no file here declares it", 0, Some(pressed.clone())),
            (long, 0, Some(pressed)),
            (long, 6, None),
        ] {
            let peek = said(why, uses, place.clone());
            assert_eq!(peek.place(), place);
            let (_, cx) =
                cx.add_window_view(|_, cx| Page(Popup::open(point(px(300.), px(200.)).into(), cx), peek));
            cx.simulate_resize(size(px(900.), px(700.)));
            cx.run_until_parked();
            let card = cx.debug_bounds("popover").unwrap();
            let line = cx.debug_bounds("peek-why").unwrap();
            assert!(line.left() > card.left() && line.right() < card.right(), "{line:?} in {card:?}");
            assert!(line.top() > card.top() && line.bottom() < card.bottom(), "{line:?} in {card:?}");
            let opens = cx.debug_bounds("button peek-open");
            assert_eq!(opens.is_some(), place.is_some());
            assert!(
                opens.is_none_or(|b| b.top() >= line.bottom() && b.bottom() < card.bottom()),
                "{opens:?}"
            );
            cx.update(|window, _| window.remove_window());
        }
    }

    /// The law of a tool's late answer: what a person is reading is changed under them only where nothing was found
    /// or they said yes in this card, and never once they touched it. It is always said, and one press away.
    #[test]
    fn a_late_answer_changes_only_a_card_that_waited_for_it() {
        for declared_in in 0..3usize {
            for case in 0..16u8 {
                let [said_yes, touched, selects, same] = [1, 2, 4, 8].map(|bit| case & bit != 0);
                let mut peek = found_with(declared_in, 3, 2);
                (peek.said_yes, peek.touched) = (said_yes, touched);
                let first = if same { declared(0, 3) } else { declared(9, 3) };
                let exact =
                    Peeked { found: vec![first.clone()], ..Peeked::partial("fetch_total", Vec::new()) };
                peek.tell("Java", exact, Vec::new(), !selects);
                let State::Found(shown) = &peek.state else { unreachable!() };
                let may_change = !touched && !selects && (said_yes || declared_in == 0);
                let is_shown_already = same && declared_in > 0;
                match &shown.tool {
                    None => assert!(may_change && !is_shown_already && shown.peeked.found == [first]),
                    Some(Tool::Over(_)) => {
                        assert!(is_shown_already && shown.peeked.found.len() == declared_in)
                    }
                    Some(Tool::Found(_, exact)) => {
                        assert!(!may_change && !is_shown_already && exact.found == [first]);
                        assert_eq!(shown.peeked.found.len(), declared_in);
                    }
                    Some(_) => panic!("it answered"),
                }
            }
        }
    }

    /// `found` by its name alone, in a file that imports it from a library whose code is not here.
    fn wants_code(found: usize) -> Peek {
        let mut peek = of_a_project("a-made-up-library", found);
        peek.waits_for_code();
        peek
    }

    /// The same before anybody fetches it, in the project `@acme/app`.
    fn of_a_project(library: &str, found: usize) -> Peek {
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git").arg("init").arg("-q").arg(dir.path()).status().unwrap();
        let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
        write("a.ts", &format!("import {{ fetch_total }} from \"{library}\";\n"));
        write("package.json", "{\n  \"name\": \"@acme/app\"\n}\n");
        let lock = r#"{"lockfileVersion":3,"packages":{"node_modules/LIBRARY":{"version":"1.2.3",
            "resolved":"https://registry.npmjs.org/LIBRARY/-/library-1.2.3.tgz",
            "integrity":"sha512-z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg=="}}}"#;
        write("package-lock.json", &lock.replace("LIBRARY", library));
        let git = Git::open(dir.path()).unwrap();
        let near = murdock_core::intel::peek::near(&git, "a.ts", "fetch_total", None, None, 3);
        let mut peek = found_with(found, 3, 2);
        let State::Found(shown) = &mut peek.state else { unreachable!() };
        shown.peeked.found.iter_mut().for_each(|d| d.why = Why::Elsewhere);
        (shown.peeked.library, shown.peeked.nothing) = (near.library, near.nothing);
        shown.tool = tool_that(1);
        shown.code = Found::code_of(&shown.peeked);
        assert!(shown.peeked.wants().is_some() != shown.peeked.offers().is_some(), "{:?}", shown.peeked);
        peek
    }

    /// A press while the repository is still being read is kept for the whole answer, which the fetch goes on with.
    #[test]
    fn a_press_before_the_whole_answer_is_kept_for_it() {
        for (searching, is_pressed) in [(true, true), (true, false), (false, true)] {
            let mut peek = of_a_project("@acme/library", 0);
            let State::Found(shown) = &mut peek.state else { unreachable!() };
            shown.searching = searching;
            if is_pressed {
                peek.waits_for_code();
            }
            assert_eq!(peek.has_pressed(), searching && is_pressed);
        }
    }

    fn of_a_library(n: usize) -> Declaration {
        let library = murdock_core::intel::deps::Library {
            package: "a-made-up-library".into(),
            version: Some("1.2.3".into()),
            group: None,
            ecosystem: "npm".into(),
            file: "index.d.ts".into(),
            home: "a-made-up-library".into(),
            import: String::new(),
            docs: None,
            fetched: None,
        };
        Declaration { library: Some(Box::new(library)), why: Why::Library, ..declared(n, 3) }
    }

    /// The law of a library's code that comes late: the same as of a tool's answer. What is said of the tool waits for
    /// it, and is not said at all beside one clear answer.
    #[test]
    fn a_library_s_code_changes_only_a_card_that_has_nothing_to_show() {
        for (found, came, touched, selects) in
            (0..3).flat_map(|a| (0..3).flat_map(move |b| (0..4).map(move |c| (a, b, c & 1 != 0, c & 2 != 0))))
        {
            let mut peek = wants_code(found);
            peek.touched = touched;
            let State::Found(shown) = &peek.state else { unreachable!() };
            assert!(shown.tool_line().is_none(), "the question waits");
            let mut whole = shown.peeked.clone();
            match came {
                0 => whole.did_not_come("there is no network".into()),
                _ => {
                    whole.found = (0..came).map(of_a_library).collect();
                    (whole.library, whole.nothing) = (None, None);
                    whole.tool = (came > 1).then(|| Says::Asks {
                        title: "Java".into(),
                        around: Vec::new(),
                        mine: None,
                    });
                }
            }
            peek.tell_code(whole, Vec::new(), false, !selects);
            let State::Found(shown) = &peek.state else { unreachable!() };
            let fills = came > 0 && found == 0 && !touched && !selects;
            assert_eq!(shown.peeked.found.len(), if fills { came } else { found });
            match &shown.code {
                None => assert!(fills),
                Some(Tool::Over(says)) => {
                    assert_eq!(
                        says.as_ref(),
                        "The code of a-made-up-library did not come: there is no network."
                    );
                    assert!(came == 0);
                }
                Some(Tool::Found(says, whole)) => {
                    assert_eq!(says.as_ref(), "a-made-up-library 1.2.3 declares it.");
                    assert!(came > 0 && !fills && whole.found.len() == came);
                }
                Some(_) => panic!("it is over"),
            }
            assert_eq!(shown.tool_line().is_some(), came == 0 || fills && came > 1);
        }
    }

    /// While the code is on its way the card holds that line alone, so that nothing in it is pressed by mistake once
    /// more is known. What did not come is said with all the rest, and still no yes stands there by itself.
    #[gpui::test]
    fn a_card_that_waits_for_code_says_that_alone(cx: &mut TestAppContext) {
        for waits in [true, false] {
            let mut peek = wants_code(0);
            if !waits {
                let State::Found(shown) = &peek.state else { unreachable!() };
                let mut whole = shown.peeked.clone();
                whole.did_not_come("there is no network".into());
                peek.tell_code(whole, Vec::new(), false, true);
            }
            let (_, cx) =
                cx.add_window_view(|_, cx| Page(Popup::open(point(px(90.), px(30.)).into(), cx), peek));
            cx.simulate_resize(size(px(1000.), px(700.)));
            cx.run_until_parked();
            assert!(cx.debug_bounds("peek-tool").is_some() && cx.debug_bounds("button peek-close").is_some());
            for part in ["peek-why", "peek-used", "button peek-ask"] {
                assert_eq!(cx.debug_bounds(part).is_none(), waits, "{part}");
            }
            assert!(cx.debug_bounds("button peek-allow").is_none());
            cx.update(|window, _| window.remove_window());
        }
    }

    /// Where nothing says whose a name is, the card says who would be told it, and one button is the yes. It stands in
    /// one place while the code comes, and what comes after that press fills the card.
    #[gpui::test]
    fn a_library_that_is_asked_for_has_one_button(cx: &mut TestAppContext) {
        for found in [0, 1] {
            let mut peek = of_a_project("@acme/library", found);
            let State::Found(shown) = &peek.state else { unreachable!() };
            let Some(Tool::Offers { says, host, .. }) = &shown.code else { panic!("it is offered") };
            assert_eq!(host.as_ref(), "registry.npmjs.org");
            let whom = "registry.npmjs.org would see its name, and it begins like this project’s own. Your yes holds \
                        for @acme in this project.";
            assert_eq!(says.as_ref(), whom);
            peek.waits_for_code();
            let State::Found(shown) = &peek.state else { unreachable!() };
            let Some(Tool::Waits { says, .. }) = &shown.code else { panic!("it is fetched") };
            assert_eq!(says.as_ref(), "Fetching @acme/library 1.2.3 from registry.npmjs.org…");
            let mut whole = shown.peeked.clone();
            (whole.found, whole.library, whole.nothing) = (vec![of_a_library(0)], None, None);
            peek.tell_code(whole, Vec::new(), true, true);
            let State::Found(shown) = &peek.state else { unreachable!() };
            assert!(shown.code.is_none() && shown.peeked.found[0].library.is_some(), "it fills the card");
            let peek = of_a_project("@acme/library", found);
            let (_, cx) =
                cx.add_window_view(|_, cx| Page(Popup::open(point(px(90.), px(30.)).into(), cx), peek));
            cx.simulate_resize(size(px(1000.), px(700.)));
            cx.run_until_parked();
            assert!(cx.debug_bounds("button peek-fetch").is_some() && cx.debug_bounds("peek-tool").is_some());
            cx.update(|window, _| window.remove_window());
        }
    }

    /// The shell said, after the wait began, that nobody may be told by itself: the wait turns into the question.
    #[test]
    fn a_wait_may_turn_into_the_question() {
        let mut peek = wants_code(0);
        let asks = of_a_project("@acme/library", 0);
        let State::Found(asked) = &asks.state else { unreachable!() };
        peek.tell_code(asked.peeked.clone(), Vec::new(), false, true);
        let State::Found(shown) = &peek.state else { unreachable!() };
        assert!(matches!(shown.code, Some(Tool::Offers { .. })) && shown.peeked.asks_for().is_some());
    }

    #[test]
    fn a_card_waits_for_one_tool() {
        let mut peek = found_with(0, 1, 0);
        assert!(!peek.waits_for_tool("Java"));
        if let State::Found(found) = &mut peek.state {
            found.tool = tool_that(3);
        }
        assert!(peek.waits_for_tool("Java") && !peek.waits_for_tool("Angular"));
    }

    /// Whatever the row of the person's own tool holds, the words over it and the yes under it are in sight.
    #[gpui::test]
    fn a_long_row_leaves_the_warning_and_the_yes_in_sight(cx: &mut TestAppContext) {
        let mine = |runs: String, settings: Option<String>| exact::Mine {
            language: "tally".into(),
            row: "0123456789abcdef".into(),
            runs,
            settings,
            besides: None,
        };
        let many = "a ".repeat(4500);
        for (runs, settings) in
            [("tally lsp".into(), None), ("x".repeat(9000), None), (many.clone(), Some(many))]
        {
            let is_usual = runs == "tally lsp";
            for found in [0, 1] {
                let mut peek = found_with(found, 1, 0);
                let State::Found(shown) = &mut peek.state else { unreachable!() };
                shown.tool = tool_that(2);
                let Some(Tool::Asks { mine: row, wrong, .. }) = &mut shown.tool else { unreachable!() };
                (*row, *wrong) = (Some(mine(runs.clone(), settings.clone())), None);
                let (_, cx) =
                    cx.add_window_view(|_, cx| Page(Popup::open(point(px(90.), px(30.)).into(), cx), peek));
                cx.simulate_resize(size(px(1000.), px(700.)));
                cx.run_until_parked();
                let mut at = |part| cx.debug_bounds(part).unwrap_or_else(|| panic!("no {part}"));
                let (row, yes, all) = (at("peek-row"), at("button peek-allow"), at("peek-tool"));
                assert!(row.size.height <= px(ROW_H) && yes.top() >= row.bottom(), "{row:?} {yes:?}");
                assert!(yes.bottom() <= px(700.) && all.top() >= px(0.) && row.top() - all.top() > px(40.));
                assert!(!is_usual || row.size.height < px(ROW_H), "a usual one is whole");
                assert_eq!(cx.debug_bounds("peek-row-more").is_none(), is_usual);
                cx.update(|window, _| window.remove_window());
            }
        }
    }

    /// Any other card is lower than what is on it where it must be, and all of that can be scrolled to.
    #[gpui::test]
    fn a_card_with_no_room_scrolls(cx: &mut TestAppContext) {
        struct High(Popup);
        impl Render for High {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                murdock_kit::edge::new_frame();
                let body = div().w(px(200.)).h(px(900.)).debug_selector(|| "body".into());
                div().size_full().child(popover(Theme::of(window), &self.0, body))
            }
        }
        let (_, cx) = cx.add_window_view(|_, cx| High(Popup::open(point(px(90.), px(300.)).into(), cx)));
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.run_until_parked();
        let card = cx.debug_bounds("popover").unwrap();
        assert!(card.top() >= px(0.) && card.bottom() <= px(600.), "{card:?}");
        let way = gpui::ScrollDelta::Pixels(point(px(0.), px(-5000.)));
        cx.simulate_event(gpui::ScrollEvent { position: card.center(), delta: way, ..Default::default() });
        cx.run_until_parked();
        let end = cx.debug_bounds("body").unwrap().bottom();
        assert!((end - card.bottom()).abs() < px(1.), "{end:?} in {card:?}");
    }
}
