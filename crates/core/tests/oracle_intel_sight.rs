//! Law: what a pack read before a change and reads no more is lost exactly when the code still has it: its path is
//! kept in a constant, new or there already, its call goes through a helper of another name, or a call that is
//! read still asks for the door. What the change took away is gone, and what is still read is neither.
//!
//! Source: the question of 2026-12-22 whether the way Reach is taught a repository is enough, and two
//! trials of that day: a harmless tidy-up blinded a pack while every check stayed green.
//! Domain: four routes of a TypeScript server, each asked for by one screen; for each route one edit of its door and
//! one of its call, all in one change. Held apart: a path put together from pieces that are nowhere whole and whose end
//! has no slash.
//! Reference: `expected`, from the edits alone.
//! Production path: `intel::entrypoints::sight::compare`, what `murdock reach check` calls.
//! Prove it rejects: `the_check_sees_a_loss_called_gone`.

mod oracle;
mod support;

use std::collections::BTreeSet;
use std::path::Path;

use murdock_core::intel::entrypoints::sight::{Sight, compare};
use proptest::prelude::*;
use support::{repo, sh, tool};

const PACK: &str = "(call_expression function: (identifier) @_f (#eq? @_f \"ask\")\n  \
     arguments: (arguments . [(string) (template_string)] @path)) @client.route\n\
     (call_expression function: (member_expression object: (identifier) @_o (#eq? @_o \"app\")\n  \
     property: (property_identifier) @verb) arguments: (arguments . (string) @path)) @door.route\n";

const ROUTES: [&str; 4] = ["home", "tree", "file", "act"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Kept,
    OtherValues,
    Elsewhere,
    Removed,
    Commented,
    NewConstant,
    SharedConstant,
    OldConstant,
    OtherHelper,
    Pieces,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Door {
    Kept,
    OtherHandler,
    Removed,
    Constant,
    OtherRouter,
}

fn call() -> impl Strategy<Value = Call> {
    use Call::*;
    prop::sample::select(vec![
        Kept,
        OtherValues,
        Elsewhere,
        Removed,
        Commented,
        NewConstant,
        SharedConstant,
        OldConstant,
        OtherHelper,
        Pieces,
    ])
}

fn door() -> impl Strategy<Value = Door> {
    use Door::*;
    prop::sample::select(vec![Kept, Kept, OtherHandler, Removed, Constant, OtherRouter])
}

fn screen(route: &str, edit: Call) -> String {
    let (before, asks) = match edit {
        Call::Kept => (String::new(), format!("return ask(`/v1/{route}${{query({{ a }})}}`);")),
        Call::OtherValues => (String::new(), format!("return ask(`/v1/{route}${{query({{ a, b: 2 }})}}`);")),
        Call::Elsewhere | Call::Removed => (String::new(), "return null;".into()),
        Call::Commented => (String::new(), format!("// ask(`/v1/{route}`)\n  return null;")),
        Call::NewConstant => {
            (format!("const PATH = '/v1/{route}';\n"), "return ask(PATH + query({ a }));".into())
        }
        Call::SharedConstant => {
            (format!("import {{ {route}Path }} from './shared';\n"), format!("return ask({route}Path);"))
        }
        Call::OldConstant => ("import { OLD } from './old';\n".into(), format!("return ask(OLD.{route});")),
        Call::OtherHelper => (String::new(), format!("return load(`/v1/{route}${{query({{ a }})}}`);")),
        Call::Pieces => (String::new(), format!("return ask(BASE + '/{route}');")),
    };
    format!("{before}export function Screen_{route}(a: number) {{\n  {asks}\n}}\n")
}

fn write(work: &Path, edits: &[(Door, Call); 4]) {
    let put = |path: &str, text: String| tool::write(work, path, text);
    let (mut server, mut shared, mut elsewhere) = (String::new(), String::new(), String::new());
    let mut old = String::from("export const OLD = {\n");
    for (route, (door, call)) in ROUTES.iter().zip(edits) {
        old.push_str(&format!("  {route}: '/v1/{route}',\n"));
        server.push_str(&match door {
            Door::Kept => format!("app.get('/v1/{route}', (r) => answer(r));\n"),
            Door::OtherHandler => format!("app.get('/v1/{route}', async (r) => other(r));\n"),
            Door::Removed => String::new(),
            Door::Constant => {
                format!("const AT_{route} = '/v1/{route}';\napp.get(AT_{route}, (r) => answer(r));\n")
            }
            Door::OtherRouter => format!("router.get('/v1/{route}', (r) => answer(r));\n"),
        });
        if *call == Call::SharedConstant {
            shared.push_str(&format!("export const {route}Path = '/v1/{route}';\n"));
        }
        if *call == Call::Elsewhere {
            elsewhere.push_str(&format!("export const read_{route} = () => ask('/v1/{route}');\n"));
        }
        put(&format!("app/{route}.ts"), screen(route, *call));
    }
    put("server/index.ts", server);
    put("app/shared.ts", shared);
    put("app/elsewhere.ts", elsewhere);
    put("app/old.ts", old + "};\n");
    put(".murdock/frameworks/own/framework.toml", "format = 1\nname = \"own\"\nversion = \"1.0.0\"\n".into());
    put(".murdock/frameworks/own/typescript.scm", PACK.into());
}

type Said = (BTreeSet<String>, BTreeSet<String>);

/// What is lost and what is gone, by the edits alone.
fn expected(edits: &[(Door, Call); 4]) -> Said {
    let (mut lost, mut gone) = (BTreeSet::new(), BTreeSet::new());
    for (route, (door, call)) in ROUTES.iter().zip(edits) {
        let read = matches!(call, Call::Kept | Call::OtherValues | Call::Elsewhere);
        let left = matches!(call, Call::Removed | Call::Commented);
        if !read {
            if left { &mut gone } else { &mut lost }.insert(format!("call route /v1/{route}"));
        }
        match door {
            Door::Kept | Door::OtherHandler => {}
            Door::Constant | Door::OtherRouter => _ = lost.insert(format!("GET /v1/{route}")),
            Door::Removed if read => _ = lost.insert(format!("GET /v1/{route}")),
            Door::Removed => _ = gone.insert(format!("GET /v1/{route}")),
        }
    }
    (lost, gone)
}

fn said(sight: &Sight) -> Said {
    (
        sight.lost.iter().map(|l| l.item.label.clone()).collect(),
        sight.gone.iter().map(|i| i.label.clone()).collect(),
    )
}

fn seen(edits: &[(Door, Call); 4]) -> Said {
    let (_tmp, work, git) = repo();
    write(&work, &[(Door::Kept, Call::Kept); 4]);
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-qm", "before"]);
    write(&work, edits);
    said(&compare(&git, "HEAD").unwrap())
}

proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 48, ..oracle::config() })]

    #[test]
    fn what_is_still_in_the_code_is_lost_and_the_rest_is_gone(
        edits in prop::array::uniform4((door(), call()))
    ) {
        prop_assert_eq!(seen(&edits), expected(&edits), "{:?}", edits);
    }
}

/// Each edit alone, so a miss names the one rule that let it through.
#[test]
fn each_edit_alone() {
    use Call::*;
    let kept = [(Door::Kept, Kept); 4];
    for call in [
        OtherValues,
        Elsewhere,
        Removed,
        Commented,
        NewConstant,
        SharedConstant,
        OldConstant,
        OtherHelper,
        Pieces,
    ] {
        let mut edits = kept;
        edits[0].1 = call;
        assert_eq!(seen(&edits), expected(&edits), "{call:?}");
    }
    for door in [Door::OtherHandler, Door::Removed, Door::Constant, Door::OtherRouter] {
        let mut edits = kept;
        edits[0].0 = door;
        assert_eq!(seen(&edits), expected(&edits), "{door:?}");
    }
}

#[test]
fn the_check_sees_a_loss_called_gone() {
    let mut edits = [(Door::Kept, Call::Kept); 4];
    edits[1].1 = Call::NewConstant;
    let (lost, gone) = expected(&edits);
    assert_ne!((gone, lost), seen(&edits));
    edits[1].1 = Call::Removed;
    let (lost, gone) = expected(&edits);
    assert_ne!((gone, lost), seen(&edits));
}
