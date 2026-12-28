//! Laws of the way a picture, or an artifact's page on a host without its own artifacts, goes up
//! (`artifact_files::route`).
//!
//! a. The ways are tried in one order: the adapter's `attach`, then its `put`, then Downloads,
//!    each only where the adapter says it does it, or where Downloads is on.
//! b. A way that refuses the file itself (`unsupported`, `too_big`) hands it to the next; any other
//!    failure stops, and no later way is tried. Downloads is never tried after such a failure.
//! c. The address is the first way's that takes it; when none does, the refusal is about the file,
//!    so the comment goes up as text.
//! d. An adapter whose `hello` fails (a closed browser) stops it before any way is tried, Downloads
//!    included, and that failure is never one about the file.
//! e. At most one way ever holds the file: once a way took it, no other is asked, and where none did, no
//!    address is given. With Downloads off it is never asked, whatever the others answer.
//!
//! Source: decided 2026-12-18: an artifact's page goes up as a real attachment on the pull
//! request, and Downloads is a fallback that is turned on in the settings.
//! Domain: an adapter's ops (any of attach, put, get), Downloads on or off, each way answering
//! with an address or any refusal kind or a plain error.
//! Held apart: the adapter's own transport, the host's Downloads call.
//! Reference: `expected` below.
//! Production path: `artifact_files::route::send`.
//! Prove it rejects: `the_reference_never_tries_downloads_after_a_signed_out_browser`.

mod oracle;

use murdock_core::artifact_files::route::{Way, send};
use murdock_core::artifact_files::{Hello, Kind, Refused};
use proptest::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Answer {
    Takes,
    Refuses(Kind),
    Fails,
}

fn answer() -> impl Strategy<Value = Answer> {
    prop_oneof![
        Just(Answer::Takes),
        prop::sample::select(vec![
            Kind::Unsupported,
            Kind::TooBig,
            Kind::SignedOut,
            Kind::WrongIdentity,
            Kind::Unreachable,
            Kind::Other
        ])
        .prop_map(Answer::Refuses),
        Just(Answer::Fails),
    ]
}

fn about_the_file(a: Answer) -> bool {
    matches!(a, Answer::Refuses(Kind::Unsupported | Kind::TooBig))
}

/// What should be tried, and what should come of it, written from the laws alone.
fn expected(
    attach: bool,
    put: bool,
    downloads: bool,
    answers: [Answer; 3],
) -> (Vec<Way>, Result<Way, Option<Answer>>) {
    let offered: Vec<(Way, Answer)> = [
        (attach, Way::Attach, answers[0]),
        (put, Way::Put, answers[1]),
        (downloads, Way::Downloads, answers[2]),
    ]
    .into_iter()
    .filter(|(on, _, _)| *on)
    .map(|(_, w, a)| (w, a))
    .collect();
    let mut tried = Vec::new();
    for (w, a) in offered {
        tried.push(w);
        if a == Answer::Takes {
            return (tried, Ok(w));
        }
        if !about_the_file(a) {
            return (tried, Err(Some(a)));
        }
    }
    (tried, Err(None))
}

fn href(w: Way) -> String {
    format!("https://x/{w:?}")
}

fn run(
    adapter: Option<Result<Vec<&str>, Kind>>,
    downloads: bool,
    answers: [Answer; 3],
) -> (Vec<Way>, anyhow::Result<String>) {
    let hello = adapter.map(|r| match r {
        Ok(ops) => Ok(Hello { ops: ops.iter().map(|s| s.to_string()).collect(), ..Hello::default() }),
        Err(k) => Err(Refused::new(k, "hello failed").into()),
    });
    let mut tried = Vec::new();
    let there = if downloads { Ok(()) } else { Err("it is off".to_string()) };
    let got = send(hello, there, |w| {
        tried.push(w);
        let a = answers[match w {
            Way::Attach => 0,
            Way::Put => 1,
            Way::Downloads => 2,
        }];
        match a {
            Answer::Takes => Ok(href(w)),
            Answer::Refuses(k) => Err(Refused::new(k, format!("{w:?} refused")).into()),
            Answer::Fails => Err(anyhow::anyhow!("{w:?} failed")),
        }
    });
    (tried, got)
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_page_goes_the_first_way_that_takes_it(
        has_adapter in any::<bool>(),
        hello_fails in prop::option::weighted(0.2, prop::sample::select(vec![
            Kind::Unreachable, Kind::SignedOut, Kind::Unsupported, Kind::TooBig, Kind::Other,
        ])),
        attach in any::<bool>(),
        put in any::<bool>(),
        get in any::<bool>(),
        downloads in any::<bool>(),
        answers in [answer(), answer(), answer()],
    ) {
        let ops: Vec<&str> = [("attach", attach), ("put", put), ("get", get)]
            .into_iter()
            .filter(|(_, on)| *on)
            .map(|(op, _)| op)
            .collect();
        let adapter = has_adapter.then(|| hello_fails.map_or(Ok(ops), Err));
        let (tried, got) = run(adapter, downloads, answers);
        if has_adapter && let Some(k) = hello_fails {
            prop_assert!(tried.is_empty(), "nothing is tried after a failed hello ({k:?}): {tried:?}");
            let e = got.unwrap_err();
            prop_assert!(!Refused::about_the_file(&e), "{e:#}");
            return Ok(());
        }
        let (want_tried, want) =
            expected(has_adapter && attach, has_adapter && put, downloads, answers);
        prop_assert_eq!(&tried, &want_tried);
        match (want, got) {
            (Ok(w), Ok(h)) => prop_assert_eq!(h, href(w)),
            (Err(None), Err(e)) => prop_assert!(Refused::about_the_file(&e), "{e:#}"),
            (Err(Some(Answer::Refuses(k))), Err(e)) => prop_assert_eq!(Refused::kind_of(&e), k),
            (Err(Some(_)), Err(e)) => prop_assert!(!Refused::about_the_file(&e), "{e:#}"),
            (want, got) => prop_assert!(false, "wanted {want:?}, got {got:?}"),
        }
    }
}

#[test]
fn the_reference_never_tries_downloads_after_a_signed_out_browser() {
    let answers = [Answer::Refuses(Kind::SignedOut), Answer::Takes, Answer::Takes];
    let (tried, got) = expected(true, true, true, answers);
    assert_eq!(tried, [Way::Attach]);
    assert_eq!(got, Err(Some(Answer::Refuses(Kind::SignedOut))));
    let (tried, got) = expected(
        true,
        true,
        true,
        [Answer::Refuses(Kind::TooBig), Answer::Refuses(Kind::Unsupported), Answer::Takes],
    );
    assert_eq!(tried, [Way::Attach, Way::Put, Way::Downloads]);
    assert_eq!(got, Ok(Way::Downloads));
    let (tried, _) = expected(false, false, false, answers);
    assert!(tried.is_empty());
}
