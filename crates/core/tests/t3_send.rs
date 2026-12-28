//! What a failed `t3 thread send` says of the message: a stand-in for T3 Code's `t3` command in a home
//! of its own.

mod support;

use murdock_core::t3::{Threads, Unsent, installed, record_built, send};

/// One test: it moves `HOME`, which the whole process shares.
#[test]
fn without_t3_code_there_is_no_thread_and_a_message_is_refused_only_before_it_is_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, t3) = (tmp.path().join("home"), tmp.path().join("home/.t3/bin/t3"));
    std::fs::create_dir_all(t3.parent().unwrap()).unwrap();
    // SAFETY: the only test of this program, and it has started no thread yet.
    unsafe { std::env::set_var("HOME", &home) };
    let common = tmp.path().join("repo/.git");
    record_built(&common, "feat", "one").unwrap();
    std::fs::create_dir_all(home.join(".t3/userdata")).unwrap();
    std::fs::write(home.join(".t3/userdata/environment-id"), "env").unwrap();
    let made = std::process::Command::new("sqlite3")
        .arg(home.join(".t3/userdata/statev2.sqlite"))
        .arg(
            "create table orchestration_v2_projection_threads \
             (thread_id, title, payload_json, created_at, updated_at, deleted_at); \
             insert into orchestration_v2_projection_threads values \
             ('one', 'Title', '{}', '2026-12-01T10:00:00Z', '2026-12-01T10:00:00Z', null)",
        )
        .status()
        .unwrap();
    assert!(made.success());
    let threads = || Threads::load([common.clone()]).of(&common, "feat").len();
    assert!(!installed());
    assert_eq!(threads(), 0, "threads a T3 Code that is gone left behind");
    assert!(matches!(send("one", "hello"), Err(Unsent::Refused(_))), "no T3 Code here");

    let answers = |show: &str, send: &str| {
        support::write_program(&t3, &format!("#!/bin/sh\ncase $2 in show) {show} ;; send) {send} ;; esac\n"));
    };
    let shown = "echo '{\"thread\":{},\"messages\":[]}'";
    answers("echo 'No running T3 Code server' >&2; exit 1", "touch \"$HOME/sent\"");
    assert!(
        matches!(send("one", "hello"), Err(Unsent::Refused(e)) if format!("{e:#}").contains("No running"))
    );
    assert!(!home.join("sent").exists(), "nothing is sent to one that does not answer");
    answers(shown, "echo 'Could not reach the T3 Code server' >&2; exit 1");
    assert!(
        matches!(send("one", "hello"), Err(Unsent::Unsure(e)) if format!("{e:#}").contains("Could not reach"))
    );
    answers(shown, "exit 0");
    assert!(send("one", "hello").is_ok());

    // T3 Code's own launcher stays when the app is deleted.
    let app = tmp.path().join("it's T3.AppImage");
    let quoted = app.display().to_string().replace('\'', r#"'"'"'"#);
    support::write_program(&t3, &format!("#!/bin/sh\nhome='/home/me/.t3'\napp='{quoted}'\nexit 127\n"));
    assert!(!installed());
    assert_eq!(threads(), 0);
    std::fs::write(&app, "").unwrap();
    assert!(installed());
    assert_eq!(threads(), 1);
}
