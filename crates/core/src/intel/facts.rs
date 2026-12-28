//! What each reference in a file does, read off its syntax tree by the language pack's own
//! queries: `refs.scm` names calls, constructions, writes, names handed to a call and member
//! reads, with their receivers and arguments; `locals.scm` names the scopes and the locals
//! declared in them, with a local's written type and starting value. The walk to front doors
//! reads these instead of the line's text.
//!
//! The captures a pack writes (`docs/code-intelligence.md`, "References"):
//!
//! - `@call`, `@construct`, `@write`, `@pass`, `@read`: the reference, one per match. `@name` is
//!   the name it uses (`@pass` alone is its own name); `@receiver` what it is reached through,
//!   `@path` a module or type it is reached through by path (`Svc::new`); `@arguments` the
//!   argument list; `@more` an argument written outside it (a trailing closure, which makes the
//!   count uncertain); `@value` what a write stores.
//! - `@loose`: code the grammar gives as loose words (what a Rust macro is given), read as its
//!   lines read (`refs_in`), without what stands in its strings.
//! - `@call.more`: a call another trailing closure follows, so its count is not certain either.
//! - `@type`: a name used as a type, its own name.
//! - `@own`: the object the code runs on (`this`, `self`, `super`).
//! - `@wrapper` around `@wrapped`: an expression that is what it holds (`await x`, `(x)`, `x!`,
//!   Go's `&x`, an argument wrapped in a node of its own).
//! - `@spread`: an argument that stands for any number (`...xs`, `*args`, `xs...`).
//! - `@static`: the name of a declaration that belongs to its type, not to each object made
//!   (`static`, a companion object's).
//! - `@local.scope`, to the end of a `@local.scope.end` in it; `@local.definition` with `@local.type` and `@local.value`.
//! - `@local.part`: a local that a pattern takes out of something (`Run::Fold(plan, _)`, `{ plan }:
//!   Props`), with `@local.type` where the pattern writes it. Else the declaration of what is taken
//!   apart says it: `@local.of` the type or variant the pattern names, or `@local.from` the value it
//!   is matched against; `@local.slot` the field it takes, or by its place in the node
//!   `@local.parts`. With none of these its type is not known, and is not guessed.
//! - `@test`: code only a test build has (what stands under Rust's `#[cfg(test)]`). The walk takes no step in it.
//! - `@holder`, the name of a type or variant, with `@held`, the type of one thing it holds, and
//!   `@held.name`: what a `@local.part` is looked up in.
//! - `@gives`, the type a function returns, with `@gives.of`, the function's name: what a local that
//!   holds a call's result is. `@open` around `@opened`, an expression that takes the one value out
//!   of a `Result<T>` or a `Promise<T>` (`x?`, `await x`), and around `@kept`, one that leaves it in
//!   (`x.context("…")`); `@local.opened`, the value a local is taken out of so (`let Some(x) = y`).

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Query, QueryCursor, StreamingIterator, Tree};

use super::pack::Conventions;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Call,
    Construct,
    Write,
    /// Handed to a call as an argument: `setTimeout(tick)`, `list.map(this.render)`.
    Pass,
    /// A member read: `calc.limit`.
    Read,
    /// Named as a type: `List<Calc>`, a return type, a cast, a field's type.
    Type,
    /// Used some other way, or where a line does not say how (`from_text`).
    Other,
}

/// What a reference is reached through, or what a write or a local stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receiver {
    /// The object the code runs on: `this`, `self`, `super`.
    Own,
    /// A field of it: `this.svc`.
    OwnField(String),
    /// A field of a name, or of a field of the object the code runs on (`on` is `None`), and on
    /// through more fields: `s.forge`, `this.app.store`.
    Field { on: Option<String>, names: Vec<String> },
    /// A name: a local, a field, a parameter, a type (`Calc.get()`).
    Name(String),
    /// A module or type by path: `Svc::new`.
    Path(String),
    /// An object made there: `new J1()`, `J1()` where the language makes one by calling the
    /// type, or what a type's static returns (`Calc.getInstance()`).
    Made(String),
    /// What any other call returns: `createClient()`, `svc.load()`.
    Result(String),
    /// Any other expression.
    Expr,
}

#[derive(Debug, Clone)]
pub struct Ref {
    pub name: String,
    pub role: Role,
    /// 1-based line the name is written on, and its 0-based byte column.
    pub line: u32,
    pub column: u32,
    /// The whole reference's first and last line: a write over several lines.
    pub span: (u32, u32),
    pub receiver: Option<Receiver>,
    /// The call the receiver is the result of: `shop.plan()?` of `shop.plan()?.told()`.
    pub on: Option<Called>,
    /// The file declaring the type of the receiver, where the walk looked it up.
    pub home: Option<String>,
    /// How many arguments, where the count is certain.
    pub args: Option<usize>,
    /// What each argument is, where the count is certain.
    pub argv: Vec<Receiver>,
    /// What a write stores.
    pub value: Option<Receiver>,
}

/// A line and a 0-based byte column of it.
pub type Place = (u32, u32);

#[derive(Debug, Clone)]
pub struct Local {
    pub name: String,
    pub line: u32,
    /// 0-based byte column of its name.
    pub column: u32,
    /// The lines of the scope it is declared in.
    pub scope: (u32, u32),
    /// From where to where the name means it: past what it starts as (`let x = x.next()` calls on
    /// another `x`), and no further than its scope (`else` is outside what `if let` binds).
    pub seen: (Place, Place),
    /// The type written on it, by its bare name.
    pub ty: Option<String>,
    /// What is written in front of the type: `stack::fold` of `x: &stack::fold::Plan`.
    pub module: Option<String>,
    pub value: Option<Receiver>,
    /// The call whose result it is.
    pub call: Option<Called>,
    /// It was taken out of something by a pattern.
    pub part: Option<Part>,
    /// The one type its written type takes: `Main` of `cx: &mut Context<Main>`.
    pub of: Option<String>,
    /// The call that is handed the function whose parameter it is.
    pub given: Option<Given>,
    /// What it may start as, where an `if` or a `match` says which.
    pub branches: Vec<Branch>,
    /// The file declaring the type it is, where the walk looked it up.
    pub home: Option<String>,
}

impl Local {
    /// What it is comes from another declaration than its own.
    pub fn looked_up(&self) -> bool {
        self.part.is_some() || self.call.is_some() || self.other().is_some() || self.guessed()
    }

    /// It has no type of its own where those declarations say none, and the lines may still say one.
    pub fn guessed(&self) -> bool {
        self.given.is_some() || !self.branches.is_empty()
    }

    /// The local or the field whose value it starts as (`let shown = plan.clone()`).
    pub fn other(&self) -> Option<&Receiver> {
        let alone = self.part.is_none() && self.call.is_none();
        let named =
            |v: &&Receiver| matches!(v, Receiver::Name(_) | Receiver::OwnField(_) | Receiver::Field { .. });
        self.value.as_ref().filter(|v| alone && named(v))
    }
}

/// Which parameter of which function handed to a call: `h` of `lists.of(repo, |h| …)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub call: Called,
    /// Where the call is written.
    pub place: Place,
    /// Which argument the function is, and which of its parameters is meant.
    pub at: usize,
    pub slot: usize,
}

/// One value of an `if` or a `match`, and where it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub place: Place,
    pub value: Receiver,
    pub call: Option<Called>,
}

/// What a function declared here hands to a function it is given: `Heard` of
/// `fn of<T>(&self, repo: &str, f: impl FnOnce(&mut Heard) -> T)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Takes {
    pub function: String,
    /// The line the function's name is written on.
    pub line: u32,
    /// It is called on an object, which is none of its arguments.
    pub method: bool,
    /// Which argument, and which parameter of the function it is.
    pub at: usize,
    pub slot: usize,
    /// As written, without what it takes; `None` for a parameter of the function's own.
    pub ty: Option<String>,
}

/// A call whose result something is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    pub name: String,
    pub on: Option<Receiver>,
    /// The result is taken out of the `Result<T>` or `Promise<T>` the call returns.
    pub opened: bool,
    /// Something is called on the result that leaves it in one, if it is in one.
    pub kept: bool,
}

/// The type a function declared here returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gives {
    pub function: String,
    /// The line the function's name is written on.
    pub line: u32,
    /// As written, without what it takes (`fold::Plan`): `None` for a tuple, a list or a parameter
    /// of the function's own.
    pub ty: Option<String>,
    /// What it holds, where that is taken out of it (`[conventions] openers`).
    pub inside: Option<String>,
}

/// Where a pattern takes a local from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The type or variant the pattern names, as written: `Run::Fold`, `Props`.
    pub of: Option<String>,
    /// The value it is matched against.
    pub from: Option<Receiver>,
    pub slot: Option<Slot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    Place(usize),
    Named(String),
}

/// One thing a type or a variant holds, as its declaration says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub holder: String,
    /// The line the holder's name is written on.
    pub line: u32,
    pub name: Option<String>,
    /// Its place among what the holder holds.
    pub place: usize,
    /// Its type as written, without what it takes: `fold::Plan`.
    pub ty: String,
}

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub refs: Vec<Ref>,
    pub locals: Vec<Local>,
    /// What the types and variants declared here hold.
    pub held: Vec<Held>,
    /// What the functions declared here return.
    pub gives: Vec<Gives>,
    /// What they hand to the functions they are given.
    pub takes: Vec<Takes>,
    /// The declarations that belong to their type (`@static`): name, and the line it is written on.
    pub statics: Vec<(String, u32)>,
    /// Where a name is one of something else (`@part`): the label of an argument, a key, a member.
    pub parts: Vec<(Place, Place)>,
    /// The scopes that know nothing of those around them (`@local.scope.closed`): Ruby's `def`.
    pub closed: Vec<(Place, Place)>,
    /// The lines of what is there for tests alone (`@test`), first and last.
    pub tests: Vec<(u32, u32)>,
}

/// One match, before its receiver and value are read.
#[derive(Clone, Copy)]
struct Raw<'t> {
    role: Role,
    node: Node<'t>,
    name: Option<Node<'t>>,
    receiver: Option<Node<'t>>,
    path: Option<Node<'t>>,
    arguments: Option<Node<'t>>,
    more: bool,
    value: Option<Node<'t>>,
}

impl Facts {
    /// The facts `query` (a pack's `refs.scm` and `locals.scm`, compiled together) finds under
    /// `root`.
    pub fn read(query: &Query, root: Node<'_>, text: &str, conv: &Conventions) -> Facts {
        let bytes = text.as_bytes();
        let names = query.capture_names();
        let mut raws: Vec<Raw> = Vec::new();
        let mut uncertain: Vec<usize> = Vec::new();
        // Where each starts and ends, and the lines it spans.
        let mut scopes: Vec<(Node, usize, (Place, Place))> = Vec::new();
        let mut defs: Vec<Def> = Vec::new();
        let mut held: Vec<(Node, Option<Node>, Node)> = Vec::new();
        let mut gives: Vec<(Node, Node)> = Vec::new();
        let mut takes: Vec<(Node, Node, Node)> = Vec::new();
        let mut eithers: HashMap<usize, Vec<Node>> = HashMap::new();
        let mut never: HashSet<usize> = HashSet::new();
        let mut loose: Vec<Node> = Vec::new();
        let mut opens: HashMap<usize, (Node, bool)> = HashMap::new();
        let (mut own, mut spread, mut wraps) = (HashSet::new(), HashSet::new(), HashMap::new());
        let mut statics: Vec<(String, u32)> = Vec::new();
        let mut parts_of: Vec<(Place, Place)> = Vec::new();
        let mut closed: Vec<(Place, Place)> = Vec::new();
        let mut patterns: Vec<(Node, bool)> = Vec::new();
        let mut apart: HashSet<usize> = HashSet::new();
        let mut tests: Vec<(u32, u32)> = Vec::new();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, root, bytes);
        while let Some(m) = matches.next() {
            let mut raw: Option<Raw> = None;
            let (mut name, mut receiver, mut path, mut arguments, mut more, mut value) =
                (None, None, None, None, false, None);
            let (mut def, mut everywhere, mut ty, mut start) = (None, false, None, None);
            let mut pattern = None;
            let (mut part, mut of, mut from, mut slot, mut parts) = (false, None, None, None, None);
            let (mut holder, mut holds, mut holds_name) = (None, None, None);
            let (mut wrapper, mut wrapped) = (None, None);
            let (mut gives_of, mut given, mut open, mut inner) = (None, None, None, None);
            let (mut opened, mut scope, mut scope_end) = (None, None, None);
            let (mut takes_of, mut takes_at, mut taken) = (None, None, None);
            let (mut either, mut branch, mut given_in) = (None, None, None);
            for cap in m.captures() {
                let node = cap.node;
                let role = |role| Raw {
                    role,
                    node,
                    name: None,
                    receiver: None,
                    path: None,
                    arguments: None,
                    more: false,
                    value: None,
                };
                match names[cap.index as usize] {
                    "call" => raw = Some(role(Role::Call)),
                    "construct" => raw = Some(role(Role::Construct)),
                    "write" => raw = Some(role(Role::Write)),
                    "pass" => raw = Some(role(Role::Pass)),
                    "read" => raw = Some(role(Role::Read)),
                    "type" => raw = Some(role(Role::Type)),
                    "name" => name = Some(node),
                    "receiver" => receiver = Some(node),
                    "path" => path = Some(node),
                    "arguments" => arguments = Some(node),
                    "more" => more = true,
                    "value" => value = Some(node),
                    "call.more" => uncertain.push(node.id()),
                    "local.scope" => scope = Some(node),
                    "local.scope.closed" => {
                        scope = Some(node);
                        closed.push((start_of(node), end_of(node)));
                    }
                    "local.pattern" => pattern = Some(node),
                    "local.apart" => {
                        apart.insert(node.id());
                    }
                    "local.scope.end" => scope_end = Some(node),
                    "local.definition" => def = Some(node),
                    "local.everywhere" => everywhere = true,
                    "local.part" => (def, part) = (Some(node), true),
                    "local.of" => of = Some(node),
                    "local.from" => from = Some(node),
                    "local.slot" => slot = Some(node),
                    "local.parts" => parts = Some(node),
                    "holder" => holder = Some(node),
                    "held" => holds = Some(node),
                    "held.name" => holds_name = Some(node),
                    "loose" => loose.push(node),
                    "part" => parts_of.push((start_of(node), end_of(node))),
                    "test" => tests.push((line(node), node.end_position().row as u32 + 1)),
                    "takes.of" => takes_of = Some(node),
                    "takes.at" => takes_at = Some(node),
                    "takes" => taken = Some(node),
                    "either" => either = Some(node.id()),
                    "branch" => branch = Some(node),
                    "never" => {
                        never.insert(node.id());
                    }
                    "gives" => given = Some(node),
                    "gives.of" => gives_of = Some(node),
                    "open" => open = Some(node.id()),
                    "opened" => inner = Some((node, true)),
                    "kept" => inner = Some((node, false)),
                    "local.opened" => opened = Some(node),
                    "local.given" => given_in = Some(node),
                    "local.type" => ty = Some(node),
                    "local.value" => start = Some(node),
                    "own" => {
                        own.insert(node.id());
                    }
                    "spread" => {
                        spread.insert(node.id());
                    }
                    "wrapper" => wrapper = Some(node.id()),
                    "wrapped" => wrapped = Some(node),
                    "static" => statics.push((
                        node.utf8_text(bytes).unwrap_or("").to_string(),
                        node.start_position().row as u32 + 1,
                    )),
                    _ => {}
                }
            }
            if let (Some(outer), Some(inner)) = (wrapper, wrapped) {
                wraps.insert(outer, inner);
            }
            if let Some(mut r) = raw {
                r.name = name.or(matches!(r.role, Role::Pass | Role::Type).then_some(r.node));
                (r.receiver, r.path, r.arguments, r.more, r.value) = (receiver, path, arguments, more, value);
                raws.push(r);
            }
            if let Some(node) = scope {
                let end = scope_end.unwrap_or(node);
                scopes.push((node, end.end_byte(), (start_of(node), end_of(end))));
            }
            if let Some(node) = def {
                let part = part.then_some((of, from, slot, parts));
                defs.push(Def { node, everywhere, ty, value: start, opened, part, given: given_in });
            }
            patterns.extend(pattern.map(|node| (node, everywhere)));
            if let (Some(of), Some(ty)) = (gives_of, given) {
                gives.push((of, ty));
            }
            if let (Some(of), Some(at), Some(ty)) = (takes_of, takes_at, taken) {
                takes.push((of, at, ty));
            }
            if let (Some(outer), Some(inner)) = (either, branch) {
                eithers.entry(outer).or_default().push(inner);
            }
            if let (Some(outer), Some(inner)) = (open, inner) {
                opens.insert(outer, inner);
            }
            if let (Some(holder), Some(ty)) = (holder, holds) {
                held.push((holder, holds_name, ty));
            }
        }
        for (pattern, everywhere) in patterns {
            let named =
                |node| Def { node, everywhere, ty: None, value: None, opened: None, part: None, given: None };
            defs.extend(names_in(pattern, &apart).into_iter().map(named));
        }
        let by_node: HashMap<usize, Raw> = raws
            .iter()
            .filter(|r| matches!(r.role, Role::Call | Role::Construct))
            .map(|r| (r.node.id(), *r))
            .collect();
        let fields = raws
            .iter()
            .filter(|r| r.role == Role::Read)
            .filter_map(|r| Some((r.node.id(), (r.receiver?, r.name?))))
            .collect();
        let lists: HashMap<usize, Node> =
            raws.iter().filter_map(|r| Some((r.arguments?.id(), r.node))).collect();
        let around = |def: Node| {
            scopes
                .iter()
                .filter(|(at, end, _)| at.start_byte() <= def.start_byte() && def.end_byte() <= *end)
                .min_by_key(|(at, end, _)| end - at.start_byte())
        };
        // `|this, cx|`: there `this` is what the function is given, not the object the code runs on.
        let is_word = |def: Node| conv.self_words.iter().any(|w| def.utf8_text(bytes).is_ok_and(|t| t == w));
        let is_given = |d: &Def| {
            d.given.and_then(|list| list.parent()?.parent()).is_some_and(|l| lists.contains_key(&l.id()))
        };
        // With a type written on it, too (`this: &mut Main`), where the pack marks the object itself: the
        // word is no `self` that Python lets a method write a type on.
        let marks_own = names.contains(&"own");
        let renamed = defs
            .iter()
            .filter(|d| is_word(d.node) && (is_given(d) || marks_own && d.ty.is_some()))
            .filter_map(|d| around(d.node).map(|(at, end, _)| (at.start_byte(), *end)))
            .collect();
        let read = Reader {
            bytes,
            conv,
            by_node,
            own,
            spread,
            wraps,
            opens,
            fields,
            lists,
            eithers,
            never,
            renamed,
        };
        let mut refs: Vec<Ref> = raws
            .iter()
            .filter_map(|r| {
                let name = r.name?;
                let list = r.arguments.filter(|_| !r.more && !uncertain.contains(&r.node.id()));
                let argv = list.and_then(|l| read.arguments(l)).unwrap_or_default();
                Some(Ref {
                    name: read.text(name).to_string(),
                    role: r.role,
                    line: line(name),
                    column: start_of(name).1,
                    span: (line(r.node), r.node.end_position().row as u32 + 1),
                    receiver: read.reached_through(r),
                    on: r.receiver.and_then(|n| read.called(n, false)),
                    home: None,
                    args: list.and_then(|l| read.arguments(l)).map(|a| a.len()),
                    argv: argv.into_iter().map(|a| read.classify(a)).collect(),
                    value: r.value.map(|n| read.classify(n)),
                })
            })
            .collect();
        refs.extend(loose.into_iter().flat_map(|n| read.loose(n)));
        refs.sort_by_key(|r| (r.line, r.span.0));
        let mut locals: Vec<Local> = Vec::new();
        for Def { node: def, everywhere, ty, value, opened, part, given } in defs {
            let made = value.or(opened).or_else(|| made_of(def)).unwrap_or(def);
            // `let (a, b) = (x, y)`: `b` is `y`.
            let beside = across(def);
            let (value, part) = if beside.is_some() { (beside, None) } else { (value, part) };
            // The innermost scope around it; a declaration in none is no local (a class's field).
            let Some(&(_, _, scope)) = around(def) else { continue };
            let name = read.text(def).to_string();
            let line = line(def);
            let of = ty.and_then(|t| read.only_argument(t));
            let given = given.and_then(|list| read.handed(list, def));
            let branches = value.map(|v| read.branches(v)).unwrap_or_default();
            let (module, ty) = ty.and_then(|t| read.written_type(t)).map_or((None, None), |written| {
                let (module, name) = by_module(&written);
                (module.map(str::to_string), Some(name.to_string()))
            });
            let call = opened.map(|v| (v, true)).or(value.map(|v| (v, false)));
            let call = call.and_then(|(v, opened)| read.called(v, opened));
            let from = if everywhere { scope.0 } else { end_of(made).max(start_of(def)) };
            let seen = (from, scope.1);
            let scope = (scope.0.0, scope.1.0);
            let value = value.map(|v| read.classify(v));
            let part = part.map(|(of, from, slot, parts)| Part {
                of: of.map(|n| read.bare_type(n).to_string()),
                from: from.map(|n| read.classify(n)),
                slot: match (slot, parts) {
                    (Some(name), _) => Some(Slot::Named(read.text(name).to_string())),
                    (None, Some(all)) => place_in(all, of, def).map(Slot::Place),
                    (None, None) => None,
                },
            });
            if let Some(known) =
                locals.iter_mut().find(|l| l.name == name && l.line == line && l.scope == scope)
            {
                // Two patterns on one line that take different things by one name: neither is told.
                if known.part.as_ref().zip(part.as_ref()).is_some_and(|(a, b)| a != b) {
                    known.part = Some(Part { of: None, from: None, slot: None });
                    (known.ty, known.module) = (None, None);
                    continue;
                }
                known.part = known.part.take().or(part);
                if known.ty.is_none() {
                    (known.ty, known.module) = (ty, module);
                }
                known.value = known.value.take().or(value);
                known.call = known.call.take().or(call);
                known.of = known.of.take().or(of);
                known.given = known.given.take().or(given);
                if known.branches.is_empty() {
                    known.branches = branches;
                }
                continue;
            }
            let column = def.start_position().column as u32;
            locals.push(Local {
                name,
                line,
                column,
                scope,
                seen,
                ty,
                module,
                value,
                call,
                part,
                of,
                given,
                branches,
                home: None,
            });
        }
        held.sort_by_key(|(holder, _, ty)| (holder.start_byte(), ty.start_byte()));
        held.dedup_by_key(|(_, _, ty)| ty.id());
        let mut all: Vec<Held> = Vec::new();
        let mut last = None;
        for (holder, name, ty) in held {
            let place = if last == Some(holder.id()) { all.last().map_or(0, |h| h.place + 1) } else { 0 };
            last = Some(holder.id());
            all.push(Held {
                holder: read.text(holder).to_string(),
                line: line(holder),
                name: name.map(|n| read.text(n).to_string()),
                place,
                ty: read.written_type(ty).unwrap_or_default(),
            });
        }
        let mut returned: Vec<Gives> = Vec::new();
        for (of, ty) in gives {
            let (ty, inside) = read.given(ty);
            let its_own = |ty: &String| read.own_parameter(of, ty);
            returned.push(Gives {
                function: read.text(of).to_string(),
                line: line(of),
                ty: ty.filter(|ty| !its_own(ty)),
                inside: inside.filter(|ty| !its_own(ty)),
            });
        }
        let mut handed: Vec<Takes> = Vec::new();
        for (of, parameter, ty) in takes {
            let (Some(all), Some(types)) = (parameter.parent(), ty.parent()) else { continue };
            let method = all.named_child(0).is_some_and(|c| c.kind() == "self_parameter");
            let (Some(at), Some(slot)) = (place_in(all, None, parameter), place_in(types, None, ty)) else {
                continue;
            };
            handed.push(Takes {
                function: read.text(of).to_string(),
                line: line(of),
                method,
                at: at - usize::from(method && at > 0),
                slot,
                ty: read.written_type(ty).filter(|ty| !read.own_parameter(of, ty)),
            });
        }
        statics.sort();
        statics.dedup();
        Facts {
            refs,
            locals,
            held: all,
            gives: returned,
            takes: handed,
            statics,
            parts: parts_of,
            closed,
            tests,
        }
    }

    /// Whether `line` is there for tests alone.
    pub fn in_tests(&self, line: u32) -> bool {
        self.tests.iter().any(|(first, last)| (*first..=*last).contains(&line))
    }

    /// Whether the declaration `name` written on `line` belongs to its type (`@static`).
    pub fn is_static(&self, name: &str, line: u32) -> bool {
        self.statics.iter().any(|(n, l)| n == name && *l == line)
    }

    /// What the type `holder` declared here holds under `name`.
    pub fn holds(&self, holder: &str, name: &str) -> Option<&Held> {
        self.held.iter().find(|h| h.holder == holder && h.name.as_deref() == Some(name))
    }

    /// The references written on `line` under `name`.
    pub fn at<'a>(&'a self, line: u32, name: &'a str) -> impl Iterator<Item = &'a Ref> + 'a {
        let from = self.refs.partition_point(|r| r.line < line);
        self.refs[from..].iter().take_while(move |r| r.line == line).filter(move |r| r.name == name)
    }

    /// How many arguments the calls and constructions of `name` on `line` pass: `None` where
    /// there are none, one's count is not certain, or two differ.
    pub fn args(&self, line: u32, name: &str) -> Option<usize> {
        let mut found = None;
        for r in self.at(line, name).filter(|r| matches!(r.role, Role::Call | Role::Construct)) {
            let n = r.args?;
            if found.is_some_and(|f| f != n) {
                return None;
            }
            found = Some(n);
        }
        found
    }

    /// What `name` on `line` is reached through: `Some(None)` written bare, `None` where no
    /// reference there names it or two say differently.
    pub fn receiver<'a>(&'a self, line: u32, name: &'a str) -> Option<Option<&'a Receiver>> {
        let mut found: Option<Option<&'a Receiver>> = None;
        for r in self.at(line, name).filter(|r| !matches!(r.role, Role::Construct | Role::Type)) {
            if found.is_some_and(|f| f != r.receiver.as_ref()) {
                return None;
            }
            found = Some(r.receiver.as_ref());
        }
        found
    }

    /// The written types of the arguments the one call of `name` on `line` passes, in order:
    /// `None` for one whose type is not written where it is declared. `None` in all where there
    /// is no such call, or two.
    pub fn argument_types(&self, line: u32, name: &str) -> Option<Vec<Option<String>>> {
        let mut calls = self.at(line, name).filter(|r| matches!(r.role, Role::Call | Role::Construct));
        let call = calls.next()?;
        if calls.next().is_some() || call.args.is_none() {
            return None;
        }
        // A local's written type alone: what a call returns is a guess (`Receiver::Made`).
        let ty = |a: &Receiver| match a {
            Receiver::Name(n) => self.local(n, (line, call.column))?.ty.clone(),
            _ => None,
        };
        Some(call.argv.iter().map(ty).collect())
    }

    /// The parameters of the callable whose node spans `scope` and whose body starts at `body`
    /// (line, column), in order: the locals declared in its header.
    pub fn parameters(&self, scope: (u32, u32), body: (u32, u32)) -> Vec<&Local> {
        let mut out: Vec<&Local> =
            self.locals.iter().filter(|l| l.scope == scope && (l.line, l.column) < body).collect();
        out.sort_by_key(|l| (l.line, l.column));
        out
    }

    /// The local `name` means at `place`: the nearest declared before it in a scope around it.
    pub fn local(&self, name: &str, place: Place) -> Option<&Local> {
        let around = self.closed.iter().filter(|(from, to)| *from <= place && place < *to);
        let from = around.map(|(from, _)| from.0).max().unwrap_or(0);
        self.locals
            .iter()
            .filter(|l| l.name == name && l.seen.0 <= place && place < l.seen.1 && from <= l.scope.0)
            .max_by_key(|l| (l.scope.0, l.line))
    }
}

/// The kinds of type a value is not one thing by.
fn many(kind: &str) -> bool {
    ["tuple", "array", "slice", "list", "function", "dictionary", "map_type", "unit"]
        .iter()
        .any(|many| kind.contains(many))
}

/// Stands for such a type where one is written: no name of a type.
const MANY: &str = "[]";

/// What the binding of `def` starts as or is taken out of: the `value` or `right` behind it of the
/// innermost declaration, loop or condition around it.
fn made_of(def: Node) -> Option<Node> {
    let binds = |kind: &str| ["declar", "assignment", "for_", "condition"].iter().any(|k| kind.contains(k));
    let mut at = def.parent()?;
    for _ in 0..6 {
        // What is written behind a parameter is the function's, not what it starts as.
        if at.kind().ends_with("parameter") {
            return None;
        }
        let value = at.child_by_field_name("value").or_else(|| at.child_by_field_name("right"));
        if let Some(value) = value.filter(|v| v.start_byte() >= def.end_byte() && binds(at.kind())) {
            return Some(value);
        }
        at = at.parent()?;
    }
    None
}

/// The value written where `def` stands, between two lists of as many: `y` for `b` of
/// `let (a, b) = (x, y)`.
fn across(def: Node) -> Option<Node> {
    let names = def.parent().filter(|p| many(p.kind()))?;
    // A loop's variables are each element's, not one element each.
    let binds = names.parent().filter(|b| !b.kind().contains("for"))?;
    let values = binds.child_by_field_name("value").or_else(|| binds.child_by_field_name("right"))?;
    let same = values.id() != names.id() && many(values.kind());
    if !same || values.named_child_count() != names.named_child_count() {
        return None;
    }
    let mut walk = names.walk();
    let at = names.named_children(&mut walk).position(|c| c.id() == def.id())?;
    values.named_child(u32::try_from(at).ok()?)
}

fn start_of(node: Node) -> Place {
    (line(node), node.start_position().column as u32)
}

fn end_of(node: Node) -> Place {
    (node.end_position().row as u32 + 1, node.end_position().column as u32)
}

/// A written type as the module in front of it, where there is one, and its name.
pub fn by_module(written: &str) -> (Option<&str>, &str) {
    match written.rsplit_once([':', '.']) {
        Some((path, name)) => (Some(path.trim_end_matches([':', '.'])).filter(|p| !p.is_empty()), name),
        None => (None, written),
    }
}

fn line(node: Node) -> u32 {
    node.start_position().row as u32 + 1
}

/// The names a pattern binds, at any depth, but for what stands `apart` in it.
fn names_in<'t>(pattern: Node<'t>, apart: &HashSet<usize>) -> Vec<Node<'t>> {
    let (mut out, mut left) = (Vec::new(), vec![pattern]);
    while let Some(node) = left.pop() {
        if apart.contains(&node.id()) {
            continue;
        }
        if node.child_count() == 0 && matches!(node.kind(), "identifier" | "variable") {
            out.push(node);
        }
        left.extend(node.named_children(&mut node.walk()));
    }
    out
}

/// One declared local, before its type and value are read.
struct Def<'t> {
    node: Node<'t>,
    /// `@local.everywhere`: known in all of its scope, also above where it is declared.
    everywhere: bool,
    ty: Option<Node<'t>>,
    value: Option<Node<'t>>,
    opened: Option<Node<'t>>,
    /// `@local.given`: the parameters it is one of.
    given: Option<Node<'t>>,
    /// `@local.of`, `@local.from`, `@local.slot`, `@local.parts`.
    #[allow(clippy::type_complexity)]
    part: Option<(Option<Node<'t>>, Option<Node<'t>>, Option<Node<'t>>, Option<Node<'t>>)>,
}

/// Which of the things listed in `all`, after the name `of`, holds `def`: the commas before it.
/// `None` behind a `..`, which stands for any number.
fn place_in(all: Node, of: Option<Node>, def: Node) -> Option<usize> {
    let from = of.map_or(all.start_byte(), |n| n.end_byte());
    let mut place = 0;
    let mut walk = all.walk();
    for child in all.children(&mut walk).filter(|c| c.start_byte() >= from) {
        if child.end_byte() > def.start_byte() {
            return Some(place);
        }
        match child.kind() {
            "," => place += 1,
            "remaining_field_pattern" | ".." => return None,
            _ => {}
        }
    }
    None
}

struct Reader<'a, 't> {
    bytes: &'a [u8],
    conv: &'a Conventions,
    by_node: HashMap<usize, Raw<'t>>,
    /// The pack's `@own`, `@spread` and `@wrapper` → `@wrapped`, by node.
    own: HashSet<usize>,
    spread: HashSet<usize>,
    wraps: HashMap<usize, Node<'t>>,
    /// `@open` → `@opened` (true) or `@kept`.
    opens: HashMap<usize, (Node<'t>, bool)>,
    /// A member read → what it is read on, and the member.
    fields: HashMap<usize, (Node<'t>, Node<'t>)>,
    /// A list of arguments → its call.
    lists: HashMap<usize, Node<'t>>,
    /// `@either` → each `@branch` of it, and the `@never`s, which no value comes out of.
    eithers: HashMap<usize, Vec<Node<'t>>>,
    never: HashSet<usize>,
    /// The bytes in which a word for the object the code runs on is a local's name.
    renamed: Vec<(usize, usize)>,
}

impl<'t> Reader<'_, 't> {
    fn text(&self, node: Node) -> &str {
        node.utf8_text(self.bytes).unwrap_or("")
    }

    /// What stands before the name in `raw`: a path, else a value.
    fn reached_through(&self, raw: &Raw<'t>) -> Option<Receiver> {
        let path = raw.path.map(|p| Receiver::Path(self.text(p).to_string()));
        path.or_else(|| raw.receiver.map(|n| self.classify(n)))
    }

    fn is_own(&self, node: Node) -> bool {
        let renamed = || self.renamed.iter().any(|(from, to)| (*from..*to).contains(&node.start_byte()));
        self.own.contains(&node.id())
            || self.conv.self_words.iter().any(|w| w == self.text(node)) && !renamed()
    }

    /// The call that is handed the function whose parameters `list` are, and which one `def` is.
    fn handed(&self, list: Node<'t>, def: Node<'t>) -> Option<Given> {
        let function = list.parent()?;
        let arguments = function.parent()?;
        let call = *self.lists.get(&arguments.id())?;
        // That call itself: `lists.each(…).map_err(|e| …)` hands on nothing of what `each` does.
        let raw = self.by_node.get(&call.id()).filter(|r| r.role == Role::Call)?;
        let on = self.reached_through(raw);
        Some(Given {
            call: Called { name: self.text(raw.name?).to_string(), on, opened: false, kept: false },
            place: start_of(call),
            at: self.arguments(arguments)?.iter().position(|a| a.id() == function.id())?,
            slot: place_in(list, None, def)?,
        })
    }

    /// Every value `node` may be, where it is an `if`, a `match` or a block; none where it is not one.
    fn branches(&self, node: Node<'t>) -> Vec<Branch> {
        // More than a hand-written choice has.
        const MOST: usize = 32;
        // The choice under what is written around it, and whether a value is taken out of it there.
        let choice = |mut at: Node<'t>| {
            let mut opened = false;
            for _ in 0..16 {
                if let Some(each) = self.eithers.get(&at.id()) {
                    return Some((each, opened));
                }
                at = match (self.opens.get(&at.id()), self.wraps.get(&at.id())) {
                    (Some((inner, true)), _) if !opened => {
                        opened = true;
                        *inner
                    }
                    (None, Some(inner)) => *inner,
                    _ => return None,
                };
            }
            None
        };
        let (mut out, mut todo) = (Vec::new(), vec![(node, false)]);
        if choice(node).is_none() {
            return out;
        }
        while let Some((at, opened)) = todo.pop() {
            if self.never.contains(&at.id()) {
                continue;
            }
            match choice(at) {
                Some((_, true)) if opened => return Vec::new(),
                Some((each, more)) => todo.extend(each.iter().map(|b| (*b, opened || more))),
                None => out.push(Branch {
                    place: start_of(at),
                    value: if opened { Receiver::Expr } else { self.classify(at) },
                    call: self.called(at, opened),
                }),
            }
            if out.len() + todo.len() > MOST {
                return Vec::new();
            }
        }
        out
    }

    /// The one type a written type takes: `Main` of `&mut Context<Main>`.
    fn only_argument(&self, node: Node<'t>) -> Option<String> {
        let mut at = node;
        for _ in 0..8 {
            let mut walk = at.walk();
            if let Some(list) = at.children(&mut walk).find(|c| c.kind() == "type_arguments") {
                let mut walk = list.walk();
                let mut args = list.named_children(&mut walk).filter(|c| c.kind() != "lifetime");
                let one = args.next().filter(|_| args.next().is_none())?;
                return self.written_type(one).filter(|ty| ty != MANY);
            }
            at = at.child_by_field_name("type").or_else(|| at.named_child(0))?;
        }
        None
    }

    /// What `node` is under every wrapper around it: `x` of `await (x)`.
    fn unwrapped(&self, mut node: Node<'t>) -> Node<'t> {
        for _ in 0..16 {
            match self.wraps.get(&node.id()) {
                Some(inner) => node = *inner,
                None => break,
            }
        }
        node
    }

    /// The arguments in a list, where their count is certain: a spread is any number.
    fn arguments(&self, list: Node<'t>) -> Option<Vec<Node<'t>>> {
        let mut out = Vec::new();
        let mut walk = list.walk();
        for child in list.named_children(&mut walk) {
            if child.is_extra() {
                continue;
            }
            if self.spread.contains(&child.id()) || self.spread.contains(&self.unwrapped(child).id()) {
                return None;
            }
            out.push(child);
        }
        Some(out)
    }

    /// What an expression is, as a receiver or a stored value.
    fn classify(&self, node: Node<'t>) -> Receiver {
        // `await x`, `try x`, `(x)`, `x!`: what is inside.
        let node = self.unwrapped(node);
        if let Some(r) = self.by_node.get(&node.id()) {
            let name = r.name.map(|n| self.text(n)).unwrap_or("");
            return match (r.role, r.receiver, r.path) {
                (Role::Construct, _, _) => Receiver::Made(name.to_string()),
                (Role::Call, None, None)
                    if self.conv.constructs_by_call && name.starts_with(char::is_uppercase) =>
                {
                    Receiver::Made(name.to_string())
                }
                // A type's static, `Calc.getInstance()`: what it returns is the type's, far more
                // often than not.
                (Role::Call, Some(on), None) | (Role::Call, None, Some(on))
                    if on.kind().ends_with("identifier") && self.text(on).starts_with(char::is_uppercase) =>
                {
                    Receiver::Made(self.text(on).to_string())
                }
                (Role::Call, _, _) => match made_by(self.conv, name) {
                    Some(ty) => Receiver::Made(ty),
                    None => Receiver::Result(name.to_string()),
                },
                _ => Receiver::Expr,
            };
        }
        if self.is_own(node) {
            return Receiver::Own;
        }
        if node.kind().ends_with("identifier") {
            return Receiver::Name(self.text(node).to_string());
        }
        // `this.svc`: the object the code runs on, then one member.
        if node.named_child_count() == 2
            && let (Some(first), Some(second)) = (node.named_child(0), node.named_child(1))
            && self.is_own(first)
            && let Some(leaf) = last_leaf(second)
        {
            return Receiver::OwnField(self.text(leaf).to_string());
        }
        self.field_of(node).unwrap_or(Receiver::Expr)
    }

    /// A field of a field, a few deep, of what has a name: `s.forge`.
    fn field_of(&self, node: Node<'t>) -> Option<Receiver> {
        let (mut at, mut names) = (node, Vec::new());
        while let Some((on, name)) = self.fields.get(&at.id()).filter(|_| names.len() < 4) {
            names.push(self.text(*name).to_string());
            at = self.unwrapped(*on);
        }
        names.reverse();
        let on = if self.is_own(at) {
            None
        } else if at.kind().ends_with("identifier") {
            Some(self.text(at).to_string())
        } else {
            return None;
        };
        // One field of the object itself is an `OwnField`.
        (names.len() > usize::from(on.is_none())).then_some(Receiver::Field { on, names })
    }

    /// A written type with the path it is written by, without what it takes: `Svc` of `Svc<T>`, `Svc?`
    /// and `&mut Svc`, `fold::Plan`; `None` for an inferred one (`var`). A type that is what it holds
    /// (`[conventions] holders`: Rust's `Box<Plan>`) is that.
    fn written_type(&self, node: Node) -> Option<String> {
        let mut at = node;
        loop {
            let kind = at.kind();
            // Of a list or a pair no method is one of what is in it.
            if many(kind) {
                return Some(MANY.into());
            }
            if kind == "union_type" {
                let Some(one) = self.one_of(at) else { return Some(MANY.into()) };
                at = one;
                continue;
            }
            if kind.ends_with("identifier") || kind == "qualified_type" {
                let name = self.text(at);
                let last = name.rsplit([':', '.']).next().unwrap_or(name);
                let held = || {
                    let mut walk = at.parent()?.walk();
                    let args = at.parent()?.children(&mut walk).find(|c| c.kind() == "type_arguments")?;
                    let mut walk = args.walk();
                    args.named_children(&mut walk).find(|c| c.kind() != "lifetime")
                };
                if self.conv.holders.iter().any(|h| h == last)
                    && let Some(inner) = held()
                {
                    at = inner;
                    continue;
                }
                return (!matches!(name, "var" | "val" | "let" | "auto")).then(|| name.to_string());
            }
            // The type of a reference (`&'a mut Svc`) and of a generic is named so; a generic's own
            // name comes first elsewhere.
            at = at.child_by_field_name("type").or_else(|| at.named_child(0))?;
        }
    }

    /// The references in `node`, whose words the grammar does not put together.
    fn loose(&self, node: Node) -> Vec<Ref> {
        let mut text = self.bytes[node.byte_range()].to_vec();
        let mut inside = vec![node];
        while let Some(at) = inside.pop() {
            if ["string", "char", "comment"].iter().any(|k| at.kind().contains(k)) {
                let from = at.start_byte() - node.start_byte();
                text[from..from + at.byte_range().len()]
                    .iter_mut()
                    .filter(|b| **b != b'\n')
                    .for_each(|b| *b = b'_');
                continue;
            }
            let mut walk = at.walk();
            inside.extend(at.children(&mut walk));
        }
        let above = line(node) - 1;
        refs_in(&String::from_utf8_lossy(&text), self.conv, true)
            .into_iter()
            .filter(|r| r.role != Role::Other && r.name.contains(|c: char| c != '_'))
            .map(|r| Ref {
                line: r.line + above,
                column: r.column + if r.line == 1 { node.start_position().column as u32 } else { 0 },
                span: (r.span.0 + above, r.span.1 + above),
                ..r
            })
            .collect()
    }

    /// The call whose result `node` is, past what is written around it: `shop.plan()` of
    /// `shop.plan().context("…")?`. `None` where two values are taken out, one of the other.
    fn called(&self, mut node: Node<'t>, mut opened: bool) -> Option<Called> {
        let mut kept = false;
        for _ in 0..16 {
            node = match (self.opens.get(&node.id()), self.wraps.get(&node.id())) {
                (Some((_, true)), _) if opened => return None,
                (Some((inner, takes)), _) => {
                    opened |= takes;
                    kept |= !takes;
                    *inner
                }
                (None, Some(inner)) => *inner,
                (None, None) => break,
            };
        }
        let call = self.by_node.get(&node.id()).filter(|r| r.role == Role::Call)?;
        Some(Called { name: self.text(call.name?).to_string(), on: self.reached_through(call), opened, kept })
    }

    /// The one type written at `node`, and the one inside it where it is one a value is taken out
    /// of (`[conventions] openers`). Neither for a tuple, a list, a function.
    fn given(&self, node: Node) -> (Option<String>, Option<String>) {
        let (mut at, mut outer) = (node, None);
        let first_of = |at: Node| -> Option<(usize, usize)> {
            let mut walk = at.walk();
            let args = at.children(&mut walk).find(|c| c.kind().contains("type_arguments"))?;
            let mut walk = args.walk();
            let first = args.named_children(&mut walk).find(|c| c.kind() != "lifetime")?;
            Some((first.start_byte(), first.end_byte()))
        };
        for _ in 0..16 {
            let kind = at.kind();
            if many(kind) {
                break;
            }
            if kind == "union_type" {
                let Some(one) = self.one_of(at) else { break };
                at = one;
                continue;
            }
            let args = first_of(at).and_then(|(from, to)| at.descendant_for_byte_range(from, to));
            if args.is_none() && !kind.ends_with("identifier") && kind != "qualified_type" {
                let Some(next) = at.child_by_field_name("type").or_else(|| at.named_child(0)) else {
                    break;
                };
                at = next;
                continue;
            }
            let name = self.bare_type(at).to_string();
            let last = name.rsplit([':', '.']).next().unwrap_or(&name);
            let is = |of: &[String]| of.iter().any(|h| h == last);
            match args {
                Some(inner) if is(&self.conv.holders) => at = inner,
                Some(inner) if outer.is_none() && is(&self.conv.openers) => (at, outer) = (inner, Some(name)),
                _ if outer.is_some() => return (outer, Some(name)),
                _ => return (Some(name), None),
            }
        }
        (outer, None)
    }

    /// The one type a union has beside nothing at all: `Plan` of `Plan | undefined`.
    fn one_of<'n>(&self, union: Node<'n>) -> Option<Node<'n>> {
        let mut walk = union.walk();
        let mut some = union
            .named_children(&mut walk)
            .filter(|c| !matches!(self.text(*c), "undefined" | "null" | "None"));
        some.next().filter(|_| some.next().is_none())
    }

    /// Whether `ty` is a type parameter of the function whose name is `of`.
    fn own_parameter(&self, of: Node, ty: &str) -> bool {
        let Some(function) = of.parent() else { return false };
        let mut walk = function.walk();
        let list = function.children(&mut walk).find(|c| c.kind().contains("type_parameters"));
        list.is_some_and(|l| self.text(l).split(|c: char| !is_word(c)).any(|w| w == ty))
    }

    /// A type or variant as a pattern names it, without what it takes: `Run::Fold`.
    fn bare_type(&self, node: Node) -> &str {
        let text = self.text(node);
        text[..text.find('<').unwrap_or(text.len())].trim()
    }
}

/// The type a call to `name` makes by the language's custom (`[conventions] makers`): `Server` of Go's `NewServer`.
fn made_by(conv: &Conventions, name: &str) -> Option<String> {
    conv.makers
        .iter()
        .find_map(|m| name.strip_prefix(m.as_str()))
        .filter(|ty| ty.starts_with(char::is_uppercase))
        .map(str::to_string)
}

fn last_named(node: Node) -> Option<Node> {
    node.named_child(u32::try_from(node.named_child_count().checked_sub(1)?).ok()?)
}

/// The last named leaf under `node`, or itself.
fn last_leaf(node: Node) -> Option<Node> {
    let mut at = node;
    while let Some(next) = last_named(at) {
        at = next;
    }
    at.kind().ends_with("identifier").then_some(at)
}

/// What the name at byte `at` of `text` is reached through: `None` when it is bare, else the
/// word before the member access — `orders` in `orders.total(`, `orders?.total(`, `orders!!.`,
/// `Orders::total(`, `$orders->total(` — empty when that is an expression (`get().total(`).
/// The accessors are the language pack's (`[conventions] member_access`).
pub fn receiver(conv: &Conventions, text: &str, at: usize) -> Option<String> {
    let before = text[..at].trim_end();
    // An accessor that is also an arrow (`->`) is member access only against its receiver
    // (`$x->total`, `p->total`): spaced, it is Kotlin's `when` branch, a Java lambda, a return
    // type. The longest accessor that ends the text is the one written.
    let mut ops: Vec<&str> = conv.member_access.iter().map(String::as_str).collect();
    ops.sort_by_key(|op| std::cmp::Reverse(op.len()));
    let before = ops.iter().find_map(|op| {
        let rest = before.strip_suffix(op)?;
        let arrow = op.contains('>');
        (!arrow || rest.ends_with(|c: char| c.is_alphanumeric() || "_)]".contains(c))).then_some(rest)
    })?;
    Some(last_word(before.trim_end().trim_end_matches(['?', '!'])).to_string())
}

/// The letters, digits and `_` that `text` ends in.
pub(super) fn last_word(text: &str) -> &str {
    text.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or_default()
}

/// What a file's references do as its lines read: the one stand-in for `refs.scm`, for a pack
/// that has none, or a file its grammar did not parse in time. A name followed by `(` is a call,
/// or a construction after `new` or when it is capitalised; one before `=` a write; one standing
/// alone in a call's arguments, or in an object or list written there, handed on; one after an
/// accessor a member read; any other used some way the line does not say. A name followed by an
/// accessor is only the receiver of the next. No locals: a line does not say where a scope ends.
pub fn from_text(text: &str, conv: &Conventions) -> Facts {
    Facts { refs: refs_in(text, conv, false), ..Facts::default() }
}

/// `paths` where a name behind `::` is reached by path, never through an object.
fn refs_in(text: &str, conv: &Conventions, paths: bool) -> Vec<Ref> {
    let lines: Vec<&str> = text.lines().collect();
    let mut refs = Vec::new();
    for (i, &line) in lines.iter().enumerate() {
        let no = i as u32 + 1;
        for (at, name) in words(line) {
            let raw = &line[at + name.len()..];
            let after = raw.trim_start();
            let ahead = raw.trim_start_matches(['?', '!']);
            let on = receiver(conv, line, at).map(|w| match word_receiver(conv, line, at, &w) {
                Receiver::Name(w) if paths && line[..at].trim_end().ends_with("::") => Receiver::Path(w),
                on => on,
            });
            // An arrow is an accessor only written against its receiver, as in `receiver`.
            let accessor = conv.member_access.iter().any(|op| {
                let close = if op.contains('>') { ahead } else { ahead.trim_start() };
                close.starts_with(op.as_str()) && !close.starts_with("..")
            });
            if accessor {
                if on.is_some() {
                    refs.push(text_ref(name, Role::Read, (no, at), on));
                }
                continue;
            }
            let call = skip_generics(after);
            let made_new = line[..at].trim_end().strip_suffix("new").is_some_and(|b| !b.ends_with(is_word));
            if let Some(open) = call.strip_prefix('(').map(|_| call) {
                let list = split_args(open);
                let role = if made_new || on.is_none() && name.starts_with(char::is_uppercase) {
                    Role::Construct
                } else {
                    Role::Call
                };
                let mut r = text_ref(name, role, (no, at), on);
                if let Some(list) = list {
                    r.args = Some(list.len());
                    r.argv = list.iter().map(|a| value_of(conv, a)).collect();
                }
                refs.push(r);
                continue;
            }
            let assigned = after
                .strip_prefix('[')
                .and_then(|rest| Some(rest[rest.find(']')? + 1..].trim_start()))
                .unwrap_or(after);
            let value = ["??=", "||=", "&&=", "="]
                .iter()
                .find_map(|op| assigned.strip_prefix(op))
                .filter(|v| !v.starts_with(['=', '>']));
            if let Some(value) = value {
                let mut r = text_ref(name, Role::Write, (no, at), on);
                r.value = Some(value_of(conv, value.trim().trim_end_matches(';')));
                r.span = (no, statement_end(&lines, i));
                refs.push(r);
                continue;
            }
            let head = line[..at].trim_end_matches(|c: char| is_word(c) || ".?$".contains(c)).trim_end();
            let alone = head.ends_with(['(', ',', '{', '['])
                && (after.starts_with([',', ')', '}', ']']) || after.is_empty());
            if alone && in_call(head) {
                refs.push(text_ref(name, Role::Pass, (no, at), on));
            } else {
                let role = if on.is_some() { Role::Read } else { Role::Other };
                refs.push(text_ref(name, role, (no, at), on));
            }
        }
    }
    refs
}

/// Whether the end of `head` sits inside a call's parentheses: a `(` it leaves open, with any
/// object or list opened since.
fn in_call(head: &str) -> bool {
    let mut open: Vec<char> = Vec::new();
    for c in head.chars() {
        match c {
            '(' | '{' | '[' => open.push(c),
            ')' | '}' | ']' => {
                open.pop();
            }
            _ => {}
        }
    }
    open.contains(&'(')
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Every identifier on `line`, with its byte offset.
fn words(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in line.char_indices().chain([(line.len(), ' ')]) {
        match (start, is_word(c)) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                if !line[s..i].starts_with(|c: char| c.is_ascii_digit()) {
                    out.push((s, &line[s..i]));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn text_ref(name: &str, role: Role, (line, at): (u32, usize), receiver: Option<Receiver>) -> Ref {
    Ref {
        name: name.to_string(),
        role,
        line,
        column: at as u32,
        span: (line, line),
        receiver,
        on: None,
        home: None,
        args: None,
        argv: Vec::new(),
        value: None,
    }
}

/// The receiver `word` (from `receiver`) is: the object the code runs on, a field of it
/// (`this.svc.total(`), a name, or an expression when it is empty.
fn word_receiver(conv: &Conventions, line: &str, at: usize, word: &str) -> Receiver {
    if word.is_empty() {
        return made_before(conv, line, at).unwrap_or(Receiver::Expr);
    }
    if conv.self_words.iter().any(|w| w == word) {
        return Receiver::Own;
    }
    let start = line[..at].rfind(word).unwrap_or(0);
    match receiver(conv, line, start) {
        Some(outer) if conv.self_words.contains(&outer) => Receiver::OwnField(word.to_string()),
        _ => Receiver::Name(word.to_string()),
    }
}

/// What the call that ends right before the accessor in front of byte `at` returns, as
/// `value_of` reads it: `new J1()` in `new J1().run(`.
fn made_before(conv: &Conventions, line: &str, at: usize) -> Option<Receiver> {
    let before = line[..at].trim_end();
    let op = conv.member_access.iter().find(|op| before.ends_with(op.as_str()))?;
    let call = before[..before.len() - op.len()].trim_end().trim_end_matches(['?', '!']);
    let mut depth = 0;
    let open = call.char_indices().rev().find_map(|(i, c)| {
        match c {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        None
    })?;
    let head = call[..open].trim_end_matches(|c: char| is_word(c) || c == '.');
    let start = head.strip_suffix("new ").map_or(head.len(), str::len);
    Some(value_of(conv, &call[start..]))
}

/// `text` past a type's arguments written right after a name (`<String, Long>(`).
fn skip_generics(text: &str) -> &str {
    if !text.starts_with('<') {
        return text;
    }
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return text[i + 1..].trim_start();
                }
            }
            '(' | ')' | ';' | '=' => return text,
            _ => {}
        }
    }
    text
}

/// The arguments of the call `text` opens with `(`, where their count is certain: not with a
/// spread or splat, a `<` that may open a type's arguments, a closure after the parentheses, or
/// a list the line does not close.
fn split_args(text: &str) -> Option<Vec<&str>> {
    let (mut depth, mut quote, mut from, mut out) = (0usize, None::<char>, 1usize, Vec::new());
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, '<') if depth == 1 => return None,
            (None, ',') if depth == 1 => {
                out.push(text[from..i].trim());
                from = i + 1;
            }
            (None, ')' | ']' | '}') => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let last = text[from..i].trim();
                    if !last.is_empty() || !out.is_empty() {
                        out.push(last);
                    }
                    if text[i + 1..].trim_start().starts_with('{')
                        || out.iter().any(|a| a.contains("...") || a.starts_with('*'))
                    {
                        return None;
                    }
                    return Some(out);
                }
            }
            _ => {}
        }
    }
    None
}

/// What an argument or a stored value written as `text` is: an object made there (`new Svc(`,
/// `Svc(`, a type's static `Calc.get()`), what a call returns, the object the code runs on, a
/// field of it, a name, or another expression.
fn value_of(conv: &Conventions, text: &str) -> Receiver {
    let text = text.trim();
    let text = text.strip_prefix("await ").unwrap_or(text).trim();
    let made = text.strip_prefix("new ").is_some();
    let text = text.strip_prefix("new ").unwrap_or(text).trim();
    let head: &str = &text[..text.find(|c: char| !(is_word(c) || c == '.')).unwrap_or(text.len())];
    if head.is_empty() {
        return Receiver::Expr;
    }
    let rest = skip_generics(&text[head.len()..]);
    if !rest.starts_with('(') {
        if !rest.is_empty() {
            return Receiver::Expr;
        }
        if conv.self_words.iter().any(|w| w == head) {
            return Receiver::Own;
        }
        return match head.split_once('.') {
            None => Receiver::Name(head.to_string()),
            Some((own, field)) if conv.self_words.iter().any(|w| w == own) && !field.contains('.') => {
                Receiver::OwnField(field.to_string())
            }
            Some(_) => Receiver::Expr,
        };
    }
    let last = head.rsplit('.').next().unwrap_or(head);
    let first = head.split('.').next().unwrap_or(head);
    if let Some(ty) = made_by(conv, last).filter(|_| !made) {
        Receiver::Made(ty)
    } else if made || last.starts_with(char::is_uppercase) {
        Receiver::Made(last.to_string())
    } else if head.contains('.') && first.starts_with(char::is_uppercase) {
        Receiver::Made(first.to_string())
    } else {
        Receiver::Result(last.to_string())
    }
}

/// The last line of the statement that starts on line `i`: where its brackets close.
fn statement_end(lines: &[&str], i: usize) -> u32 {
    let mut depth = 0i32;
    for (j, line) in lines.iter().enumerate().skip(i) {
        depth += line.chars().filter(|c| "([{".contains(*c)).count() as i32
            - line.chars().filter(|c| ")]}".contains(*c)).count() as i32;
        if depth <= 0 {
            return j as u32 + 1;
        }
    }
    lines.len() as u32
}

/// `text` parsed as `lang`; `None` where the grammar does not load or the parse runs past its
/// budget.
pub fn parse(lang: super::lang::Lang, text: &str) -> Option<Tree> {
    let language = lang.language()?;
    super::pack::with_parser(&language, |parser| {
        let _busy = lang.pack().busy(lang.name(), super::pack::Timed::Grammar);
        super::pack::parse_within(parser, text, &lang.pack().fingerprint())
    })
    .flatten()
}

/// `text` read as `lang` for its facts: by its pack's `refs.scm` where it has one and `tree`, the
/// text's parse, is there; else as its lines read (`from_text`), as when the parse ran past its
/// budget. A pack with `locals.scm` alone has its locals read by that and the rest off its lines.
pub fn of(lang: super::lang::Lang, text: &str, tree: Option<&Tree>) -> Facts {
    let conv = &lang.pack().manifest.conventions;
    match (lang.pack().facts_query(), tree) {
        (Some(query), Some(tree)) => {
            let read = Facts::read(&query, tree.root_node(), text, conv);
            match lang.pack().refs {
                Some(_) => read,
                None => Facts { refs: refs_in(text, conv, false), ..read },
            }
        }
        _ => from_text(text, conv),
    }
}

#[cfg(test)]
mod tests {
    use super::Receiver::*;
    use super::*;
    use crate::intel::lang::Lang;

    fn facts(lang: &str, text: &str) -> Facts {
        let lang = Lang::named(lang).unwrap();
        assert!(lang.pack().facts_query().is_some(), "{} has refs.scm", lang.name());
        of(lang, text, parse(lang, text).as_ref())
    }

    fn one<'a>(f: &'a Facts, line: u32, name: &'a str, role: Role) -> &'a Ref {
        f.at(line, name).find(|r| r.role == role).unwrap_or_else(|| {
            panic!(
                "{name} {role:?} on {line}: {:#?}",
                f.refs.iter().filter(|r| r.line == line).collect::<Vec<_>>()
            )
        })
    }

    /// `a, b, c := x, y, z` gives each name its own value, and of `a, err := f()` only the first.
    #[test]
    fn go_names_have_the_value_at_their_place() {
        let f = facts("go", "package a\n\nfunc f() {\n\ta, b, c := x, y, z\n\tv, err := w\n}\n");
        let value = |name: &str| f.locals.iter().find(|l| l.name == name).unwrap().value.clone();
        let named = |s: &str| Some(Name(s.into()));
        assert_eq!(
            ["a", "b", "c", "v", "err"].map(value),
            [named("x"), named("y"), named("z"), named("w"), None]
        );
    }

    /// One program in each language, the same lines in each: a typed local made new, a call on a
    /// new object, a field written, a function and a method handed on, a bare call.
    #[test]
    fn every_language_says_what_its_references_do() {
        let programs: &[(&str, &str, Option<usize>)] = &[
            (
                "typescript",
                "class A {\n  m(p: number, q?: string) {\n    const x: Svc = new Svc<T>(1, 2);\n    let y = new J1().run(a, b);\n    this.client = createClient();\n    svc.total(fn, this.render);\n    go();\n  }\n}\n",
                Some(2),
            ),
            (
                "javascript",
                "class A {\n  m(p, q) {\n    const x = new Svc(1, 2);\n    let y = new J1().run(a, b);\n    this.client = createClient();\n    svc.total(fn, this.render);\n    go();\n  }\n}\n",
                Some(2),
            ),
            (
                "java",
                "class A {\n    void m(int p) {\n        Svc x = new Svc<T>(1, 2);\n        var y = new J1().run(a, b);\n        this.client = createClient();\n        svc.total(fn, this::render);\n        go();\n    }\n}\n",
                Some(2),
            ),
            (
                "csharp",
                "class A {\n    void m(int p) {\n        Svc x = new Svc<T>(1, 2);\n        var y = new J1().run(a, b);\n        this.client = createClient();\n        svc.total(fn, this.render);\n        go();\n    }\n}\n",
                Some(2),
            ),
            (
                "kotlin",
                "class A {\n    fun m(p: Int) {\n        val x: Svc = Svc(1, 2)\n        val y = J1().run(a) { it }\n        this.client = createClient()\n        svc.total(fn, this::render)\n        go()\n    }\n}\n",
                None,
            ),
            (
                "swift",
                "class A {\n    func m(p: Int) {\n        let x: Svc = Svc(1, 2)\n        let y = J1().run(a) { $0 }\n        self.client = createClient()\n        svc.total(fn, self.render)\n        go()\n    }\n}\n",
                None,
            ),
            (
                "rust",
                "impl A {\n    fn m(&mut self, p: i32) {\n        let x: Svc = Svc { a: 1 };\n        let y = J1 { a: 1 }.run(a, b);\n        self.client = create_client();\n        svc.total(f, self.render);\n        go();\n    }\n}\n",
                Some(2),
            ),
            (
                "python",
                "class A:\n    def m(self, p: int):\n        x: Svc = Svc(1, 2)\n        y = J1().run(a, b)\n        self.client = create_client()\n        svc.total(fn, self.render)\n        go()\n",
                Some(2),
            ),
        ];
        for (lang, text, run_args) in programs {
            let f = facts(lang, text);
            let x = f.local("x", (5, 99)).unwrap_or_else(|| panic!("{lang}: {:#?}", f.locals));
            if *lang != "javascript" {
                assert_eq!(x.ty.as_deref(), Some("Svc"), "{lang}");
            }
            if !matches!(*lang, "rust") {
                assert_eq!(x.value, Some(Made("Svc".into())), "{lang}");
            }
            let run = one(&f, 4, "run", Role::Call);
            assert_eq!(run.receiver, Some(Made("J1".into())), "{lang}: a call on a new object");
            assert_eq!(run.args, *run_args, "{lang}: a trailing closure leaves the count open");
            let client = one(&f, 5, "client", Role::Write);
            assert_eq!(client.receiver, Some(Own), "{lang}");
            let made = ["createClient", "create_client"][usize::from(matches!(*lang, "rust" | "python"))];
            assert_eq!(
                client.value,
                Some(Result(made.into())),
                "{lang}: a function's result is no object made here"
            );
            let total = one(&f, 6, "total", Role::Call);
            assert_eq!(total.receiver, Some(Name("svc".into())), "{lang}");
            assert_eq!(one(&f, 6, "render", Role::Pass).receiver, Some(Own), "{lang}: a method handed on");
            assert!(
                one(&f, 6, ["fn", "f"][usize::from(*lang == "rust")], Role::Pass).receiver.is_none(),
                "{lang}"
            );
            let go = one(&f, 7, "go", Role::Call);
            assert_eq!((go.receiver.as_ref(), go.args), (None, Some(0)), "{lang}");
            assert!(f.local("p", (3, 99)).is_some(), "{lang}: a parameter is a local");
            assert!(f.local("x", (2, 99)).is_none(), "{lang}: not before it is declared");
        }
    }

    /// A method's parameters in order, and what a call passes as the types its locals are
    /// written with.
    #[test]
    fn parameters_and_the_types_a_call_passes() {
        let f = facts(
            "java",
            "class A {\n    Loan load(Long id, Map<String, Long> m) {\n        Command c = make();\n        return svc.load(id, c, x.y(), z);\n    }\n}\n",
        );
        let params: Vec<_> =
            f.parameters((2, 5), (2, 45)).iter().map(|l| (l.name.as_str(), l.ty.clone())).collect();
        assert_eq!(params, [("id", Some("Long".into())), ("m", Some("Map".into()))]);
        assert_eq!(
            f.argument_types(4, "load"),
            Some(vec![Some("Long".into()), Some("Command".into()), None, None])
        );
    }

    #[test]
    fn a_class_keeps_its_own_instance() {
        let f = facts(
            "typescript",
            "class Calc {\n  static get() {\n    Calc.instance = new Calc();\n    Calc.list[id] = new Calc();\n  }\n}\n",
        );
        for line in [3, 4] {
            let w = f
                .at(line, if line == 3 { "instance" } else { "list" })
                .find(|r| r.role == Role::Write)
                .unwrap();
            assert_eq!(
                (w.receiver.clone(), w.value.clone()),
                (Some(Name("Calc".into())), Some(Made("Calc".into())))
            );
        }
        let java = facts(
            "java",
            "class Db {\n    static Db get() {\n        instance = new Db();\n        return instance;\n    }\n}\n",
        );
        let w = java.at(3, "instance").find(|r| r.role == Role::Write).unwrap();
        assert_eq!((w.receiver.clone(), w.value.clone()), (None, Some(Made("Db".into()))));
    }

    /// Go says the same of the same lines, with a receiver of its own.
    #[test]
    fn go_says_what_its_references_do() {
        assert_eq!(facts("python", "def f(*a):\n    g(*a)\n").args(2, "g"), None, "a splat is any number");

        let go = facts(
            "go",
            "package a\n\nfunc (s *A) M(p int) {\n\tvar x Svc = Svc{a: 1}\n\ty := NewJ1().Run(a, b)\n\ts.client = createClient()\n\tsvc.Total(fn, s.render)\n\tgoo()\n}\n",
        );
        assert_eq!(
            go.local("x", (5, 99)).map(|l| (l.ty.clone(), l.value.clone())),
            Some((Some("Svc".into()), Some(Made("Svc".into()))))
        );
        assert_eq!(one(&go, 5, "Run", Role::Call).receiver, Some(Made("J1".into())), "`NewJ1` makes a `J1`");
        let client = one(&go, 6, "client", Role::Write);
        assert_eq!(
            (client.receiver.clone(), client.value.clone()),
            (Some(Name("s".into())), Some(Result("createClient".into())))
        );
        assert_eq!(one(&go, 7, "render", Role::Pass).receiver, Some(Name("s".into())));
        assert!(one(&go, 7, "fn", Role::Pass).receiver.is_none());
        assert_eq!(one(&go, 8, "goo", Role::Call).args, Some(0));
        assert_eq!(
            go.local("s", (4, 99)).and_then(|l| l.ty.clone()),
            Some("A".into()),
            "the method's receiver is a local"
        );
        assert_eq!(facts("go", "package a\n\nfunc f() {\n\tg(xs...)\n}\n").args(4, "g"), None);

        // What a Go local is made as: through `&`, by a `New…` function, from another package.
        let made = facts(
            "go",
            "package a\n\nfunc f() {\n\ts := &Server{}\n\tt := NewServer()\n\tu := (&web.Server{})\n\tv := app.NewServer()\n\terr := errors.New(\"x\")\n}\n",
        );
        let value = |name: &str, line: u32| made.local(name, (line, 99)).and_then(|l| l.value.clone());
        for (name, line) in [("s", 4), ("t", 5), ("u", 6), ("v", 7)] {
            assert_eq!(value(name, line), Some(Made("Server".into())), "{name}");
        }
        assert_eq!(value("err", 8), Some(Result("New".into())), "`New` alone names no type");
    }

    /// What belongs to its type rather than to each object made: a static field or method, a
    /// companion object's.
    #[test]
    fn what_belongs_to_its_type() {
        let statics = |lang: &str, src: &str| facts(lang, src).statics;
        let pairs = |v: &[(&str, u32)]| v.iter().map(|(n, l)| (n.to_string(), *l)).collect::<Vec<_>>();
        assert_eq!(
            statics(
                "java",
                "class A {\n    private static A inst;\n    private A next;\n    static A get() { return inst; }\n    A add() { return next; }\n}\n"
            ),
            pairs(&[("get", 4), ("inst", 2)])
        );
        assert_eq!(
            statics(
                "typescript",
                "class C {\n  static instance: C;\n  next: C;\n  static get() {}\n  add() {}\n}\n"
            ),
            pairs(&[("get", 4), ("instance", 2)])
        );
        assert_eq!(
            statics(
                "javascript",
                "class C {\n  static instance;\n  next;\n  static get() {}\n  add() {}\n}\n"
            ),
            pairs(&[("get", 4), ("instance", 2)])
        );
        assert_eq!(
            statics(
                "swift",
                "class A {\n    static var inst: A? = nil\n    var next: A? = nil\n    static func get() {}\n    func add() {}\n}\n"
            ),
            pairs(&[("get", 4), ("inst", 2)])
        );
        assert_eq!(
            statics(
                "kotlin",
                "class A {\n    var next: A? = null\n    companion object {\n        var inst: A? = null\n        fun get() {}\n    }\n}\n"
            ),
            pairs(&[("get", 5), ("inst", 4)])
        );
    }

    /// A name used as a type is a reference of its own, beside a static called on the type.
    #[test]
    fn a_type_used_beside_its_static() {
        let f = facts(
            "java",
            "class A {\n    Calc m() {\n        List<Calc> xs = Calc.all();\n        return (Calc) o;\n    }\n}\n",
        );
        for line in [2, 3, 4] {
            assert!(f.at(line, "Calc").any(|r| r.role == Role::Type), "line {line}");
        }
        assert_eq!(f.receiver(3, "all"), Some(Some(&Name("Calc".into()))));
    }

    /// One table for every language that has `locals.scm` alone: the line each name is used on, and the one it
    /// means is declared on, 0 for one that is no local.
    #[test]
    fn every_language_finds_its_locals() {
        let table: &[(&str, &str, &str)] = &[
            (
                "bash",
                r#"top=1
f() {
  local a=1 b c="$top"
  zone="$1"
  for i in 1 2; do echo "$i ${a}"; done
  read -r one two
  echo "$zone" "$b" "$two" "$i"
}
echo "$a"
"#,
                "top:3:1 a:5:3 i:5:5 zone:7:4 b:7:3 two:7:6 a:9:0",
            ),
            (
                "csharp",
                r#"class A {
  int this[int row] => row * 2;
  void F(List<int> xs, int top) {
    var q = from x in xs let t = x + top where t > 1 join o in xs on t equals o into g orderby t select new { x, g };
    var z = from y in xs group y by y.Id into w select w.Key + top;
    foreach (var (k, v) in xs) { use(k, v); }
    if (o is Foo hit && xs.TryGet(k, out var got)) { use(hit, got); }
    use(q, z);
  }
}
"#,
                "row:2:2 x:4:4 t:4:4 g:4:4 xs:4:3 w:5:5 top:5:3 k:6:6 v:6:6 hit:7:7 got:7:7 q:8:4 z:8:5",
            ),
            (
                "bicep",
                r#"param names array
var out = [for (one, i) in names: { a: one, b: i }]
resource r 'a@1' = [for q in names: { a: q }]
var two = map(names, x => x)
"#,
                "one:2:2 i:2:2 q:3:3 x:4:4 names:3:0",
            ),
            (
                "c",
                r#"static int go(struct node *n, const char *key, int (*cb)(int)) {
  int a = 1, b, *p = &a;
  char buf[10];
  for (size_t i = 0; i < 3; i++) { int inner = i; use(inner, buf[i]); }
  return go(a + b + *p, cb, n, key);
}
int other(void) { return a; }
"#,
                "a:5:2 b:5:2 p:5:2 cb:5:1 n:5:1 key:5:1 buf:4:3 i:4:4 inner:4:4 go:5:0 a:7:0",
            ),
            (
                "cpp",
                r#"int go(const std::vector<T>& xs, Foo&& f, int d = 3) {
  auto total = 0; Foo x(1); const Bar& r = x;
  for (auto& e : xs) total += e;
  for (const auto& [k, v] : map) use(k, v);
  auto fn = [&, z = 1](int m) { return m + z; };
  try { } catch (const std::exception& ex) { log(ex); }
  if (auto it = m.find(1); it != m.end()) { }
  return total + f + d + r;
}
"#,
                "xs:3:1 e:3:3 k:4:4 v:4:4 m:5:5 z:5:5 ex:6:6 it:7:7 total:8:2 f:8:1 d:8:1 r:8:2 x:2:2",
            ),
            (
                "objc",
                r#"@implementation Foo
- (void)take:(NSString *)name with:(int)count {
  NSString *key = name; int a = 1, b;
  for (NSString *x in names) { use(x); }
  [self go:^(NSError *err, id obj) { log(err, obj); }];
  use(key, a, b, count);
}
@end
void fn(int z) { int q = z; use(q); }
"#,
                "name:3:2 x:4:4 err:5:5 obj:5:5 key:6:3 a:6:3 b:6:3 count:6:2 z:9:9 q:9:9",
            ),
            (
                "zig",
                r#"fn go(a: u8, comptime T: type) !void {
    const x = a;
    var y: T = 2;
    for (items, 0..) |item, i| { use(item, i); }
    if (maybe) |value| { use(value); } else |err| { return err; }
    foo() catch |e| return e;
    switch (u) { .a => |v| use(v), else => {} }
    y = x;
    use(x, y);
}
"#,
                "a:2:1 T:3:1 item:4:4 i:4:4 value:5:5 err:5:5 e:6:6 v:7:7 x:9:2 y:9:3",
            ),
            (
                "haskell",
                r#"go a (Just b) xs@(y:ys) = do
  c <- get
  let d = c + 1
      e z = z
  forM_ xs $ \(i, j) -> print i
  case a of
    Left l -> w l
    Right (Foo {bar = r}) | Just q <- l -> helper q
    Up {deep} (A (B (C (D v)))) -> deep v
  where
    w = b
    helper m = m
other = go
all = [o | (o, _) <- pairs]
"#,
                "a:6:1 b:11:1 xs:5:1 c:3:2 z:4:4 i:5:5 l:7:7 w:7:11 q:8:8 helper:8:12 v:9:9 deep:9:9 m:12:12 go:13:0 o:14:14",
            ),
            (
                "julia",
                r#"function go(a, b::Int, c=1, rest...; kw=2) where T
    x = a
    p, q = pair(kw)
    for i in 1:3, (k, v) in d
        z = i + k
    end
    f = (m, n) -> m + n
    g = o -> o
    [u for u in rest]
    map(xs) do el; el; end
    return x + q + b + c
end
short(s) = s + 1
"#,
                "a:2:1 kw:3:1 i:5:4 k:5:4 m:7:7 n:7:7 o:8:8 rest:9:1 u:9:9 el:10:10 x:11:2 q:11:3 b:11:1 c:11:1 s:13:13",
            ),
            (
                "perl",
                r#"sub go {
  my ($self, $name, @rest) = @_;
  my $x = 1; my %h;
  foreach my $i (@rest) { print $i, $h{a}, $rest[0]; }
  my $f = sub ($z, $w = 1) { $z };
  return $self->run($name, $x);
}
"#,
                "rest:4:2 $i:4:4 h:4:3 $z:5:5 $self:6:2 $name:6:2 $x:6:3",
            ),
            (
                "terraform",
                r#"locals {
  a = [for k, v in var.x : v.id if k != ""]
  b = { for s in var.y : s.id => s }
  c = v
}
"#,
                "v:2:2 k:2:2 s:3:3 v:4:0",
            ),
            (
                "groovy",
                r#"class A {
  String go(String name, int n = 1, other) {
    def x = 1
    final List<String> ys = []
    for (e in ys) { use(e) }
    ys.each { it -> use(it) }
    try { run() } catch (IOException ex) { log(ex) }
    return use(x, ys, name, n, other)
  }
  void run() { int count; Foo it2; def bare; use(count, it2, bare); println total; use(total) }
}
"#,
                "e:5:5 it:6:6 ex:7:7 x:8:3 ys:8:4 name:8:2 n:8:2 other:8:2 count:10:10 it2:10:10 bare:10:10 total:10:0",
            ),
            (
                "ruby",
                r#"def go(a, b = 1, *rest, key:, kw: 2, **opts, &blk)
  x = 1
  y, z = pair
  xs.each { |i, (j, k)| puts i, k }
  xs.each do |m| puts m end
  begin; run; rescue Foo => e; puts e; end
  use(a, b, rest, key, kw, opts, blk, x, z)
end
"#,
                "i:4:4 k:4:4 m:5:5 e:6:6 a:7:1 b:7:1 rest:7:1 key:7:1 kw:7:1 opts:7:1 blk:7:1 x:7:2 z:7:3",
            ),
            (
                "php",
                r#"<?php
function go(string $a, ?Foo $b = null, int ...$rest) {
  $x = 1; [$p, $q] = pair();
  foreach ($a as $k => $v) { echo $v; }
  foreach ($a as $w) { echo $w; }
  $f = function ($n) use ($x) { return $n; };
  $g = fn(int $o) => $o;
  try { } catch (Foo $e) { log($e); }
  return use($a, $b, $rest, $x, $q);
}
"#,
                "$v:4:4 $w:5:5 $x:6:3 $n:6:6 $o:7:7 $e:8:8 $a:9:2 $b:9:2 $rest:9:2 $x:9:3 $q:9:3",
            ),
            (
                "scala",
                r#"class A {
  def go(a: Int, b: String = "")(implicit c: Ctx): Int = {
    val x = 1; var y: Int = 2
    val (p, q) = pair
    for { i <- xs; j = i } yield j
    xs.map(m => m + 1)
    xs.map { case (k, v) => k; case Foo(w) => w; case t: Bar => t }
    xs.map((n: Int) => n)
    xs match { case h :: t => h + t; case all @ None => all + None; case Up(Foo(`n`, z)) => z + n }
    for { (l, r) <- xs } yield l + r
    use(a, b, c, x, y, q)
  }
}
"#,
                "i:5:5 j:5:5 m:6:6 k:7:7 w:7:7 t:7:7 n:8:8 h:9:9 t:9:9 all:9:9 None:9:0 z:9:9 l:10:10 r:10:10 a:11:2 b:11:2 c:11:2 x:11:3 y:11:3 q:11:4",
            ),
            (
                "lua",
                r#"local function go(a, b)
  local x, y = 1, 2
  for i = 1, 3 do print(i) end
  for k, v in pairs(t) do print(k, v) end
  local f = function(m) return m end
  return a + b + x + y
end
"#,
                "i:3:3 k:4:4 v:4:4 m:5:5 a:6:1 b:6:1 x:6:2 y:6:2",
            ),
            (
                "elixir",
                r#"defmodule A do
  def go(a, %{id: b} = map, [h | t], c \\ 1) when is_nil(a) do
    x = a
    {:ok, y} = f(x)
    run(fn m, {n, o} -> m + o end)
    case x do
      {:error, e} -> e
      %Foo{id: id} -> id
    end
    for i <- t, do: i
    with {:ok, w} <- z(), do: w
    use(b, map, h, c, y)
    %{"id" => key, in: %{deep: %{it: it}}} = a
    <<size::8, rest::binary-size(size)>> = it
    fn ^a, s when s > 1 -> s + key + rest end
  end
end
"#,
                "a:3:2 x:4:3 m:5:5 o:5:5 e:7:7 id:8:8 t:10:2 i:10:10 w:11:11 b:12:2 map:12:2 h:12:2 c:12:2 y:12:4 it:14:13 size:14:14 s:15:15 key:15:13 rest:15:14 a:15:2",
            ),
            (
                "r",
                r#"go <- function(a, b = 1, ...) {
  x <- 1
  3 -> z
  for (i in 1:3) print(i)
  f <- function(m) m
  use(a, b, x, z)
}
"#,
                "i:4:4 m:5:5 a:6:1 b:6:1 x:6:2 z:6:3",
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        std::process::Command::new("git").arg("init").arg("-q").arg(dir.path()).status().unwrap();
        let git = crate::git::Git::open(dir.path()).unwrap();
        let mut wrong = Vec::new();
        for (lang, src, uses) in table {
            let f = facts(lang, src);
            let ending = Lang::named(lang).unwrap().pack().manifest.extensions[0].clone();
            let file = format!("a.{}", ending.trim_start_matches('.'));
            std::fs::write(dir.path().join(&file), src).unwrap();
            let declared_too = super::super::symbols::parse(Lang::named(lang).unwrap(), src).symbols;
            for of in uses.split(' ') {
                let mut of = of.split(':');
                let (name, used, declared) = (of.next().unwrap(), of.next().unwrap(), of.next().unwrap());
                let used: u32 = used.parse().unwrap();
                let text = src.lines().nth(used as usize - 1).unwrap();
                let at = text.rfind(name).unwrap_or_else(|| panic!("{lang}: {name} on {used}")) as u32;
                let found = f.local(name, (used, at)).map_or(0, |l| l.line);
                if found.to_string() != declared {
                    wrong.push(format!("{lang}: {name} on {used} is of {found}, not {declared}"));
                }
                // And a click there is not taken for a click on something else.
                let bare = name.trim_start_matches('$');
                let by_name =
                    declared_too.iter().any(|s| s.line == found && s.name.trim_start_matches('$') == bare);
                let spot = super::super::peek::Spot { line: used, column: at, text: text.to_string() };
                let clicked =
                    super::super::peek::on_the_spot(&git, &file, name, &spot, 1).map_or(0, |d| d.line);
                if !by_name && clicked != found {
                    wrong.push(format!("{lang}: a click on {name} on {used} shows {clicked}, not {found}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// A pack without `refs.scm` reads its references off the lines: the same answers, where a
    /// line says them.
    #[test]
    fn a_file_without_refs_is_read_off_its_lines() {
        let conv = Conventions::default();
        let f = from_text(
            "class A {\n    void m() {\n        Svc x = new Svc<T>(1, 2);\n        var y = new J1().run(a, b);\n        this.client = createClient();\n        svc.total(fn, this.render);\n        go();\n        Calc.instance ??= new Calc();\n        List<Calc> xs = Calc.all();\n        use({ a, load }, [b]);\n        f(...rest);\n        this.cache = new Cache(\n            opts);\n    }\n}\n",
            &conv,
        );
        assert_eq!(one(&f, 3, "Svc", Role::Construct).args, Some(2));
        assert_eq!(one(&f, 4, "run", Role::Call).receiver, Some(Made("J1".into())));
        let client = one(&f, 5, "client", Role::Write);
        assert_eq!(
            (client.receiver.clone(), client.value.clone()),
            (Some(Own), Some(Result("createClient".into())))
        );
        assert_eq!(one(&f, 6, "total", Role::Call).receiver, Some(Name("svc".into())));
        assert_eq!(one(&f, 6, "render", Role::Pass).receiver, Some(Own));
        assert!(one(&f, 6, "fn", Role::Pass).receiver.is_none());
        assert_eq!(one(&f, 7, "go", Role::Call).args, Some(0));
        let kept = one(&f, 8, "instance", Role::Write);
        assert_eq!(
            (kept.receiver.clone(), kept.value.clone()),
            (Some(Name("Calc".into())), Some(Made("Calc".into())))
        );
        assert!(f.at(9, "Calc").any(|r| r.role == Role::Other), "a type beside its static, used");
        for name in ["a", "load", "b"] {
            assert!(
                one(&f, 10, name, Role::Pass).receiver.is_none(),
                "{name}, in an object or a list argument"
            );
        }
        let kept = from_text("const opts = { a, load };\nlet x, y;\n", &conv);
        assert!(!kept.refs.iter().any(|r| r.role == Role::Pass), "not inside a call: {:?}", kept.refs);
        assert_eq!(f.receiver(9, "all"), Some(Some(&Name("Calc".into()))));
        assert_eq!(f.args(11, "f"), None, "a spread is any number");
        assert_eq!(
            one(&f, 12, "cache", Role::Write).span,
            (12, 13),
            "a write runs to where its brackets close"
        );
    }
}
