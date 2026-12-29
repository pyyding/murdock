//! Law: whatever the phone puts into a query, the daemon reads back: a branch or a path comes
//! out the characters it went in, and a query nobody encoded properly is read as it stands and
//! never an error or a panic.
//!
//! Source: `docs/mobile.md`, "Asking"; RFC 3986's percent-encoding as `encodeURIComponent` writes
//! it is the reference, written out here.
//! Domain: any text as a value, other parameters around it; and any ASCII as a raw path.
//! Reference: `encode` below.
//! Production path: `remote::http::Request::param`, which every route reads its query with.
//! Prove it rejects: `a_form_decoder_would_fail`.

mod oracle;

use murdock_core::remote::http::Request;
use murdock_core::text::decode;
use proptest::prelude::*;

/// `encodeURIComponent`: everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )` as UTF-8 bytes.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            true => (b as char).to_string(),
            false => format!("%{b:02X}"),
        })
        .collect()
}

fn get(path: String) -> Request {
    Request {
        method: "GET".into(),
        path,
        bearer: None,
        body: vec![],
        range: None,
        gzip: false,
        from_page: false,
    }
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn a_value_comes_out_as_it_went_in(branch in "\\PC*", path in ".*") {
        let r = get(format!("/v1/file?repo=a%2Fb&branch={}&path={}", encode(&branch), encode(&path)));
        prop_assert_eq!(r.param("branch"), Some(branch));
        prop_assert_eq!(r.param("path"), Some(path));
        prop_assert_eq!(r.param("repo"), Some("a/b".to_string()));
        prop_assert_eq!(r.param("nothing"), None);
    }

    #[test]
    fn anything_can_be_asked(raw in "[ -~]{0,40}") {
        let _ = get(raw.clone()).param("repo");
        if !raw.contains('%') {
            prop_assert_eq!(decode(&raw), raw);
        }
    }
}

#[test]
fn a_form_decoder_would_fail() {
    assert_eq!(decode("a+b%2Bc"), "a+b+c", "a plus in a branch's name is a plus");
}
