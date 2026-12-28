//! Law: a crash's address is never longer than GitHub takes, also where a login page carries it on, and
//! what it carries of the report is whole lines of it from the top: all of them where they fit.
//!
//! Source:           decided 2026-12-28: a crash report is an issue the person opens in the browser, cut to
//!                   the part that tells most; `docs/reports.md`, "Crashes"
//! Domain:           messages and backtraces of any length and any letters, on a system of any name. Held
//!                   apart: the frames before the panic, which a unit test of `issue.rs` leaves out
//! Reference:        the address decoded here, by the rule for a query and not by the code that wrote it
//! Production path:  `Issues::crash`, which the crash card, its command and nothing else calls
//! Prove it rejects: `the_law_can_fail` gives it an address that is too long, and one cut inside a line

use murdock_core::reports::issue::{Issues, LONGEST};
use murdock_core::reports::{Report, Scrub};
use proptest::prelude::*;

const CUT: &str = "\n(cut to fit in the address)";

fn encoded(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    text.bytes().map(|b| if plain(b) { (b as char).into() } else { format!("%{b:02X}") }).collect()
}

fn field(url: &str, id: &str) -> String {
    let (_, rest) = url.split_once(&format!("&{id}=")).unwrap();
    let mut bytes = rest.split('&').next().unwrap().bytes();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            b => b,
        });
    }
    String::from_utf8(out).unwrap()
}

fn broken(url: &str, whole: &str) -> Option<String> {
    if encoded(url).len() > LONGEST {
        return Some(format!("{} bytes", encoded(url).len()));
    }
    let carried = field(url, "report");
    if carried == whole {
        return None;
    }
    let Some(kept) = carried.strip_suffix(CUT) else {
        return Some(format!("it does not say it was cut: {carried}"));
    };
    if !whole.starts_with(&format!("{kept}\n")) {
        return Some(format!("not whole lines from the top: {kept}"));
    }
    let left = LONGEST - encoded(url).len();
    let next = whole[kept.len() + 1..].lines().next().unwrap_or_default();
    (encoded(&encoded(next)).len() + 5 <= left).then(|| format!("{next:?} would have fitted"))
}

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(prop_oneof![3 => "[ -~]{0,120}", 1 => "[ -~é李🐕%&]{0,40}"], 0..150)
        .prop_map(|lines| lines.join("\n"))
}

proptest! {
    #[test]
    fn a_crash_fits_in_an_address(message in "[ -~é李🐕]{1,300}", trace in text(), os in "[ -~李]{0,100}") {
        let mut report = Report::crash("0.2.0+bb8a6d7", "", "main", "", &Scrub::default());
        (report.message, report.backtrace, report.os) = (message, trace, os);
        let trace: Vec<&str> = report.backtrace.lines().map(str::trim).collect();
        let whole = format!("thread main\n{}\n\n{}", report.message, trace.join("\n"));
        let url = Issues::at("https://github.com/o/r").unwrap().crash(&report);
        prop_assert_eq!(broken(&url, whole.trim_end()), None);
    }
}

#[test]
fn the_law_can_fail() {
    let whole = "one\ntwo\nthree";
    let url = |report: &str| format!("https://github.com/o/r/issues/new?a=b&report={}", encoded(report));
    assert_eq!(broken(&url(whole), whole), None);
    assert!(broken(&url(&"a".repeat(LONGEST)), whole).is_some());
    assert!(broken(&url(&format!("one\ntw{CUT}")), whole).is_some());
    assert!(broken(&url(&format!("one{CUT}")), whole).is_some());
    assert!(broken(&url("one"), whole).is_some());
}
