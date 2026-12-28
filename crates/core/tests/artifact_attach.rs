//! An artifact's page on a Bitbucket-like host (the fake, taking no file itself) goes up through
//! the connection's artifact adapter, a command here, and falls back to Downloads only where
//! `downloads = true` says so and the adapter cannot take the file. Read back from Downloads on a
//! machine that did not put it up.

#![cfg(unix)]

#[path = "support/python.rs"]
mod python;

use murdock_core::forge::fake::opens;
use std::path::Path;
use std::sync::Arc;

use murdock_core::config::RepoRef;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{CreatePr, Forge, ProviderKind, artifacts};

/// A command adapter whose `hello` says `ops`, and that answers `put` and `attach` with `put` and
/// `attach` (each a whole JSON answer), noting every request's op in `NAME.log` and the whole
/// request in `NAME.requests`.
fn adapter(dir: &Path, name: &str, ops: &str, put: &str, attach: &str) -> String {
    let script = dir.join(name);
    let log = dir.join(format!("{name}.log"));
    let requests = dir.join(format!("{name}.requests"));
    std::fs::write(
        &script,
        format!(
            r#"read -r l
op=$(printf %s "$l" | sed 's/.*"op":"\([a-z]*\)".*/\1/')
echo "$op" >> '{log}'
printf '%s\n' "$l" >> '{requests}'
case "$op" in
hello) echo '{{"ok":true,"name":"t","ops":{ops},"serves":[]}}' ;;
put) echo '{put}' ;;
attach) echo '{attach}' ;;
*) echo '{{"ok":false,"kind":"unsupported","error":"no"}}' ;;
esac
"#,
            log = log.display(),
            requests = requests.display()
        ),
    )
    .unwrap();
    format!("sh {}", script.display())
}

fn ops(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(format!("{name}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The `scope.pr` of every `attach` and `put` the adapter `name` was asked.
fn prs_asked(dir: &Path, name: &str) -> Vec<Option<u64>> {
    std::fs::read_to_string(dir.join(format!("{name}.requests")))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .filter(|v| v["op"] != "hello")
        .map(|v| v["scope"]["pr"].as_u64())
        .collect()
}

fn config(run: &str, downloads: bool) {
    write_config(&format!("{{ run = \"{run}\" }}"), downloads);
}

fn write_config(artifacts: &str, downloads: bool) {
    let path = murdock_core::config::default_path().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        format!(
            "[[connections]]\nname = \"bb\"\nprovider = \"bitbucket\"\nemail = \"e\"\nartifacts = {artifacts}\ndownloads = {downloads}\n"
        ),
    )
    .unwrap();
}

const TOOK: &str =
    r#"{"ok":true,"href":"https://bitbucket.org/acme/webapp/pull-requests/1/attachments/x.html"}"#;
const NOT_A_PICTURE: &str = r#"{"ok":false,"kind":"unsupported","error":"a description takes pictures"}"#;
const SIGNED_OUT: &str = r#"{"ok":false,"kind":"signed_out","error":"signed out"}"#;

#[test]
fn a_page_is_attached_else_put_in_downloads_only_where_that_is_on() {
    let home = tempfile::tempdir().unwrap().keep();
    // SAFETY: the only test in this binary, before anything reads the environment.
    unsafe { std::env::set_var("HOME", &home) };
    murdock_core::secrets::set(&murdock_core::secrets::forge_account("bb"), "t").unwrap();
    let page = home.join("Chart.html");
    std::fs::write(&page, "<h1>Chart</h1><p>Bars</p>").unwrap();
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).through_adapter());
    let repo =
        RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: "webapp".into() };
    let forge = Cached::new(fake.clone()).for_connection("bb".into(), &repo);
    let open = |branch: &str| forge.create_pr(&opens(branch, "main")).unwrap().id;
    // The second pull request, so a page that names the first, or none, is caught.
    let (_, pr) = (open("a"), open("b"));
    assert_eq!(pr, 2);

    // Turned off, the error says so and how to choose a place.
    write_config("\"none\"", false);
    let e = format!("{:#}", forge.upload_picture(&page).unwrap_err());
    assert!(e.contains("Downloads is off") && e.contains("artifact storage setup bb"), "{e}");

    // The adapter attaches: the page is a pull request attachment, and Downloads is left alone.
    config(&adapter(&home, "attaches", r#"["put","attach"]"#, NOT_A_PICTURE, TOOK), true);
    let got = artifacts::publish(&forge, pr, &page, "Chart", None).unwrap();
    assert_eq!(
        got.artifact.page.as_deref(),
        Some("https://bitbucket.org/acme/webapp/pull-requests/1/attachments/x.html"),
        "{:?}",
        got.page_refused
    );
    assert!(got.page_refused.is_none());
    assert_eq!(ops(&home, "attaches"), ["hello", "attach"]);
    assert_eq!(prs_asked(&home, "attaches"), [Some(pr)], "attached to its own pull request");
    assert!(fake.downloads().is_empty());

    // It cannot attach and takes only pictures, and Downloads is off: the comment is text alone.
    config(&adapter(&home, "pictures", r#"["put"]"#, NOT_A_PICTURE, TOOK), false);
    let got = artifacts::publish(&forge, pr, &page, "Chart", None).unwrap();
    assert_eq!(got.artifact.page, None);
    assert!(got.page_refused.as_deref().is_some_and(|w| w.contains("pictures")), "{:?}", got.page_refused);
    assert_eq!(ops(&home, "pictures"), ["hello", "put"]);
    assert_eq!(prs_asked(&home, "pictures"), [Some(pr)]);
    assert!(fake.downloads().is_empty());

    // Downloads on: the page goes there, named by its pull request and contents.
    config(&adapter(&home, "pictures", r#"["put"]"#, NOT_A_PICTURE, TOOK), true);
    let got = artifacts::publish(&forge, pr, &page, "Chart", None).unwrap();
    let url = got.artifact.page.clone().unwrap();
    assert!(url.starts_with(&format!("https://bitbucket.org/acme/webapp/downloads/pr{pr}-Chart-")), "{url}");
    assert_eq!(fake.downloads().len(), 1);

    // Another machine, without the cache, reads it back from Downloads with the token.
    std::fs::remove_file(murdock_core::artifact_files::cache_path(&url).unwrap()).unwrap();
    let file = artifacts::page_file(&forge, None, pr, &url, None).unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), "<h1>Chart</h1><p>Bars</p>");

    // A closed browser (an adapter that answers nothing) stops it too, though Downloads is on:
    // nothing is sent, and the page does not go somewhere wider for want of the browser.
    let before = forge.comments(pr).unwrap();
    config("sh -c 'exit 1'", true);
    let e = artifacts::publish(&forge, pr, &page, "Chart", None).unwrap_err();
    assert!(!murdock_core::artifact_files::Refused::about_the_file(&e), "{e:#}");
    assert_eq!(fake.downloads().len(), 1);
    forge.invalidate_pr(pr);
    assert_eq!(forge.comments(pr).unwrap(), before);

    // A signed-out browser stops it: nothing is sent, and Downloads is not tried.
    std::fs::write(&page, "<h1>Chart</h1><p>Taller bars</p>").unwrap();
    config(&adapter(&home, "out", r#"["put","attach"]"#, NOT_A_PICTURE, SIGNED_OUT), true);
    let before = forge.comments(pr).unwrap();
    assert!(artifacts::publish(&forge, pr, &page, "Chart", None).is_err());
    assert_eq!(ops(&home, "out"), ["hello", "attach"]);
    assert_eq!(fake.downloads().len(), 1);
    forge.invalidate_pr(pr);
    assert_eq!(forge.comments(pr).unwrap(), before);

    // Replaced with other contents: the new page goes to Downloads and the earlier one is deleted.
    config(&adapter(&home, "pictures", r#"["put"]"#, NOT_A_PICTURE, TOOK), true);
    let got = artifacts::publish(&forge, pr, &page, "Chart", None).unwrap();
    let newer = got.artifact.page.unwrap();
    assert_ne!(newer, url);
    assert_eq!(fake.downloads(), [newer.rsplit('/').next().unwrap()]);

    // Taken off: its comment and its page in Downloads both go.
    assert_eq!(artifacts::remove(&forge, pr, "Chart").unwrap(), 1);
    assert!(fake.downloads().is_empty());

    shared_and_failed_writes(&fake, &forge, pr, &page);
    among_the_attachments(&home, &forge, pr, &page);
    charts_go_up_and_come_back(&home, &fake, &forge);
}

/// An adapter that keeps what is attached in the folder `shelf`, all of it this account's.
const SHELF: &str = r#"
import base64, json, pathlib, sys
shelf = pathlib.Path(sys.argv[1])
q = json.loads(sys.stdin.readline())
out = {"ok": True}
if q["op"] == "hello":
    out |= {"name": "shelf", "ops": ["attach", "attachments", "attachment", "detach"], "serves": []}
elif q["op"] == "attach":
    (shelf / q["name"]).write_bytes(base64.b64decode(q["data"]))
elif q["op"] == "attachments":
    out["attachments"] = [{"name": f.name, "mine": True} for f in shelf.iterdir()]
elif q["op"] == "attachment":
    out |= {"type": "image/png", "data": base64.b64encode((shelf / q["name"]).read_bytes()).decode()}
elif q["op"] == "detach":
    (shelf / q["name"]).unlink()
print(json.dumps(out))
"#;

/// A chart of a description is attached through the adapter as a picture that holds its text, and another
/// computer reads it back from there. One that cannot go up stays here and goes with the next save.
fn charts_go_up_and_come_back(home: &Path, fake: &FakeForge, forge: &Cached) {
    use murdock_core::diagram::picture;
    use murdock_core::forge::charts;
    let shelf = home.join("shelf");
    std::fs::create_dir_all(&shelf).unwrap();
    std::fs::write(home.join("shelf.py"), SHELF).unwrap();
    let kept = || {
        let files = std::fs::read_dir(&shelf).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap());
        files.collect::<Vec<_>>()
    };
    let works = || {
        let run =
            format!("{} {} {}", python::python().display(), home.join("shelf.py").display(), shelf.display());
        config(&run, false);
    };
    let chart = "flowchart TD\n  A[Read it] --> B[Write it]";
    let text = format!("## The flow\n\n```mermaid\n{chart}\n```\n\nAnd then.");

    config(&adapter(home, "chart-out", r#"["attach"]"#, NOT_A_PICTURE, SIGNED_OUT), false);
    let req = CreatePr { title: "Chart".into(), description: text.clone(), ..opens("chart", "main") };
    let opened = forge.create_pr(&req).unwrap();
    let (pr, sent) = (opened.id, || fake.get_pr(opened.id).unwrap().written().to_string());
    assert_eq!(opened.written(), text);
    assert!(sent().contains("(could not be attached)") && !sent().contains("-->"), "{}", sent());
    assert!(charts::left_here(&text)[0].contains("signed out"), "{:?}", charts::left_here(&text));

    works();
    let plan = forge.planned_text(&text);
    assert_eq!(plan, "## The flow\n\n[a diagram: becomes an attached picture]\n\nAnd then.");
    forge.update_pr_text(pr, None, Some(&text)).unwrap();
    assert!(charts::left_here(&text).is_empty());
    let [name] = &kept()[..] else { panic!("{:?}", kept()) };
    assert_eq!(sent(), format!("## The flow\n\nDiagram: `{name}` (in Attachments)\n\nAnd then."));
    let png = std::fs::read(shelf.join(name)).unwrap();
    assert_eq!(picture::text_in(&png).as_deref(), Some(chart));

    // Another computer, which has neither read nor written it.
    let _ = std::fs::remove_dir_all(murdock_core::brand::cache_dir().unwrap());
    std::fs::remove_dir_all(murdock_core::brand::data_dir().unwrap().join("charts")).unwrap();
    charts::forget_for_a_test();
    forge.invalidate_pr(pr);
    let mut read = forge.get_pr(pr).unwrap();
    assert!(read.written().contains("(in Attachments)"));
    charts::read_pr(forge, &mut read);
    assert_eq!(read.written(), text);

    forge.update_pr_text(pr, None, Some("No chart.")).unwrap();
    assert_eq!(kept(), [""; 0]);
}

/// On a host whose attachments have no address the comment says in words where the page is, and it is
/// read back through the adapter, as the file its name says or not at all.
fn among_the_attachments(home: &Path, forge: &Cached, pr: u64, page: &Path) {
    use murdock_core::artifact_files::{self, attached};
    let text = "<h1>Attached</h1><p>Bars</p>";
    std::fs::write(page, text).unwrap();
    let all = r#"["put","attach","attachment","detach","whoami"]"#;
    let answers = |name: &str, attach: &str| config(&adapter(home, name, all, NOT_A_PICTURE, attach), false);
    answers("keeps", r#"{"ok":true,"download":"https://m.test/f?token=SECRET"}"#);
    let got = artifacts::publish(forge, pr, page, "Bars", None).unwrap().artifact;
    let place = got.page.clone().unwrap();
    let name = attached::named(&place).unwrap();
    assert_eq!(name, attached::name("Bars.html", text.as_bytes()));
    let body = |forge: &Cached| {
        forge.invalidate_pr(pr);
        forge.comments(pr).unwrap().into_iter().find(|c| Some(c.id) == got.comment).unwrap().body
    };
    let line = format!("**Artifact · Bars**\n\nPage: `{name}` (in Attachments)\n\n_");
    assert!(body(forge).starts_with(&line) && !body(forge).contains("Attached\n"), "{}", body(forge));
    assert!(!body(forge).contains("SECRET") && !body(forge).contains("]("), "{}", body(forge));
    assert_eq!(
        artifacts::list(forge, pr, None).unwrap().last().unwrap().page.as_deref(),
        Some(place.as_str())
    );

    // What it says is read from the page, with nothing it runs.
    assert_eq!(got.body, "");
    assert_eq!(artifacts::page_text(forge, None, pr, &got).unwrap(), "# Attached\n\nBars");

    // Another machine, without the cache: the adapter's bytes, once they are what the name says.
    let conn = || murdock_core::config::Config::load().unwrap().connection("bb").unwrap();
    let read = |said: &str| {
        std::fs::remove_file(artifact_files::cache_path(&place).unwrap()).ok();
        let script = format!("{}/reads", home.display());
        std::fs::write(
            &script,
            format!(
                "read -r l\ncase \"$l\" in *hello*) echo '{{\"ok\":true,\"ops\":{all}}}';; *) echo '{said}';; esac\n"
            ),
        )
        .unwrap();
        config(&format!("sh {script}"), false);
        artifacts::page_file(forge, Some(&conn()), pr, &place, Some("me"))
            .map(|f| std::fs::read_to_string(f).unwrap())
    };
    let data = |t: &str| {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(t)
    };
    assert_eq!(read(&format!(r#"{{"ok":true,"data":"{}"}}"#, data(text))).unwrap(), text);
    let e =
        format!("{:#}", read(&format!(r#"{{"ok":true,"data":"{}"}}"#, data("<p>other</p>"))).unwrap_err());
    assert!(e.contains("is not the file it was"), "{e}");

    // An address with more than a place in it, a download link, is not kept and not said.
    answers("links", r#"{"ok":true,"href":"https://m.test/f/binary?token=SECRET"}"#);
    let before = body(forge);
    let e = format!("{:#}", artifacts::publish(forge, pr, page, "Bars", None).unwrap_err());
    assert!(!e.contains("SECRET") && !e.contains("m.test"), "{e}");
    assert_eq!(body(forge), before);

    // A browser that has not allowed the file store: nothing is sent, and it is no banner of the app's.
    let shut = r#"{"ok":false,"kind":"not_allowed","error":"no way to files.test"}"#;
    answers("shut", shut);
    let e = format!("{:#}", artifacts::publish(forge, pr, page, "Bars", None).unwrap_err());
    assert!(e.contains("no way to files.test"), "{e}");
    assert_eq!(body(forge), before);
    let (asked, open) = (home.join("asked"), home.join("open"));
    let script = home.join("whoami");
    std::fs::write(
        &script,
        format!(
            r#"read -r l
case "$l" in
*whoami*) if [ -e '{open}' ]; then b='[]'; else b='["files.test"]'; fi
  echo "{{\"ok\":true,\"identity\":{{\"id\":\"me\"}},\"blocked\":$b}}" ;;
*) printf '%s\n' "$l" >> '{asked}'; echo '{{"ok":true}}' ;;
esac
"#,
            open = open.display(),
            asked = asked.display()
        ),
    )
    .unwrap();
    write_config(&format!("{{ run = \"sh {}\", identity = \"me\" }}", script.display()), false);
    artifact_files::check();
    assert_eq!(artifact_files::problem(), None, "only who tries is asked");
    let adapter = artifact_files::for_connection(&conn()).unwrap();
    assert_eq!(adapter.blocked().unwrap(), ["files.test"]);
    adapter.allow().unwrap();
    assert!(std::fs::read_to_string(&asked).unwrap().contains(r#""op":"allow""#));
    std::fs::write(&open, "").unwrap();
    assert!(adapter.blocked().unwrap().is_empty());
    a_sign_in_ends_what_was_said(home);
}

/// A program whose connection expects nobody, signed out until `in` is there.
fn a_sign_in_ends_what_was_said(home: &Path) {
    use murdock_core::artifact_files;
    let (script, signed_in) = (home.join("s3"), home.join("in"));
    let said = |ops: &str| {
        let text = format!(
            r#"read -r l
case "$l" in
*hello*) echo '{{"ok":true,"name":"s3","ops":{ops}}}' ;;
*) if [ -e '{}' ]; then echo '{{"ok":true,"href":"https://m.test/x","identity":{{"id":"me"}}}}'
  else echo '{{"ok":false,"kind":"signed_out","error":"run aws sso login"}}'; fi ;;
esac
"#,
            signed_in.display()
        );
        std::fs::write(&script, text).unwrap();
    };
    let page = home.join("Chart.html");
    let put = || artifact_files::upload("bb", &Default::default(), &page, || panic!("Downloads is off"));
    for (ops, asks) in [(r#"["put"]"#, false), (r#"["put","whoami","signin"]"#, true)] {
        said(ops);
        // Another command line each time, or the `hello` kept is the one before.
        config(&format!("sh {} {asks}", script.display()), false);
        assert!(format!("{:#}", put().unwrap_err()).contains("aws sso login"), "who tries is told");
        let p = artifact_files::problem().unwrap();
        assert!(p.says.starts_with("bb: signed out") && !p.says.contains("aws"), "{}", p.says);
        assert_eq!((p.detail.as_str(), p.signs_in), ("run aws sso login", asks));
        let since = p.since;
        artifact_files::later("bb");
        assert!(put().is_err(), "put off, who tries is still told");
        assert_eq!(artifact_files::problem(), None);
        std::fs::write(&signed_in, "").unwrap();
        assert_eq!(artifact_files::check(), asks, "only a program that knows who it is can be asked");
        put().unwrap();
        std::fs::remove_file(&signed_in).unwrap();
        put().unwrap_err();
        assert!(artifact_files::problem().is_some_and(|p| p.since != since), "solved, and back");
        std::fs::write(&signed_in, "").unwrap();
        put().unwrap();
        assert_eq!(artifact_files::problem(), None);
        std::fs::remove_file(&signed_in).unwrap();
    }
}

fn file_of(url: &str) -> String {
    url.rsplit('/').next().unwrap().to_string()
}

/// A file a teammate's artifact links stays; a write the host surely refused loses its new page,
/// and one it may have taken keeps it and says so.
fn shared_and_failed_writes(fake: &FakeForge, forge: &Cached, pr: u64, page: &Path) {
    use murdock_core::forge::artifacts::{Kind, NewArtifact, comment_text};
    let set = |text: &str| std::fs::write(page, text).unwrap();
    let files = |want: &[&str]| {
        let mut want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(fake.downloads(), want);
    };

    // A teammate publishes the same name with the same bytes, so the same file in Downloads.
    set("<h1>Shared</h1>");
    let shared = artifacts::publish(forge, pr, page, "Chart", None).unwrap().artifact.page.unwrap();
    let theirs =
        NewArtifact { name: "Chart".into(), kind: Kind::Html, body: "<h1>Shared</h1>".into(), commit: None };
    fake.comment_as("teammate", pr, &comment_text(&theirs, Some(&shared)), None);
    forge.invalidate_pr(pr);
    // Replacing mine keeps it: their comment links it.
    set("<h1>Mine now</h1>");
    let mine = artifacts::publish(forge, pr, page, "Chart", None).unwrap().artifact.page.unwrap();
    files(&[&file_of(&shared), &file_of(&mine)]);
    // Removing mine deletes only my file.
    assert_eq!(artifacts::remove(forge, pr, "Chart").unwrap(), 1);
    files(&[&file_of(&shared)]);

    // A report of mine, then an edit the host refuses: the new page goes, the earlier one stays.
    set("<h1>Report one</h1>");
    let one = artifacts::publish(forge, pr, page, "Report", None).unwrap().artifact.page.unwrap();
    set("<h1>Report two</h1>");
    fake.refuse_next("update_comment", 1, "403 forbidden");
    artifacts::publish(forge, pr, page, "Report", None).unwrap_err();
    files(&[&file_of(&shared), &file_of(&one)]);

    // An edit that timed out may have landed: its page stays, and the error names it.
    fake.refuse_next("update_comment", 1, "timeout");
    let e = format!("{:#}", artifacts::publish(forge, pr, page, "Report", None).unwrap_err());
    let two = fake.downloads().into_iter().find(|f| *f != file_of(&shared) && *f != file_of(&one));
    let two = two.unwrap_or_else(|| panic!("the page that may be live is gone: {e}; {:?}", fake.downloads()));
    assert!(e.contains(&two) && e.contains("stays in the repository's Downloads"), "{e}");
    files(&[&file_of(&shared), &file_of(&one), &two]);

    // A new artifact whose post the host refuses loses its page; one that timed out keeps it.
    set("<h1>Notes</h1>");
    fake.refuse_next("comment", 1, "403 forbidden");
    artifacts::publish(forge, pr, page, "Notes", None).unwrap_err();
    files(&[&file_of(&shared), &file_of(&one), &two]);
    fake.refuse_next("comment", 1, "timeout");
    let e = format!("{:#}", artifacts::publish(forge, pr, page, "Notes", None).unwrap_err());
    assert!(e.contains("stays in the repository's Downloads"), "{e}");
    assert_eq!(fake.downloads().len(), 4);
}
