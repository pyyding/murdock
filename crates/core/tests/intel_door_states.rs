//! What a change does to each front door it lists: adds it, removes it, edits its own lines, or
//! only reaches it. Nothing of a door's contract is compared, so no state says it is the same.
//!
//! Each repository carries a door pack of its own that makes every TypeScript method named
//! `handle…` a front door, and every `path:` in a route list a page.

mod support;

use murdock_core::intel::entrypoints::{Door, Entrypoints, State};
use murdock_core::intel::framework;
use support::reach::{commits_all, doors_are, reached};
use support::repo;
use support::tool::{files_of, write};

const DOORS: &str = "(method_definition name: (property_identifier) @name (#match? @name \"^handle\")) @door.route\n\
     (pair key: (property_identifier) @_p (#eq? @_p \"path\") value: (_) @path) @door.page\n\
     ((decorator (call_expression arguments: (arguments (string) @path))) . (method_definition name: \
     (property_identifier) @name (#eq? @name \"list\")) @door.route)\n";

/// The doors a change from `before` to `after` reaches; a file written empty in `after` is
/// deleted.
fn walk(before: &[(&str, &str)], after: &[(&str, &str)]) -> Entrypoints {
    let (_tmp, work, git) = repo();
    doors_are(&work, "typescript", DOORS);
    files_of(&work, before);
    commits_all(&work);
    for (path, text) in after {
        match text.is_empty() {
            true => std::fs::remove_file(work.join(path)).unwrap(),
            false => write(&work, path, text),
        }
    }
    let packs = framework::load(&work);
    reached(&work, &git, &packs)
}

fn door<'a>(e: &'a Entrypoints, at: &str) -> &'a Door {
    e.doors.iter().find(|d| d.at == at).unwrap_or_else(|| {
        panic!("{at} not listed: {:#?}", e.doors.iter().map(|d| (&d.at, d.state)).collect::<Vec<_>>())
    })
}

const SVC: &str = "export class Svc {\n  total(a: number): number {\n    return a;\n  }\n}\n";

fn api(handlers: &str) -> String {
    format!("import {{ Svc }} from './svc';\n\nexport class Api {{\n  svc = new Svc();\n\n{handlers}}}\n")
}

const TOTAL: &str = "  handleTotal(a: number): number {\n    return this.svc.total(a);\n  }\n";

#[test]
fn a_handler_added_is_new_and_one_taken_away_is_removed() {
    let other = "  handleOther(): number {\n    return 0;\n  }\n";
    let e = walk(
        &[("src/svc.ts", SVC), ("src/api.ts", &api(&format!("{TOTAL}\n{other}")))],
        &[(
            "src/api.ts",
            &api(&format!("{TOTAL}\n  handleFresh(): number {{\n    return this.svc.total(1);\n  }}\n")),
        )],
    );
    assert_eq!(door(&e, "Api.handleFresh").state, State::New);
    let removed = door(&e, "Api.handleOther");
    assert_eq!(removed.state, State::Removed, "listed, though nothing reaches it");
}

#[test]
fn a_change_below_reaches_a_door_and_says_nothing_of_its_contract() {
    let e = walk(
        &[("src/svc.ts", SVC), ("src/api.ts", &api(TOTAL))],
        &[("src/svc.ts", &SVC.replace("return a;", "return a + 1;"))],
    );
    let d = door(&e, "Api.handleTotal");
    assert_eq!((d.state, d.not_read.as_deref()), (State::Reached, None));
}

/// A comment reworded inside a handler edits no line of its code.
#[test]
fn a_comment_alone_edits_no_door() {
    let commented =
        |c: &str| format!("  handleTotal(a: number): number {{\n    // {c}\n    return a;\n  }}\n");
    let e =
        walk(&[("src/api.ts", &api(&commented("the sum")))], &[("src/api.ts", &api(&commented("a sum")))]);
    for d in &e.doors {
        assert_eq!(d.state, State::Reached, "{}", d.at);
    }
}

/// A handler carried to another file, and edited on the way, is the door it was, edited: not a
/// new one with the old one removed.
#[test]
fn a_handler_moved_to_another_file_is_neither_new_nor_removed() {
    let moved = api(TOTAL);
    let e = walk(
        &[("src/svc.ts", SVC), ("src/api.ts", &moved)],
        &[
            ("src/api.ts", ""),
            ("src/web/api.ts", &moved.replace("'./svc'", "'../svc'").replace("total(a)", "total(a + 1)")),
        ],
    );
    assert_eq!(door(&e, "Api.handleTotal").state, State::Edited);
    for d in &e.doors {
        assert!(!matches!(d.state, State::New | State::Removed), "{} {}: {:?}", d.path, d.at, d.state);
    }
}

/// A page's route is compared when it is written out, and said not read when it is a name.
#[test]
fn a_page_route_is_read_only_when_written_out() {
    let routes = |path: &str, extra: &str| {
        format!(
            "import {{ Page }} from './page';\nimport {{ paths }} from './paths';\n\nexport const routes = [\n  {{ path: {path}, component: Page }},\n{extra}];\n"
        )
    };
    let page = |n: u32| format!("export class Page {{\n  title = {n};\n}}\n");
    let e = walk(
        &[
            ("src/page.ts", &page(1)),
            ("src/paths.ts", "export const paths = { a: 'a' };\n"),
            ("src/routes.ts", &routes("'accounts/:id'", "")),
        ],
        &[("src/routes.ts", &routes("'accounts/:id'", "  { path: 'accounts/new', component: Page },\n"))],
    );
    let added = e.doors.iter().find(|d| d.label.contains("accounts/new")).expect("the page added is listed");
    assert_eq!((added.state, added.not_read.as_deref()), (State::New, None));

    let e = walk(
        &[
            ("src/page.ts", &page(1)),
            ("src/paths.ts", "export const paths = { a: 'a' };\n"),
            ("src/routes.ts", &routes("paths.a", "")),
        ],
        &[("src/routes.ts", &routes("paths.a", "  { path: paths.a, component: Page, title: 'x' },\n"))],
    );
    assert!(!e.doors.is_empty(), "the route list changed");
    for d in e.doors.iter().filter(|d| d.kind == "page") {
        assert!(
            d.not_read.as_deref().is_some_and(|w| w.starts_with("route not read")),
            "{}: {:?}",
            d.label,
            d.not_read
        );
    }
}

/// Where no changed file counts as code, the walk says which it left alone: an empty list would read as
/// "nothing is reached". One file of code beside them, and there is a walk to speak for itself.
#[test]
fn a_change_with_nothing_to_follow_says_so() {
    let counted = |after: &[(&str, &str)]| -> Vec<(String, String)> {
        let walk = walk(&[("src/api.ts", "export const a = 1;\n")], after);
        walk.not_followed.into_iter().map(|f| (f.path, f.counts_as)).collect()
    };
    let (page, built) = (("fixtures/page.ts", "export const b = 2;\n"), ("dist/server.js", "run();\n"));
    let said = [("dist/server.js", "generated code"), ("fixtures/page.ts", "tests")];
    let said: Vec<_> = said.iter().map(|(p, k)| (p.to_string(), k.to_string())).collect();
    assert_eq!(counted(&[page, built, ("README.md", "Read me\n")]), said);
    assert_eq!(counted(&[page, built, ("src/api.ts", "export const a = 2;\n")]), []);
    assert_eq!(counted(&[("README.md", "Read me\n")]), []);
}

/// The first changed line of an edit is the one it takes away, and that is of the old side.
#[test]
fn an_edited_page_under_pages_is_listed_at_the_line_it_has_now() {
    let routes = |top: &str, title: &str| {
        format!("{top}export const routes = [\n  {{ path: 'create', title: '{title}' }},\n];\n")
    };
    for file in ["src/app/pages/accounts/page.routes.ts", "src/app/page.routes.ts"] {
        let now = routes("import { a } from './a';\nimport { b } from './b';\n", "after");
        let e = walk(&[(file, &routes("", "before"))], &[(file, &now)]);
        let page = e.doors.iter().find(|d| d.kind == "page").unwrap();
        assert_eq!((page.state, page.line, page.chain[0].line), (State::Edited, 4, 4), "{}", page.label);
    }
}

#[test]
fn two_handlers_of_one_name_that_go_are_both_listed() {
    let both =
        "  @Get('/orders')\n  list(): number;\n  @Get('/orders/paged')\n  list(page: number): number;\n";
    let both = both.replace(";\n", " {\n    return 0;\n  }\n");
    let e = walk(&[("src/api.ts", &api(&both))], &[("src/api.ts", &api(""))]);
    let gone = e.doors.iter().filter(|d| d.state == State::Removed).count();
    assert_eq!(gone, 2, "{:#?}", e.doors);
}
