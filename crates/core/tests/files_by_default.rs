//! Laws of where a picture and an artifact's page end up on Bitbucket (`artifact_files::goes` with `artifact_files::route`),
//! every case of them: an adapter that takes it, refuses the file, is signed out or does not run, or none;
//! `downloads` on, off or not said; a host that takes files, is on the Free plan, or refuses the token.
//!
//! a. It is in one place or in none, and with none nothing was sent anywhere.
//! b. An adapter comes first, and one that fails stops it there. What it refuses goes to Downloads only where
//!    `downloads = true` says so; with no adapter, unless `downloads = false`.
//! c. In Downloads it is at the address of its own repository, and another reader's token reads it back.
//! d. What the app says beforehand (`files_go`) is what happens, once it looked (`warm`), and looking writes nothing.
//! e. A push whose pictures cannot go up leaves no branch on the host, whatever was known before it.
//!
//! Source: decided 2026-12-26 (Downloads is the default, another place first, `downloads = false` is off).
//! Reference: `expected`, from the laws alone.
//! Prove it rejects: `the_reference_never_widens_what_a_place_refused`.

#![cfg(unix)]

use std::path::Path;
use std::sync::Arc;

use murdock_core::artifact_files::{Refused, goes};
use murdock_core::config::RepoRef;
use murdock_core::forge::cache::Cached;
use murdock_core::forge::fake::FakeForge;
use murdock_core::forge::{Forge, ProviderKind, access};

mod support;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Adapter {
    None,
    Takes,
    RefusesTheFile,
    SignedOut,
    Dead,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Host {
    Takes,
    Free,
    TokenLacks,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    AtTheAdapter,
    InDownloads,
    /// Refused as something about the file or the place, so an artifact can go up as text.
    Nowhere,
    /// Something failed: nothing goes on without it.
    Stopped,
}

fn expected(adapter: Adapter, downloads: Option<bool>, host: Host) -> End {
    let there = if host == Host::Takes { End::InDownloads } else { End::Nowhere };
    match (adapter, downloads) {
        (Adapter::Takes, _) => End::AtTheAdapter,
        (Adapter::SignedOut | Adapter::Dead, _) => End::Stopped,
        (Adapter::RefusesTheFile, Some(true)) => there,
        (Adapter::RefusesTheFile, _) => End::Nowhere,
        (Adapter::None, Some(false)) => End::Nowhere,
        (Adapter::None, _) => there,
    }
}

#[test]
fn the_reference_never_widens_what_a_place_refused() {
    assert_eq!(expected(Adapter::RefusesTheFile, None, Host::Takes), End::Nowhere);
    assert_eq!(expected(Adapter::SignedOut, Some(true), Host::Takes), End::Stopped);
}

const AT_THE_ADAPTER: &str = "https://shots.example.com/a.png";

fn script(home: &Path, adapter: Adapter) -> Option<String> {
    let put = match adapter {
        Adapter::None => return None,
        Adapter::Dead => return Some("sh -c 'exit 1'".into()),
        Adapter::Takes => format!(r#"{{"ok":true,"href":"{AT_THE_ADAPTER}"}}"#),
        Adapter::RefusesTheFile => r#"{"ok":false,"kind":"unsupported","error":"not this one"}"#.into(),
        Adapter::SignedOut => r#"{"ok":false,"kind":"signed_out","error":"signed out"}"#.into(),
    };
    let at = home.join(format!("{adapter:?}"));
    let hello = r#"{"ok":true,"name":"t","ops":["put"],"serves":[]}"#;
    std::fs::write(
        &at,
        format!("read -r l\ncase \"$l\" in *'\"hello\"'*) echo '{hello}' ;; *) echo '{put}' ;; esac\n"),
    )
    .unwrap();
    Some(format!("sh {}", at.display()))
}

fn write_config(run: Option<&str>, downloads: Option<bool>) {
    let path = murdock_core::config::default_path().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let artifacts = run.map(|r| format!("artifacts = {{ run = \"{r}\" }}\n")).unwrap_or_default();
    let downloads = downloads.map(|on| format!("downloads = {on}\n")).unwrap_or_default();
    let text = format!(
        "[[connections]]\nname = \"bb\"\nprovider = \"bitbucket\"\nemail = \"e\"\n{artifacts}{downloads}"
    );
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_file_ends_in_the_one_place_that_was_said() {
    let home = tempfile::tempdir().unwrap().keep();
    // SAFETY: the only test in this binary that reads the environment.
    unsafe { std::env::set_var("HOME", &home) };
    murdock_core::secrets::set(&murdock_core::secrets::forge_account("bb"), "t").unwrap();
    let repo =
        RepoRef { provider: Some(ProviderKind::Bitbucket), workspace: "acme".into(), repo: "webapp".into() };
    let (picture, page) = (home.join("Shot 1.png"), home.join("Chart.html"));
    std::fs::write(&picture, b"\x89PNG picture").unwrap();
    std::fs::write(&page, "<h1>Chart</h1>").unwrap();

    let adapters =
        [Adapter::None, Adapter::Takes, Adapter::RefusesTheFile, Adapter::SignedOut, Adapter::Dead];
    for adapter in adapters {
        let run = script(&home, adapter);
        for downloads in [None, Some(true), Some(false)] {
            write_config(run.as_deref(), downloads);
            for host in [Host::Takes, Host::Free, Host::TokenLacks] {
                for (looked, file) in [(false, &picture), (true, &picture), (false, &page), (true, &page)] {
                    let case = format!("{adapter:?} {downloads:?} {host:?} {looked} {}", file.display());
                    access::forget("bb");
                    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).through_adapter());
                    fake.downloads_say(match host {
                        Host::Takes => "",
                        Host::Free => "free",
                        Host::TokenLacks => "scope",
                    });
                    let forge = Cached::new(fake.clone()).for_connection("bb".into(), &repo);
                    if looked {
                        forge.warm();
                        assert!(fake.asked_to_write().is_empty(), "looking writes nothing: {case}");
                    }
                    let says = forge.files_go();
                    let got = match file == &picture {
                        true => forge.upload_picture(file),
                        false => forge.attach_file(1, file),
                    };
                    let end = match &got {
                        Ok(at) if at == AT_THE_ADAPTER => End::AtTheAdapter,
                        Ok(at) => {
                            assert!(
                                at.starts_with("https://bitbucket.org/acme/webapp/downloads/"),
                                "{case}: {at}"
                            );
                            End::InDownloads
                        }
                        Err(e) if Refused::about_the_file(e) => End::Nowhere,
                        Err(_) => End::Stopped,
                    };
                    let want = expected(adapter, downloads, host);
                    assert_eq!(end, want, "{case}: {got:?}");
                    assert_eq!(fake.downloads().len(), usize::from(want == End::InDownloads), "{case}");
                    if looked && adapter == Adapter::None {
                        assert_eq!(says.takes(), want == End::InDownloads, "{case}: {}", says.says());
                    }
                    // Having asked, it knows without looking.
                    if adapter == Adapter::None {
                        assert_eq!(forge.files_go().takes(), want == End::InDownloads, "{case}");
                    }
                    if let (End::InDownloads, Ok(at)) = (end, &got) {
                        read_back(&forge, at, file);
                    }
                }
            }
        }
    }
    another_repositorys_file_is_not_read(&repo);
    a_page_with_nowhere_to_go_is_sent_as_its_text(&repo, &page);
    a_refused_token_is_not_sent_for_the_next_picture(&repo, &picture);
    pictures_are_read_side_by_side(&repo, &home);
    a_push_whose_pictures_stay_pushes_nothing(&repo, &picture);
}

fn a_refused_token_is_not_sent_for_the_next_picture(repo: &RepoRef, picture: &Path) {
    write_config(None, None);
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).through_adapter());
    let forge = Cached::new(fake.clone()).for_connection("bb".into(), repo);
    let at = forge.upload_picture(picture).unwrap();
    let _ = std::fs::remove_file(murdock_core::artifact_files::cache_path(&at).unwrap());
    let conn = murdock_core::config::Config::load().unwrap().connection("bb").unwrap();
    fake.refuse_next("read_download", 1, "401 token expired");
    for _ in 0..2 {
        assert_eq!(murdock_core::artifact_files::fetch_all(&forge, &conn, [at.clone()]), 0);
        assert_eq!(fake.calls("read_download"), 1);
    }
    murdock_core::forge::expiry::clear("bb");
}

/// Eight at once, each once, one that fails stops no other, and none where nobody is there to ask.
fn pictures_are_read_side_by_side(repo: &RepoRef, home: &Path) {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::{Duration, Instant};
    write_config(None, None);
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).through_adapter());
    let forge = Cached::new(fake.clone()).for_connection("bb".into(), repo);
    let conn = murdock_core::config::Config::load().unwrap().connection("bb").unwrap();
    let put = |n: usize| {
        let file = home.join(format!("Side {n}.png"));
        std::fs::write(&file, format!("picture {n}")).unwrap();
        let at = forge.upload_picture(&file).unwrap();
        let _ = std::fs::remove_file(murdock_core::artifact_files::cache_path(&at).unwrap());
        at
    };
    let once: Vec<String> = (0..12).map(put).collect();
    let twice = || once.iter().chain(&once).cloned();
    let fetch = || murdock_core::artifact_files::fetch_all(&forge, &conn, twice());
    assert_eq!(murdock_core::forge::cache::unasked(fetch), 0);
    assert_eq!(fake.calls("read_download"), 0, "nobody is there");

    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    for nth in 1..=once.len() {
        let (now, most) = (now.clone(), most.clone());
        fake.before_next("read_download", nth, move || {
            most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
            let begun = Instant::now();
            while most.load(SeqCst) < 8 && begun.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(50));
            now.fetch_sub(1, SeqCst);
        });
    }
    fake.refuse_next("read_download", 3, "no such file");
    assert_eq!(fetch(), once.len() - 1);
    assert_eq!(fake.calls("read_download"), once.len());
    assert_eq!(most.load(SeqCst), 8);
}

/// Law e, where nobody asked about the plan before, and on GitHub, whose upload promises nothing.
fn a_push_whose_pictures_stay_pushes_nothing(repo: &RepoRef, picture: &Path) {
    use murdock_core::review::kept_files;
    access::forget("bb");
    for host in [ProviderKind::Bitbucket, ProviderKind::GitHub] {
        let (_t, work, git) = support::repo();
        support::sh(&work, &["checkout", "-q", "-b", "feat/shot"]);
        support::commit(&work, "f.txt", "x\n", "Add f");
        let (_, line) = kept_files::attach_local(&git, "feat/shot", picture, None).unwrap();
        kept_files::attach_to_local(&git, "feat/shot", "main", &[line]).unwrap();
        let fake = Arc::new(FakeForge::new(host).through_adapter());
        let forge: Arc<dyn Forge> = match host {
            ProviderKind::GitHub => fake.clone(),
            _ => Arc::new(Cached::new(fake.clone()).for_connection("bb".into(), repo)),
        };
        fake.downloads_say("free");
        fake.refuse_next("upload_picture", 1, "not with this token");
        let push = || {
            let asks = support::asks_nobody(&git);
            murdock_core::stack::submit_up_to(&git, &*forge, "feat/shot", false, &asks)
        };
        let there = || support::sh(&work, &["ls-remote", "--heads", "origin", "feat/shot"]);
        let e = format!("{:#}", push().unwrap_err());
        assert!(e.contains("nothing was pushed"), "{host}: {e}");
        assert_eq!((there().as_str(), fake.calls("create_pr")), ("", 0), "{host}");
        if host == ProviderKind::GitHub {
            push().unwrap();
            assert!(!there().is_empty());
            assert_eq!(fake.calls("upload_picture"), 2, "what went up before the push is not sent again");
        }
    }
    access::forget("bb");
}

/// By a reader whose computer did not put it up, with their own token and no adapter.
fn read_back(forge: &Cached, at: &str, file: &Path) {
    let cache = murdock_core::artifact_files::cache_path(at).unwrap();
    let _ = std::fs::remove_file(&cache);
    let conn = murdock_core::config::Config::load().unwrap().connection("bb").unwrap();
    assert_eq!(murdock_core::artifact_files::fetch_all(forge, &conn, [at.to_string()]), 1, "{at}");
    assert_eq!(std::fs::read(&cache).unwrap(), std::fs::read(file).unwrap());
    std::fs::remove_file(cache).unwrap();
}

fn another_repositorys_file_is_not_read(repo: &RepoRef) {
    write_config(None, None);
    let fake = Arc::new(FakeForge::new(ProviderKind::Bitbucket).through_adapter());
    let forge = Cached::new(fake.clone()).for_connection("bb".into(), repo);
    let conn = murdock_core::config::Config::load().unwrap().connection("bb").unwrap();
    let theirs = "https://bitbucket.org/acme/secrets/downloads/a.png".to_string();
    assert_eq!(murdock_core::artifact_files::fetch_all(&forge, &conn, [theirs]), 0);
    assert_eq!(fake.calls("read_download"), 0, "a comment names it, and the token is not sent for it");
}

/// On the Free plan and with an old token an artifact goes up as it always did, saying why it is text alone.
fn a_page_with_nowhere_to_go_is_sent_as_its_text(repo: &RepoRef, page: &Path) {
    for (says, why) in [("free", "Free plan"), ("scope", "write:repository:bitbucket")] {
        access::forget("bb");
        let fake = Arc::new(FakeForge::seeded(ProviderKind::Bitbucket).through_adapter());
        fake.downloads_say(says);
        let forge = Cached::new(fake.clone()).for_connection("bb".into(), repo);
        let pr = forge.list_open_prs().unwrap()[0].id;
        let done = murdock_core::forge::artifacts::publish(&forge, pr, page, "Chart", None).unwrap();
        assert_eq!(done.artifact.page, None);
        assert!(done.page_refused.as_deref().is_some_and(|w| w.contains(why)), "{:?}", done.page_refused);
        assert!(matches!(forge.files_go(), goes::Goes::Nowhere(_)));
        let marked = access::wanting().contains(&"bb".to_string());
        assert_eq!(marked, says == "scope", "a plan is nothing the token lacks");
    }
    access::forget("bb");
}
