//! One question about a name, for the window, the command line and the phone alike: the language's own tool
//! (`intel::exact`) and what the index finds (`intel::peek`) are asked at once, and the first is worth a short wait.
//!
//! What was shown stays: an exact answer that comes after `first` gave another is not used. Where our own answer is
//! nothing, or several that nothing tells apart, it says how it stands with the tool (`Peeked::tool`), and whoever waits
//! for that asks `late`. While the tool still reads the project it says so of any answer that is not the tool's.

use std::time::{Duration, Instant};

use super::deps::Want;
use super::deps::plain;
use super::exact::{self, Question, Says, Waiting};
use super::index::{Index, Mention};
use super::lang::Lang;
use super::peek::{self, Declaration, LINES, Peeked, Spot};
use super::symbols::Shape;
use super::word::{self, Written};
use crate::git::Git;

/// How long the exact answer is waited for, from the click on.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// While there is another answer to show.
    pub with: Duration,
    /// While there is none.
    pub without: Duration,
}

impl Patience {
    /// Somebody looks at a card. A tool that has yet to start answers in 50 to 210 ms, and one that runs in 1.
    pub const CARD: Patience =
        Patience { with: Duration::from_millis(300), without: Duration::from_millis(2000) };
    /// The answer is shown once.
    pub const ONCE: Patience = Patience { with: Duration::from_secs(3), without: Duration::from_secs(3) };
}

/// The name that was pressed, and where.
#[derive(Debug, Clone)]
pub struct Pressed {
    pub name: String,
    pub from: Option<String>,
    /// What it was reached through (`peek::receiver_path`).
    pub on: Option<String>,
    pub spot: Option<Spot>,
    /// The version of `from` that was read, or the file on disk.
    pub rev: Option<String>,
    pub lines: usize,
}

impl Pressed {
    /// A name with nothing known of where it was pressed.
    pub fn named(name: &str, from: Option<&str>) -> Pressed {
        let from = from.map(str::to_string);
        Pressed { name: name.to_string(), from, on: None, spot: None, rev: None, lines: LINES }
    }

    /// Pressed on `line` of the file it is from, at `column`, both from 1. With none it is where the line reaches it
    /// through something, as in `const total = cart.total()`, or else where the line first has it.
    pub fn at(mut self, git: &Git, line: u32, column: Option<usize>) -> Pressed {
        let read = |path: &String| match &self.rev {
            Some(rev) => git.show_file(Some(rev), path).ok(),
            None => plain::source(&git.root().join(path)),
        };
        let text = self.from.as_ref().and_then(read).unwrap_or_default();
        let Some(said) = line.checked_sub(1).and_then(|at| text.split('\n').nth(at as usize)) else {
            return self;
        };
        let said = said.trim_end_matches('\r');
        let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
        let whole =
            |at: usize| !said[..at].ends_with(is_part) && !said[at + self.name.len()..].starts_with(is_part);
        let all = || said.match_indices(self.name.as_str()).map(|(at, _)| at);
        // `total` of `$total`, where the line does not have it without the sign.
        let is_after_sign =
            |at: usize| said[..at].strip_suffix('$').is_some_and(|before| !before.ends_with(is_part));
        let is_signed = !all().any(whole);
        let is_it = |at: &usize| match is_signed {
            false => whole(*at),
            true => is_after_sign(*at) && !said[at + self.name.len()..].starts_with(is_part),
        };
        let mut all = all().filter(is_it);
        let at = match column {
            Some(column) => {
                let byte = said.char_indices().nth(column.saturating_sub(1)).map_or(said.len(), |(at, _)| at);
                all.find(|at| (*at..=at + self.name.len()).contains(&byte))
            }
            None => {
                let first = all.next();
                first.into_iter().chain(all).find(|at| peek::receiver_path(said, *at).is_some()).or(first)
            }
        };
        if let Some(at) = at {
            self.on = self.on.or_else(|| peek::receiver_path(said, at));
            self.spot = Some(Spot { line, column: at as u32, text: said.to_string() });
        }
        self
    }
}

/// What there is to show before the whole project was looked through.
#[derive(Debug, Clone)]
pub struct First {
    pub peeked: Peeked,
    /// Nothing else can be it: the project is only asked where it is used.
    pub certain: bool,
    /// A variable or a parameter of the function around it, which nothing outside uses.
    pub local: bool,
}

/// What a click may ask of the world for a library's code.
pub struct Fetching<'a> {
    /// Makes known what the person's login shell says (`exact::ask_the_shell`).
    pub ask_the_shell: &'a dyn Fn(),
    pub fetch: &'a dyn Fn(&Want) -> Result<(), String>,
}

/// `found` with what the library says that it wants (`Peeked::wants`), whose code is fetched: one for a click. Or, where
/// `is_pressed`, the one that it offered, for which the person's yes was kept. The shell is asked before, as a setting
/// that keeps the name may stand only there, and then the name is judged anew. This waits.
pub fn with_library(git: &Git, pressed: &Pressed, found: Peeked, is_pressed: bool, by: &Fetching) -> Peeked {
    let Some(from) = pressed.from.as_deref() else { return found };
    let Pressed { name, on, spot, lines, .. } = pressed;
    let look = || peek::near(git, from, name, on.as_deref(), spot.as_ref(), *lines);
    (by.ask_the_shell)();
    let near = look();
    let library = near.library.as_ref();
    let want = match is_pressed {
        true => library.and_then(|library| library.pressed()),
        false => near.wants(),
    };
    let Some(want) = want.cloned() else { return found.with_code(near) };
    let mut found = Peeked { library: near.library, ..found };
    if let Err(why) = (by.fetch)(&want) {
        found.did_not_come(why);
        return found;
    }
    found.with_code(look())
}

pub struct Click {
    git: Git,
    pressed: Pressed,
    /// The longer name that it may be a part of. It is what was pressed once something declares it.
    whole: Option<Pressed>,
    /// What was shown first is a variable, unless the project declares the longer name.
    may_be_a_part: bool,
    patience: Patience,
    began: Instant,
    exact: Option<Waiting>,
    /// It has not answered yet.
    waits: std::cell::Cell<bool>,
    /// What to say of a tool that will not answer.
    silent: std::cell::RefCell<Option<Says>>,
    /// What is shown already.
    shown: Option<First>,
    /// What a tool that nobody measured yet named. It stands over our own answer and never in its place.
    over: std::cell::RefCell<Vec<Declaration>>,
    /// Where the word is written, looked for once.
    written: std::cell::OnceCell<Written>,
}

impl Click {
    /// Starts it. Quick, so that it can be called where the window is drawn.
    pub fn new(git: Git, pressed: Pressed, patience: Patience) -> Click {
        Click::asking(exact::ask, git, pressed, patience)
    }

    /// The same, of other tools than this app's.
    pub fn asking(
        ask: impl FnOnce(Question) -> Option<Waiting>,
        git: Git,
        pressed: Pressed,
        patience: Patience,
    ) -> Click {
        let began = Instant::now();
        let Pressed { name, from, spot, rev, lines, .. } = pressed.clone();
        let question =
            from.zip(spot).map(|(path, spot)| Question { git: git.clone(), rev, path, name, spot, lines });
        let exact = question.and_then(ask);
        let (waits, silent) = (std::cell::Cell::new(true), std::cell::RefCell::default());
        let whole = word::whole_name(&git, &pressed);
        Click {
            git,
            pressed,
            whole,
            may_be_a_part: false,
            patience,
            began,
            waits,
            silent,
            exact,
            shown: None,
            over: Default::default(),
            written: Default::default(),
        }
    }

    /// What was pressed is all of the longer name, where `is_declared` says so of that.
    fn widen(&mut self, is_declared: impl Fn(&Git, &Pressed) -> bool) {
        if let Some(whole) = self.whole.take_if(|whole| is_declared(&self.git, whole)) {
            self.pressed = whole;
            self.written = Default::default();
        }
    }

    /// The exact answer, or what the file it was pressed in and its libraries say, without an index.
    pub fn first(&mut self) -> Option<First> {
        self.widen(|git, Pressed { name, from, on, spot, lines, .. }| {
            let Some(from) = from.as_deref() else { return false };
            spot.as_ref().is_some_and(|at| peek::on_the_spot(git, from, name, at, *lines).is_some())
                || !peek::near(git, from, name, on.as_deref(), spot.as_ref(), *lines).found.is_empty()
        });
        let dashed = word::dashed(&self.git, &self.pressed);
        let Pressed { name, from, on, spot, lines, .. } = dashed.as_ref().unwrap_or(&self.pressed);
        let (path, spot) = (from.as_deref()?, spot.as_ref());
        let own = spot.and_then(|at| peek::on_the_spot(&self.git, path, name, at, *lines));
        let first = match own {
            Some(own) => {
                let is_all = self.whole.is_none();
                self.may_be_a_part = !is_all;
                First { peeked: Peeked::partial(name, vec![own]), certain: is_all, local: is_all }
            }
            None => {
                let peeked = peek::near(&self.git, path, name, on.as_deref(), spot, *lines);
                // Where a tool was asked, no guess goes before it.
                let is_open = || self.asked().is_none() && !word::is_settled(self.git.root(), path);
                let peeked = match peeked.is_empty() && is_open() {
                    true => word::at_once(&self.git, self.written(), &self.pressed).unwrap_or(peeked),
                    false => peeked,
                };
                First { peeked, certain: false, local: false }
            }
        };
        let found = &first.peeked.found;
        let first = match self.exact(self.patience.with) {
            // Our own reading is of the disk, which may say something else on that line than the version asked for.
            exact if exact.is_empty() || first.local && is_same(&exact, found) => first,
            exact if !self.is_measured() => {
                let certain = first.certain;
                First { peeked: self.with_over(first.peeked, exact), certain, local: false }
            }
            exact => {
                // Only our own reading tells a variable of a function from one that others import.
                let local = first.local && exact.iter().all(|d| d.library.is_none() && d.path == path);
                First { peeked: Peeked::partial(name, exact), certain: true, local }
            }
        };
        // A library that does not declare it is no answer yet: another file may.
        self.shown = Some(first).filter(|f| !f.peeked.found.is_empty());
        self.shown.clone()
    }

    /// The answer once the project has been read. It is the first one where that was certain.
    pub fn whole(&mut self, index: &Index) -> Peeked {
        let indexed = index.files.len() + index.waiting;
        if let Some(First { peeked, certain: true, .. }) = &self.shown {
            return Peeked { indexed, ..peeked.clone() };
        }
        for pressed in self.whole.iter_mut().chain([&mut self.pressed]) {
            let lang = pressed.from.as_deref().and_then(|from| Lang::of_path_in(self.git.root(), from));
            if let Some(name) = lang.and_then(|lang| index.as_declared(lang, &pressed.name)) {
                pressed.name = name.to_string();
            }
        }
        self.widen(|git, Pressed { name, from, on, spot, lines, .. }| {
            !peek::peek(git, index, name, from.as_deref(), on.as_deref(), spot.as_ref(), *lines)
                .found
                .is_empty()
        });
        if let (true, Some(_), Some(shown)) = (self.may_be_a_part, &self.whole, &self.shown) {
            return Peeked { indexed, ..shown.peeked.clone() };
        }
        let with_tool = |found: Peeked| {
            let mut found = Peeked { tool: self.says(), ..found };
            found.ask_only_if_unsure();
            found
        };
        let found = self.ours(index);
        if self.shown.is_some() {
            let over = self.over.borrow().clone();
            return with_tool(self.with_over(found, over));
        }
        let is_little = found.is_empty() || found.places.is_some();
        let patience = if is_little { self.patience.without } else { self.patience.with };
        match self.exact(patience) {
            exact if exact.is_empty() => with_tool(found),
            exact if !self.is_measured() => self.with_over(found, exact),
            exact => Peeked { indexed, ..Peeked::partial(&self.pressed.name, exact) },
        }
    }

    /// What the index and the libraries that are here say.
    fn ours(&self, index: &Index) -> Peeked {
        let Pressed { name, from, on, spot, lines, .. } = &self.pressed;
        let (from, on) = (from.as_deref(), on.as_deref());
        let found = peek::peek(&self.git, index, name, from, on, spot.as_ref(), *lines);
        match found.is_empty() || from.is_some_and(|from| !word::is_settled(self.git.root(), from)) {
            true => word::answer(&self.git, index, &self.pressed, self.written(), found),
            false => found,
        }
    }

    fn is_measured(&self) -> bool {
        self.exact.as_ref().is_none_or(Waiting::is_measured)
    }

    /// `ours`, with what the tool named before it.
    fn with_over(&self, ours: Peeked, exact: Vec<Declaration>) -> Peeked {
        if exact.is_empty() {
            return ours;
        }
        *self.over.borrow_mut() = exact.clone();
        // The same line of another version is the same place, and is not shown twice.
        let line =
            |d: &Declaration| d.line.checked_sub(d.start).and_then(|at| d.text.get(at as usize).cloned());
        let place = |d: &Declaration| (d.path.clone(), d.line, line(d));
        let is_new = |d: &Declaration| !exact.iter().any(|e| place(e) == place(d));
        let rest: Vec<_> = ours.found.into_iter().filter(is_new).collect();
        Peeked { found: exact.into_iter().chain(rest).collect(), nothing: None, library: None, ..ours }
    }

    fn written(&self) -> &Written {
        self.written.get_or_init(|| word::written(&self.git, &self.pressed))
    }

    /// Where else the name is written, for what `whole` found. An answer that goes by word holds its places itself,
    /// and one with nothing in it names those too that the index does not hold.
    pub fn uses(&self, index: &Index, found: &Peeked) -> Vec<Mention> {
        if found.places.is_some() {
            return Vec::new();
        }
        let mut uses = index.uses_of(self.git.root(), &self.pressed.name);
        uses.retain(|m| m.shape != Shape::Declaration);
        if found.is_empty() {
            let unlisted = word::unlisted(&self.git, index, self.written(), &uses);
            uses.extend(unlisted);
        }
        uses
    }

    /// The tool's answer where it was still at it: `None` while there is none yet, and with nothing in it once it has
    /// none to give. This waits.
    pub fn late(&self, limit: Duration) -> Option<Peeked> {
        let exact = self.exact(self.began.elapsed() + limit);
        (!self.waits.get()).then(|| Peeked::partial(&self.pressed.name, exact))
    }

    /// Why `late` has nothing in it, where the tool did not say so.
    pub fn silent(&self) -> Option<Says> {
        self.silent.borrow().clone()
    }

    /// The title of the tool that was asked.
    pub fn asked(&self) -> Option<&str> {
        self.exact.as_ref()?.asked()
    }

    /// How it stands with a tool that has not answered, or will not.
    pub fn says(&self) -> Option<Says> {
        if self.waits.get() {
            return self.exact.as_ref()?.says();
        }
        self.silent()
    }

    /// What the tool says until so long after the click. It says it once: whoever was told keeps it.
    fn exact(&self, patience: Duration) -> Vec<Declaration> {
        let Some(exact) = self.exact.as_ref().filter(|_| self.waits.get()) else { return Vec::new() };
        let said = exact.answer(patience.saturating_sub(self.began.elapsed()));
        self.waits.set(said.is_none());
        said.unwrap_or(Ok(Vec::new())).unwrap_or_else(|says| {
            *self.silent.borrow_mut() = Some(says);
            Vec::new()
        })
    }
}

fn is_same(a: &[Declaration], b: &[Declaration]) -> bool {
    a.iter().map(|d| (&d.path, d.line, &d.rev)).eq(b.iter().map(|d| (&d.path, d.line, &d.rev)))
}
