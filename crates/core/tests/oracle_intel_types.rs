//! Law: a method called on a variable is followed to the type the variable has by the declarations
//! it goes through, and to no other type with a method of that name; where a declaration does not
//! say it, the call is not followed.
//!
//! Source: docs/code-intelligence.md §12, "What a call is not": every call on a chain is known by its
//! type, an implementation or an import, never by its name alone. Written after three breaks whose
//! doors were missed because a variable had no type.
//! Domain: Rust. Six functions, each up to three bindings of one name that hide each other, each to
//! one of three types with the same method, two of them of one name: a parameter, what a function,
//! a method or a static returns, that out of its `Result` or `Option` in seven ways, and what a
//! variant, a struct or a field holds, of a parameter too; what a function is handed by the call it is
//! given to; both branches of an `if` or a `match`; what stands across from it in a pair; what the name itself gives, bound to that name again; and
//! ways that no declaration read here gives a type by. The method is called after each or not, as a statement, on a line of a macro, or on the call itself.
//! Reference: `expected`, the type each binding was written with.
//! Production path: `intel::impact` then `intel::entrypoints`, what `murdock intel entrypoints`
//! and the Reach card call.
//! Prove it rejects: `the_check_sees_a_function_too_many_and_one_too_few`.

mod oracle;
mod support;

use std::collections::BTreeSet;

use murdock_core::intel::framework;
use proptest::prelude::*;
use support::reach::{commits_all, doors_are, reached};
use support::repo;
use support::tool::write;

/// The types, as written and as a word of a name. The change is to the first one's method.
const TYPES: [(&str, &str); 3] = [("fold::Plan", "fold"), ("merge::Plan", "merge"), ("deed::Deed", "deed")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Returned,
    Borrowed,
    ByMethod,
    ByStatic,
    Question,
    Context,
    Unwrapped,
    Matched,
    LetElse,
    IfLet,
    Variant,
    Named,
    Boxed,
    /// Kept in the `Result`: the method would be the `Result`'s.
    Kept,
    /// One of two in a tuple, one of a list, or what nothing here declares.
    Pair,
    Listed,
    Stranger,
    /// The other side of a `Result`, by a name that an enum of the repository has a variant of.
    Failed,
    /// By a method that only has the name of one of `Result`'s.
    Misnamed,
    /// What `x` itself gives, under its own name.
    Onward,
    OnwardIf,
    /// What the method itself gives, under the name it is called on.
    Told,
    ToldIf,
    /// What a function is handed: `x` of `shop.lent(1, |_, x| …)`, by a method, a function whose bound is
    /// in front or behind, or the one thing a library's type holds.
    Handed,
    HandedBound,
    HandedWhere,
    HandedByLibrary,
    /// The other argument of that function, which is none of the three.
    HandedBeside,
    /// A field of a parameter, and one of a field of it.
    FieldOf,
    FieldOfField,
    /// Both branches of an `if` or a `match`, one that returns left out.
    IfElse,
    MatchArms,
    /// Two branches of two types cannot be (the compiler says so), but one that nothing types can.
    IfUnknown,
    /// One of two in a tuple, written out on the other side.
    Across,
}

const WAYS: [Way; 34] = [
    Way::Returned,
    Way::Borrowed,
    Way::ByMethod,
    Way::ByStatic,
    Way::Question,
    Way::Context,
    Way::Unwrapped,
    Way::Matched,
    Way::LetElse,
    Way::IfLet,
    Way::Variant,
    Way::Named,
    Way::Boxed,
    Way::Kept,
    Way::Pair,
    Way::Listed,
    Way::Stranger,
    Way::Failed,
    Way::Misnamed,
    Way::Onward,
    Way::OnwardIf,
    Way::Told,
    Way::ToldIf,
    Way::Handed,
    Way::HandedBound,
    Way::HandedWhere,
    Way::HandedByLibrary,
    Way::HandedBeside,
    Way::FieldOf,
    Way::FieldOfField,
    Way::IfElse,
    Way::MatchArms,
    Way::IfUnknown,
    Way::Across,
];

impl Way {
    /// Whether `x` then has a type, where it had one before or not.
    fn typed(self, before: bool) -> bool {
        match self {
            Way::Kept | Way::Pair | Way::Listed | Way::Stranger => false,
            Way::Failed | Way::Misnamed | Way::Told | Way::ToldIf => false,
            Way::HandedBeside | Way::IfUnknown => false,
            Way::Onward | Way::OnwardIf => before,
            _ => true,
        }
    }

    /// Whether what it binds ends with a block of its own, before an `else`.
    fn in_block(self) -> bool {
        matches!(self, Way::IfLet | Way::Variant | Way::Listed | Way::Failed | Way::OnwardIf | Way::ToldIf)
            || self.in_closure()
    }

    fn in_closure(self) -> bool {
        let handed =
            [Way::Handed, Way::HandedBound, Way::HandedWhere, Way::HandedByLibrary, Way::HandedBeside];
        handed.contains(&self)
    }

    fn has_else(self) -> bool {
        self.in_block() && self != Way::Listed && !self.in_closure()
    }

    /// What binds `x`, and what closes the block it opened to do so.
    fn binds(self, ty: usize) -> (String, &'static str) {
        let t = TYPES[ty].1;
        let bound = match self {
            Way::Returned => format!("let x = made::give_{t}();"),
            Way::Borrowed => format!("let x = made::lend_{t}();"),
            Way::ByMethod => format!("let x = shop.sell_{t}();"),
            Way::ByStatic => format!("let x = Shop::open_{t}();"),
            Way::Question => format!("let x = made::try_{t}()?;"),
            Way::Context => format!("let x = made::try_{t}().context(\"no {t}\")?;"),
            Way::Unwrapped => format!("let x = made::may_{t}().unwrap();"),
            Way::Matched => {
                format!(
                    "let x = match made::try_{t}() {{\n        Ok(x) => x,\n        Err(_) => return,\n    }};"
                )
            }
            Way::LetElse => format!("let Some(x) = made::may_{t}() else {{ return }};"),
            Way::IfLet => return (format!("if let Ok(x) = made::try_{t}() {{"), "}"),
            Way::Variant => return (format!("if let Run::On_{t}(_, x) = run {{"), "}"),
            Way::Named => format!("let Held_{t} {{ x, .. }} = held_{t};"),
            Way::Boxed => format!("let x = made::box_{t}();"),
            Way::Kept => format!("let x = made::try_{t}();"),
            Way::Pair => format!("let x = made::pair_{t}();"),
            Way::Listed => return (format!("for x in made::all_{t}() {{"), "}"),
            Way::Stranger => "let x = elsewhere();".into(),
            Way::Failed => return (format!("if let Err(x) = made::fail_{t}() {{"), "}"),
            Way::Misnamed => format!("let x = shop.sell_{t}().context();"),
            Way::Onward => format!("let x = x.next_{t}();"),
            Way::OnwardIf => return (format!("if let Some(x) = x.may_{t}() {{"), "}"),
            Way::Told => "let x = x.told();".into(),
            Way::ToldIf => return ("if let Some(x) = x.told() {".into(), "}"),
            Way::Handed => return (format!("shop.lent_{t}(1, |_, x| {{"), "});"),
            Way::HandedBound => return (format!("made::with_{t}(|_, x| {{"), "});"),
            Way::HandedWhere => return (format!("made::where_{t}(1, move |_, x| {{"), "});"),
            Way::HandedByLibrary => return (format!("cx_{t}.listener(move |x, _| {{"), "});"),
            Way::HandedBeside => return (format!("shop.lent_{t}(1, |x, _| {{"), "});"),
            Way::FieldOf => format!("let x = all.of_{t};"),
            Way::FieldOfField => format!("let x = desk.all.of_{t}.clone();"),
            Way::IfElse => format!(
                "let x = if n > 1 {{ all.of_{t} }} else {{\n        let y = made::give_{t}();\n        y\n    }};"
            ),
            Way::MatchArms => format!(
                "let x = match n {{\n        0 => made::give_{t}(),\n        1 => {{ return; }}\n        2 => panic!(\"no\"),\n        _ => self.of_{t},\n    }};"
            ),
            Way::IfUnknown => format!("let x = if n > 1 {{ made::give_{t}() }} else {{ elsewhere() }};"),
            Way::Across => format!("let (_n, x) = (n, made::give_{t}());"),
        };
        (bound, "")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Called {
    Not,
    Plain,
    InMacro,
    /// On what the method returns itself, with no variable.
    Chained,
    /// On what a field of the function's own type holds.
    OnField,
}

#[derive(Debug, Clone, Copy)]
struct Step {
    way: Way,
    ty: usize,
    called: Called,
    /// In the `else` of what it opens a block for.
    otherwise: Called,
}

/// A parameter's type, and what is done one after another.
#[derive(Debug, Clone)]
struct Function {
    parameter: usize,
    called: Called,
    steps: Vec<Step>,
}

fn called() -> impl Strategy<Value = Called> {
    prop_oneof![
        3 => Just(Called::Not),
        2 => Just(Called::Plain),
        2 => Just(Called::InMacro),
        1 => Just(Called::Chained),
        1 => Just(Called::OnField),
    ]
}

fn function() -> impl Strategy<Value = Function> {
    let step = (proptest::sample::select(&WAYS[..]), 0..TYPES.len(), called(), called())
        .prop_map(|(way, ty, called, otherwise)| Step { way, ty, called, otherwise });
    (0..TYPES.len(), called(), proptest::collection::vec(step, 0..=3))
        .prop_map(|(parameter, called, steps)| Function { parameter, called, steps })
}

fn call(how: Called, ty: usize) -> String {
    match how {
        Called::Not => String::new(),
        Called::Plain => "    x.told();\n".into(),
        Called::InMacro => "    println!(\"x.told() {}\", x.told());\n".into(),
        Called::OnField => format!("    self.of_{}.told();\n", TYPES[ty].1),
        Called::Chained => format!("    shop.sell_{}().told();\n", TYPES[ty].1),
    }
}

fn act(functions: &[Function]) -> String {
    let mut out = String::from(
        "use crate::run::{Held_deed, Held_fold, Held_merge, Run};\nuse crate::shop::Shop;\nuse crate::{deed, fold, made, merge};\n\n",
    );
    out.push_str("pub struct All {\n");
    TYPES.iter().for_each(|(ty, t)| out.push_str(&format!("    pub of_{t}: Arc<{ty}>,\n")));
    out.push_str("}\n\npub struct Desk {\n    all: All,\n");
    TYPES.iter().for_each(|(ty, t)| out.push_str(&format!("    of_{t}: {ty},\n")));
    out.push_str("}\n\nimpl Desk {\n");
    let contexts: String =
        TYPES.iter().map(|(ty, t)| format!("cx_{t}: &mut gpui::Context<{ty}>, ")).collect();
    for (n, f) in functions.iter().enumerate() {
        out.push_str(&format!(
            "pub fn handle{n}(&self, shop: &Shop, run: Run, n: u8, all: &All, desk: &Desk, {contexts} x: &{}) {{\n",
            TYPES[f.parameter].0
        ));
        out.push_str(&call(f.called, f.parameter));
        for s in &f.steps {
            let (bound, close) = s.way.binds(s.ty);
            out.push_str(&format!("    {bound}\n{}    {close}", call(s.called, s.ty)));
            if s.way.has_else() {
                out.push_str(&format!(" else {{\n{}    }}", call(s.otherwise, s.ty)));
            }
            out.push('\n');
        }
        out.push_str("}\n\n");
    }
    out + "}\n"
}

/// The functions that call the first type's method, by the types their variables were given.
fn expected(functions: &[Function]) -> BTreeSet<String> {
    let calls_it = |f: &Function| {
        // What `x` is outside every block, and whether that can be known.
        let mut x = (f.parameter, true);
        let hits = |how: Called, x: (usize, bool), ty: usize| match how {
            Called::Not => false,
            Called::Chained | Called::OnField => ty == 0,
            _ => x == (0, true),
        };
        let mut any = hits(f.called, x, f.parameter);
        for s in &f.steps {
            any |= matches!(s.way, Way::Told | Way::ToldIf) && x == (0, true);
            let bound = (s.ty, s.way.typed(x.1));
            any |= hits(s.called, bound, s.ty) || s.way.has_else() && hits(s.otherwise, x, s.ty);
            x = if s.way.in_block() { x } else { bound };
        }
        any
    };
    functions.iter().enumerate().filter(|(_, f)| calls_it(f)).map(|(n, _)| format!("handle{n}")).collect()
}

/// The functions an edit of the first type's method reaches.
fn walk(functions: &[Function]) -> BTreeSet<String> {
    let (_tmp, work, git) = repo();
    let doors = "(function_item name: (identifier) @name (#match? @name \"^handle\")) @door.route\n";
    doors_are(&work, "rust", doors);
    let uses = "use crate::{deed, fold, merge};\n\n";
    let (mut made, mut shop, mut run) =
        (uses.to_string(), format!("{uses}pub struct Shop;\n\nimpl Shop {{\n"), uses.to_string());
    let mut variants = String::new();
    let onward: String = TYPES
        .iter()
        .map(|(ty, t)| {
            format!(
                "    pub fn next_{t}(&self) -> {ty} {{\n        todo!()\n    }}\n\n    pub fn may_{t}(&self) -> Option<{ty}> {{\n        todo!()\n    }}\n\n"
            )
        })
        .collect();
    for (ty, t) in TYPES {
        let name = ty.rsplit(':').next().unwrap();
        write(
            &work,
            &format!("src/{t}.rs"),
            format!(
                "use crate::{{deed, fold, merge}};\n\npub struct {name};\n\nimpl {name} {{\n    pub fn told(&self) -> Option<Told> {{\n        \"a\".into()\n    }}\n\n    \
                 pub fn context(&self) -> Told {{\n        todo!()\n    }}\n\n{onward}}}\n"
            ),
        );
        for (way, gives) in [
            ("give", ty.to_string()),
            ("lend", format!("&'static {ty}")),
            ("try", format!("Result<{ty}, String>")),
            ("may", format!("Option<{ty}>")),
            ("fail", format!("Result<u8, {ty}>")),
            ("box", format!("Box<{ty}>")),
            ("pair", format!("({ty}, u8)")),
            ("all", format!("Vec<{ty}>")),
        ] {
            made.push_str(&format!("pub fn {way}_{t}() -> {gives} {{\n    todo!()\n}}\n\n"));
        }
        shop.push_str(&format!("    pub fn sell_{t}(&self) -> {ty} {{\n        todo!()\n    }}\n\n"));
        made.push_str(&format!(
            "pub fn with_{t}<F: Fn(u8, &{ty})>(f: F) {{\n    todo!()\n}}\n\npub fn where_{t}<F>(n: u8, f: F)\nwhere\n    F: FnOnce(u8, &mut {ty}),\n{{\n    todo!()\n}}\n\n"
        ));
        shop.push_str(&format!(
            "    pub fn lent_{t}<T>(&self, n: u8, f: impl FnOnce(u8, &mut {ty}) -> T) -> T {{\n        todo!()\n    }}\n\n"
        ));
        shop.push_str(&format!("    pub fn open_{t}() -> {ty} {{\n        todo!()\n    }}\n\n"));
        variants.push_str(&format!("    On_{t}(u8, {ty}),\n"));
        run.push_str(&format!("pub struct Held_{t} {{\n    pub n: u8,\n    pub x: {ty},\n}}\n\n"));
    }
    write(&work, "src/made.rs", &made);
    write(&work, "src/shop.rs", format!("{shop}}}\n"));
    write(&work, "src/run.rs", format!("{run}pub enum Run {{\n{variants}}}\n"));
    write(&work, "src/reply.rs", format!("{uses}pub enum Reply {{\n    Ok(u8),\n    Err(fold::Plan),\n}}\n"));
    write(&work, "src/act.rs", act(functions));
    commits_all(&work);
    let text = std::fs::read_to_string(work.join("src/fold.rs")).unwrap();
    write(&work, "src/fold.rs", text.replace("\"a\"", "\"b\""));
    let walk = reached(&work, &git, &framework::load(&work));
    walk.doors.into_iter().map(|d| d.at.trim_start_matches("Desk.").to_string()).collect()
}

fn check(got: &BTreeSet<String>, functions: &[Function]) -> Result<(), TestCaseError> {
    prop_assert_eq!(got, &expected(functions), "\n{}", act(functions));
    Ok(())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 64, ..oracle::config() })]

    #[test]
    fn a_call_goes_to_the_type_its_variable_was_given(functions in proptest::collection::vec(function(), 6)) {
        check(&walk(&functions), &functions)?;
    }
}

/// Each way alone, so a miss names the one that let it through.
#[test]
fn each_way_alone() {
    for called in [Called::Plain, Called::InMacro] {
        let one = |way, ty| Function {
            parameter: 2,
            called: Called::Not,
            steps: vec![Step { way, ty, called, otherwise: Called::Not }],
        };
        let all: Vec<Function> = WAYS
            .iter()
            .flat_map(|w| (0..TYPES.len()).map(move |ty| (*w, ty)))
            .map(|(w, ty)| one(w, ty))
            .collect();
        let (got, want) = (walk(&all), expected(&all));
        let says = |of: &BTreeSet<String>| -> Vec<(Way, usize)> {
            of.iter()
                .map(|n| all[n["handle".len()..].parse::<usize>().unwrap()].steps[0])
                .map(|s| (s.way, s.ty))
                .collect()
        };
        assert_eq!(says(&got), says(&want), "{called:?}");
    }
}

#[test]
fn the_check_sees_a_function_too_many_and_one_too_few() {
    let on = |parameter| Function { parameter, called: Called::Plain, steps: Vec::new() };
    let functions = [on(0), on(1)];
    let got = walk(&functions);
    check(&got, &functions).unwrap();
    assert!(check(&BTreeSet::new(), &functions).is_err());
    assert!(check(&BTreeSet::from(["handle0".into(), "handle1".into()]), &functions).is_err());
}
