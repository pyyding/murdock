//! Law: only a manifest signed by the built-in key is read, and only exactly as it was signed.
//!
//! Source:           docs/release.md, "What an installed copy trusts"
//! Domain:           a manifest with any version, notes and files; any one byte of it or of its
//!                   signature changed, cut or added; any other key
//! Reference:        the signature of the untouched bytes, made by the `minisign` crate, which
//!                   shares no code with the verifier; the manifest it was written from
//! Production path:  `update::Manifest::verified`, which every check for updates goes through
//! Prove it rejects: `the_law_can_fail` reads a tampered manifest without its signature

use minisign::{KeyAlgorithm, KeyPair};
use murdock_core::update::{FORMAT, File, Manifest, News};
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::io::Cursor;

fn pair() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

fn sign(pair: &KeyPair, bytes: &[u8]) -> String {
    minisign::sign(Some(&pair.pk), &pair.sk, Cursor::new(bytes), Some("a release"), None).unwrap().to_string()
}

fn manifest() -> impl Strategy<Value = Manifest> {
    let file = ("[a-z0-9]{1,12}", 1u64..1 << 30, "[0-9a-f]{64}").prop_map(|(name, size, sha256)| File {
        url: format!("https://example.com/{name}.tar.gz"),
        size,
        sha256,
    });
    let files = prop::collection::btree_map("(macos|linux)-(aarch64|x86_64)", file, 1..4);
    ((0u64..4, 0u64..30, 0u64..9), prop::collection::vec("\\PC{0,20}", 0..4), files).prop_map(
        |((a, b, c), notes, files): (_, _, BTreeMap<String, File>)| Manifest {
            format: FORMAT,
            version: semver::Version::new(a, b, c),
            commit: "bb8a6d7".into(),
            date: "2026-12-13".into(),
            news: vec![News { version: semver::Version::new(a, b, c), notes }],
            files,
        },
    )
}

#[derive(Debug, Clone)]
enum Harm {
    Flip(prop::sample::Index, u8),
    Cut(prop::sample::Index),
    Add(u8),
}

fn harm() -> impl Strategy<Value = Harm> {
    prop_oneof![
        3 => (any::<prop::sample::Index>(), 1u8..=255).prop_map(|(at, by)| Harm::Flip(at, by)),
        1 => any::<prop::sample::Index>().prop_map(Harm::Cut),
        1 => any::<u8>().prop_map(Harm::Add),
    ]
}

fn harmed(bytes: &[u8], harm: &Harm) -> Vec<u8> {
    let mut out = bytes.to_vec();
    match harm {
        Harm::Flip(at, by) => out[at.index(bytes.len())] ^= by,
        Harm::Cut(at) => out.truncate(at.index(bytes.len())),
        Harm::Add(b) => out.push(*b),
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn only_the_signed_bytes_are_read(m in manifest(), harms in prop::collection::vec(harm(), 8)) {
        let pair = pair();
        let key = pair.pk.to_base64();
        let bytes = serde_json::to_vec_pretty(&m).unwrap();
        let signature = sign(&pair, &bytes);
        prop_assert_eq!(&Manifest::verified(&bytes, &signature, &key).unwrap(), &m);
        for harm in &harms {
            prop_assert!(Manifest::verified(&harmed(&bytes, harm), &signature, &key).is_err(), "{harm:?}");
        }
        let other = self::pair();
        prop_assert!(Manifest::verified(&bytes, &sign(&other, &bytes), &key).is_err(), "another key");
        // A signature moved from another release says nothing about this one.
        prop_assert!(Manifest::verified(&bytes, &sign(&pair, b"{}"), &key).is_err(), "another manifest");
    }
}

/// What a signature does not stop is refused for what it says.
#[test]
fn a_signed_manifest_is_still_held_to_its_own_rules() {
    let pair = pair();
    let key = pair.pk.to_base64();
    let read = |text: &str| Manifest::verified(text.as_bytes(), &sign(&pair, text.as_bytes()), &key);
    let sha = "a".repeat(64);
    let with = |format: u32, url: &str, size: u64, sha: &str| {
        format!(
            r#"{{"format":{format},"version":"1.0.0","commit":"a","date":"b","files":{{"linux-x86_64":{{"url":"{url}","size":{size},"sha256":"{sha}"}}}}}}"#
        )
    };
    assert!(read(&with(1, "https://a/b", 5, &sha)).is_ok());
    assert!(read(&with(1, "http://127.0.0.1:80/b", 5, &sha)).is_ok());
    assert!(read(&with(1, "http://a/b", 5, &sha)).is_err(), "not https");
    assert!(read(&with(1, "http://127.0.0.1.evil.com/b", 5, &sha)).is_err(), "not this machine");
    assert!(read(&with(1, "file:///etc/passwd", 5, &sha)).is_err(), "a file");
    assert!(read(&with(1, "https://a/b", 0, &sha)).is_err(), "nothing to fetch");
    assert!(read(&with(1, "https://a/b", u64::MAX, &sha)).is_err(), "far too much to fetch");
    assert!(read(&with(1, "https://a/b", 5, "abc")).is_err(), "no sha256");
    assert!(read(&with(2, "https://a/b", 5, &sha)).unwrap_err().to_string().contains("download it"));
}

/// The reference can fail: read without its signature, a tampered manifest is a manifest.
#[test]
fn the_law_can_fail() {
    let text = r#"{"format":1,"version":"9.0.0","commit":"a","date":"b","files":{}}"#;
    let tampered = text.replace("9.0.0", "8.0.0");
    assert!(serde_json::from_str::<Manifest>(&tampered).is_ok());
    let pair = pair();
    assert!(
        Manifest::verified(tampered.as_bytes(), &sign(&pair, text.as_bytes()), &pair.pk.to_base64()).is_err()
    );
}
