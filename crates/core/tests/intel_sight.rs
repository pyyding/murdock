//! What a pack stopped seeing since a commit (`intel::entrypoints::sight`): the shapes beside those of
//! `oracle_intel_sight.rs`, each in a repository of its own.

mod support;

use murdock_core::intel::entrypoints::sight::{Sight, Why, base, compare};
use support::{repo, sh};

const MANIFEST: &str = "format = 1\nname = \"own\"\nversion = \"1.0.0\"\n";
const PACK: &str = ".murdock/frameworks/own/framework.toml";
const QUERY: &str = ".murdock/frameworks/own/javascript.scm";
const SOCKETS: &str = "(call_expression\n  function: (member_expression object: (identifier) @_s (#eq? @_s \"socket\")\n    \
     property: (property_identifier) @_on (#eq? @_on \"on\"))\n  arguments: (arguments . (string) @path)) @door.listener\n";

type Files<'a> = &'a [(&'a str, &'a str)];

/// The checkout with `after` written over `before`; an empty text takes the file away.
fn change(before: Files, after: Files) -> Sight {
    let (_tmp, work, git) = repo();
    let write = |files: Files| {
        for (path, text) in files {
            std::fs::create_dir_all(work.join(path).parent().unwrap()).unwrap();
            match text.is_empty() {
                true => std::fs::remove_file(work.join(path)).unwrap(),
                false => std::fs::write(work.join(path), text).unwrap(),
            }
        }
    };
    write(before);
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-qm", "before"]);
    write(after);
    compare(&git, "HEAD").unwrap()
}

fn lost(sight: &Sight) -> Vec<&str> {
    sight.lost.iter().map(|l| l.item.label.as_str()).collect()
}

#[test]
fn a_socket_name_moved_into_a_constant_is_an_alarm() {
    let server = "module.exports = (socket) => {\n  socket.on(\"getSize\", async (cb) => cb(size()));\n  \
                  socket.on(\"shrink\", async (cb) => cb(shrink()));\n};\n";
    let before = [(PACK, MANIFEST), (QUERY, SOCKETS), ("server/db.js", server)];
    let hidden =
        server.replace("socket.on(\"getSize\",", "const sizeEvent = \"getSize\";\n  socket.on(sizeEvent,");
    let sight = change(&before, &[("server/db.js", &hidden)]);
    assert_eq!(lost(&sight), ["listener getSize"]);
    assert_eq!(sight.lost[0].why, Why::Written { path: "server/db.js".into(), line: 2 });
    assert_eq!(sight.counts["listener"].1.doors, 1);
    // Taken away, it is no alarm; nor is a file that moves with all it holds.
    let without =
        "module.exports = (socket) => {\n  socket.on(\"shrink\", async (cb) => cb(shrink()));\n};\n";
    let sight = change(&before, &[("server/db.js", without)]);
    assert_eq!((lost(&sight), sight.gone.len()), (vec![], 1));
    let sight = change(&before, &[("server/db.js", ""), ("server/data/base.js", server)]);
    assert_eq!((lost(&sight), sight.gone.len()), (vec![], 0));
    // A pack taught to read the new way is no alarm.
    let taught = format!(
        "{SOCKETS}(variable_declarator name: (identifier) @_n (#match? @_n \"Event$\") value: (string) @path) @door.listener\n"
    );
    assert_eq!(lost(&change(&before, &[("server/db.js", &hidden), (QUERY, &taught)])), Vec::<&str>::new());
}

#[test]
fn a_pack_made_narrower_or_taken_away_is_an_alarm() {
    let server = "socket.on(\"getSize\", size);\n";
    let before = [(PACK, MANIFEST), (QUERY, SOCKETS), ("server/db.js", server)];
    let narrower = SOCKETS.replace("\"socket\"", "\"client\"");
    assert_eq!(lost(&change(&before, &[(QUERY, &narrower)])), ["listener getSize"]);
    assert_eq!(lost(&change(&before, &[(QUERY, ""), (PACK, "")])), ["listener getSize"]);
    // One that names the door otherwise still sees it.
    let other = SOCKETS.replace("@door.listener", "@door.socket");
    assert_eq!(lost(&change(&before, &[(QUERY, &other)])), Vec::<&str>::new());
}

#[test]
fn an_app_moved_from_under_its_pack_is_an_alarm() {
    let scoped = format!("{MANIFEST}\n[detect]\nfiles = [\"apps/web/package.json\"]\nscope = \"package\"\n");
    let server = "socket.on(\"getSize\", size);\n";
    let before = [
        (PACK, scoped.as_str()),
        (QUERY, SOCKETS),
        ("apps/web/package.json", "{}\n"),
        ("apps/web/db.js", server),
    ];
    let moved = [
        ("apps/web/package.json", ""),
        ("apps/web/db.js", ""),
        ("apps/site/package.json", "{}\n"),
        ("apps/site/db.js", server),
    ];
    let sight = change(&before, &moved);
    assert_eq!(lost(&sight), ["listener getSize"]);
    assert_eq!(sight.lost[0].why, Why::Written { path: "apps/site/db.js".into(), line: 1 });
}

#[test]
fn a_door_told_by_its_name_is_an_alarm_under_another_one() {
    let query = "(function_declaration name: (identifier) @name (#match? @name \"Modal$\")) @door.dialog\n";
    let page = "function foldModal(a) {\n  return a + 1;\n}\n";
    let before = [(PACK, MANIFEST), (QUERY, query), ("app/page.js", page)];
    let sight = change(&before, &[("app/page.js", &page.replace("foldModal", "foldDialog"))]);
    assert_eq!(lost(&sight), ["dialog foldModal"]);
    let line = Why::Renamed { name: "foldDialog".into(), path: "app/page.js".into(), line: 1 };
    assert_eq!(sight.lost[0].why, line);
    // Another name the pack reads too is another door.
    let sight = change(&before, &[("app/page.js", &page.replace("foldModal", "mergeModal"))]);
    assert_eq!((lost(&sight), sight.gone.len()), (vec![], 1));
}

#[test]
fn a_checkout_is_compared_with_where_its_work_left_trunk() {
    let (_tmp, work, git) = repo();
    // Everything is on trunk, and nothing came before it.
    assert!(base(&git).unwrap_err().to_string().contains("no earlier commit"));
    let first = sh(&work, &["rev-parse", "HEAD"]);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    assert_eq!(base(&git).unwrap(), (first.clone(), "the last commit".into()));
    sh(&work, &["commit", "-qam", "two"]);
    assert_eq!(base(&git).unwrap(), (first.clone(), "where this work left main".into()));
    sh(&work, &["push", "-q", "origin", "main"]);
    assert_eq!(base(&git).unwrap(), (first, "the commit before this one".into()));
    let second = sh(&work, &["rev-parse", "HEAD"]);
    sh(&work, &["checkout", "-qb", "work"]);
    support::commit(&work, "b.txt", "b\n", "three");
    support::commit(&work, "b.txt", "c\n", "four");
    assert_eq!(base(&git).unwrap(), (second, "where this work left main".into()));
}

const ASKS: &str = "(call_expression function: (identifier) @_f (#eq? @_f \"ask\")\n  \
     arguments: (arguments . [(string) (template_string)] @path)) @client.route\n";

#[test]
fn a_call_that_went_blind_is_not_made_up_for_by_a_new_one_elsewhere() {
    let before = [
        (PACK, MANIFEST),
        (QUERY, ASKS),
        ("app/a.js", "ask('/v1/tree');\n"),
        ("app/old.js", "const TREE = '/v1/tree';\n"),
    ];
    let new = ("app/b.js", "ask('/v1/tree');\n");
    let sight = change(&before, &[("app/a.js", "load('/v1/tree');\n"), new]);
    assert_eq!((lost(&sight), sight.lost[0].item.path.as_str()), (vec!["call route /v1/tree"], "app/a.js"));
    let sight = change(&before, &[("app/a.js", "import { TREE } from './old';\nask(TREE);\n"), new]);
    assert_eq!(lost(&sight), ["call route /v1/tree"]);
    // One that moved there is no loss.
    assert_eq!(lost(&change(&before, &[("app/a.js", "stay();\n"), new])), Vec::<&str>::new());
}

#[test]
fn two_calls_that_begin_alike_are_two() {
    let both = "ask(`/orders/${id}/cancel`);\nask(`/orders/${id}/close`);\n";
    let before = [(PACK, MANIFEST), (QUERY, ASKS), ("app/a.js", both)];
    let sight = change(
        &before,
        &[("app/a.js", &both.replace("ask(`/orders/${id}/close", "load(`/orders/${id}/close"))],
    );
    assert_eq!(lost(&sight), ["call route /orders/{}/close"]);
    let sight = change(&before, &[("app/a.js", "load(`/orders/${id}/close`);\n")]);
    assert_eq!((lost(&sight), sight.gone.len()), (vec!["call route /orders/{}/close"], 1));
}

#[test]
fn a_bare_word_written_elsewhere_for_another_reason_is_no_alarm() {
    let server = "socket.on(\"close\", shut);\n";
    let before =
        [(PACK, MANIFEST), (QUERY, SOCKETS), ("server/db.js", server), ("app/x.js", "const type = 1;\n")];
    let other = ("app/x.js", "export const NOTE = { type: \"close\" };\n");
    let sight = change(&before, &[("server/db.js", "const type = typeof shut;\n"), other]);
    assert_eq!((lost(&sight), sight.gone.len()), (vec![], 1));
    // Nor when the whole file went.
    let sight = change(&before, &[("server/db.js", ""), other]);
    assert_eq!((lost(&sight), sight.gone.len()), (vec![], 1));
    // Kept in another file and used from this one, it is.
    let events = ("app/x.js", "export const EVENTS = { shut: \"close\" };\n");
    let uses = "import { EVENTS } from \"../app/x\";\nsocket.on(EVENTS.shut, shut);\n";
    assert_eq!(lost(&change(&before, &[("server/db.js", uses), events])), ["listener close"]);
}

#[test]
fn a_door_taken_away_is_not_the_twin_that_was_there_before_it() {
    let query = "(function_declaration name: (identifier) @name (#match? @name \"Modal$\")) @door.dialog\n";
    let twin = "function layout() {\n  return stack();\n}\n";
    let page = "function aboutModal() {\n  return stack();\n}\n";
    let before = [(PACK, MANIFEST), (QUERY, query), ("app/a.js", page), ("app/b.js", twin)];
    let sight = change(&before, &[("app/a.js", ""), ("app/b.js", &format!("{twin}more();\n"))]);
    assert_eq!((lost(&sight), sight.gone.len()), (vec![], 1));
}

#[test]
fn a_file_taken_out_of_git_and_left_on_the_disk_is_read_once() {
    let (_tmp, work, git) = repo();
    std::fs::create_dir_all(work.join(PACK).parent().unwrap()).unwrap();
    for (path, text) in [(PACK, MANIFEST), (QUERY, SOCKETS), ("db.js", "socket.on(\"getSize\", size);\n")] {
        std::fs::write(work.join(path), text).unwrap();
    }
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-qm", "before"]);
    sh(&work, &["rm", "-q", "--cached", "db.js"]);
    let sight = compare(&git, "HEAD").unwrap();
    assert_eq!((lost(&sight), sight.gone.len()), (vec![], 0));
    assert_eq!(sight.counts["listener"].0, sight.counts["listener"].1);
}
