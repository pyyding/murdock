//! The whole question end to end: a repository on disk, a change to it, and the callers
//! elsewhere that the change does not show.

mod support;

use murdock_core::intel::click::Pressed;
use murdock_core::intel::impact::{Change, impact};
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::peek;
use murdock_core::intel::symbols::{Kind, Shape};
use support::{commit, repo, sh};

/// An Angular-shaped checkout: a service, a component that calls it, and the component's
/// template, which calls the component.
fn angular() -> (tempfile::TempDir, std::path::PathBuf, murdock_core::git::journal::Recording) {
    let (tmp, work, git) = repo();
    std::fs::create_dir_all(work.join("src")).unwrap();
    commit(
        &work,
        "src/book-order.service.ts",
        "export class BookOrderService {\n  filterOpenOrders(id: number) {\n    return id;\n  }\n}\n",
        "service",
    );
    commit(
        &work,
        "src/users.component.ts",
        "export class UsersComponent {\n  private svc = new BookOrderService();\n  \
         reload() {\n    return this.svc.filterOpenOrders(1);\n  }\n}\n",
        "component",
    );
    commit(
        &work,
        "src/users.component.html",
        "<div>\n  <button (click)=\"reload()\">go</button>\n</div>\n",
        "template",
    );
    (tmp, work, git)
}

#[test]
fn an_edited_method_names_the_callers_the_diff_does_not_show() {
    let (_tmp, work, git) = angular();
    std::fs::write(
        work.join("src/book-order.service.ts"),
        "export class BookOrderService {\n  filterOpenOrders(id: number, workspace: number) {\n    \
         return id + workspace;\n  }\n}\n",
    )
    .unwrap();
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let found = impact(&git, &git.diff_staged().unwrap(), None, &index);

    let edited = found.touched.iter().find(|t| t.name == "filterOpenOrders").expect("the method");
    assert_eq!(edited.qualified, "BookOrderService.filterOpenOrders");
    assert_eq!(edited.kind, Kind::Method);
    assert_eq!(edited.how, Change::Edited);

    let lead = found.leads.iter().find(|l| l.name == "filterOpenOrders").expect("callers");
    let at: Vec<(&str, u32)> = lead.sites.iter().map(|m| (m.path.as_str(), m.line)).collect();
    assert_eq!(at, vec![("src/users.component.ts", 4)], "the call the diff never shows");
    assert_eq!(lead.sites[0].symbol.as_deref(), Some("UsersComponent.reload"));
    assert_eq!(lead.sites[0].shape, Shape::Call, "how it is written, not what it resolves to");
    // The lines the diff already shows are not handed back as evidence of themselves.
    assert!(lead.sites.iter().all(|m| m.path != "src/book-order.service.ts"));
}

#[test]
fn a_deleted_method_is_still_named_and_the_template_that_calls_it_is_found() {
    let (_tmp, work, git) = angular();
    std::fs::write(
        work.join("src/users.component.ts"),
        "export class UsersComponent {\n  private svc = new BookOrderService();\n}\n",
    )
    .unwrap();
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let found = impact(&git, &git.diff_staged().unwrap(), None, &index);

    let gone = found.touched.iter().find(|t| t.name == "reload").expect("the removed method");
    assert_eq!(gone.how, Change::Removed);
    assert_eq!(gone.qualified, "UsersComponent.reload");

    let lead = found.leads.iter().find(|l| l.name == "reload").expect("the template");
    let at: Vec<(&str, u32)> = lead.sites.iter().map(|m| (m.path.as_str(), m.line)).collect();
    assert_eq!(at, vec![("src/users.component.html", 2)]);
}

#[test]
fn the_index_is_reused_until_a_file_changes_under_it() {
    let (_tmp, work, git) = angular();
    let first = Index::build(&git).unwrap();
    assert_eq!(first.stats.parsed, 3, "a cold index parses everything a grammar reads");
    assert_eq!(first.stats.reused, 0);

    let warm = Index::build(&git).unwrap();
    assert_eq!(warm.stats.parsed, 0, "nothing moved");
    assert_eq!(warm.stats.reused, 3);
    assert_eq!(warm.files.len(), 3, "a.txt has no grammar and is not in it");

    commit(&work, "src/users.component.ts", "export class UsersComponent {}\n", "shrink");
    let after = Index::build(&git).unwrap();
    assert_eq!(after.stats.parsed, 1);
    assert_eq!(after.stats.reused, 2);
    assert_eq!(
        after.candidates("reload"),
        vec!["src/users.component.html"],
        "the method left the component; the template still calls it"
    );

    sh(&work, &["rm", "-q", "src/users.component.html"]);
    let gone = Index::build(&git).unwrap();
    assert_eq!(gone.files.len(), 2, "a deleted file leaves the index");
}

#[test]
fn a_name_nothing_else_writes_comes_back_as_nothing_rather_than_as_noise() {
    let (_tmp, work, git) = angular();
    std::fs::write(
        work.join("src/book-order.service.ts"),
        "export class BookOrderService {\n  filterOpenOrders(id: number) {\n    return id;\n  }\n  \
         brandNewHelper() {\n    return 1;\n  }\n}\n",
    )
    .unwrap();
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    let found = impact(&git, &git.diff_staged().unwrap(), None, &index);
    assert!(found.touched.iter().any(|t| t.name == "brandNewHelper" && t.how == Change::Added));
    assert!(found.leads.iter().all(|l| l.name != "brandNewHelper"));
    assert_eq!(found.coverage.indexed_files, 3);
    assert!(found.coverage.unread.is_empty(), "{:?}", found.coverage.unread);
}

/// A branch can commit a link to a file that never ends, under any name that is looked for.
#[cfg(unix)]
#[test]
fn a_link_that_never_ends_is_not_read_when_a_name_is_clicked() {
    let (tmp, work, git) = repo();
    let pipe = tmp.path().join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let own = |name: &str| format!(".{}/{name}", murdock_core::brand::ID);
    for folder in ["src".to_string(), own("frameworks/two")] {
        std::fs::create_dir_all(work.join(folder)).unwrap();
    }
    commit(&work, "src/lib.rs", "use glass::pane;\nfn a() { pane(); other(); }\n", "rust");
    commit(
        &work,
        "src/a.ts",
        "import { pane } from 'glass';\nimport { b } from '@/b';\npane(b);\n",
        "typescript",
    );
    commit(
        &work,
        &own("frameworks/two/framework.toml"),
        "format = 1\nname = \"two\"\nversion = \"1.0.0\"\n",
        "pack",
    );
    let ours = [
        "packs.toml",
        "review.toml",
        "kinds.toml",
        "frameworks/one/framework.toml",
        "frameworks/two/typescript.scm",
    ];
    let theirs = ["vendor/glass/src/lib.rs", "src/zero.ts", "tsconfig.json", "Cargo.toml", "package.json"];
    for file in theirs.map(str::to_string).into_iter().chain(ours.map(own)) {
        let link = work.join(&file);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&pipe, &link).unwrap();
    }
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-qm", "links"]);
    let (says, said) = std::sync::mpsc::channel();
    murdock_core::work::spawn("endless", move || {
        let _ = says.send("the index");
        let index = Index::build(&git).unwrap();
        let _ = says.send("the packs");
        murdock_core::intel::framework::load(&work);
        for from in ["src/lib.rs", "src/a.ts"] {
            let _ = says.send(from);
            peek(&git, &index, "pane", Some(from), None, None, 24);
        }
        let _ = says.send("the file clicked in");
        Pressed::named("pane", Some("src/zero.ts")).at(&git, 1, None);
        assert!(git.show_file(None, "src/zero.ts").is_err());
        let _ = says.send("the review files");
        assert!(murdock_core::review::kinds::Rules::load(&work).is_err());
        murdock_core::review::settings::repository(&work);
        let _ = says.send("done");
    });
    let mut last = "";
    while let Ok(at) = said.recv_timeout(std::time::Duration::from_secs(20)) {
        last = at;
    }
    assert_eq!(last, "done", "what it waits at");
}

/// What lies outside may say that it is a plain file and never end: `/proc/self/pagemap`.
#[cfg(unix)]
#[test]
fn a_link_out_of_the_checkout_is_no_code_of_it() {
    let (tmp, work, git) = repo();
    std::fs::write(tmp.path().join("away.ts"), "export function away() {}\n").unwrap();
    commit(&work, "here.ts", "export function here() {}\n", "here");
    for (to, name) in [("../away.ts", "away.ts"), ("here.ts", "near.ts")] {
        std::os::unix::fs::symlink(to, work.join(name)).unwrap();
    }
    sh(&work, &["add", "-A"]);
    let index = Index::build(&git).unwrap();
    assert_eq!(index.files.keys().collect::<Vec<_>>(), ["here.ts", "near.ts"]);
}
