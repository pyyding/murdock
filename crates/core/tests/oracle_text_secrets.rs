//! What a program said is shown without what signs in, and with the rest (`text::without_secrets`).
//!
//! Truth: made-up keys in the shapes that build tools print them in, between words of theirs.
//!
//! Prove it rejects: drop a pattern of `SECRETS`, or let `LONG` find nothing.

use murdock_core::text::without_secrets;
use proptest::prelude::*;

/// Around `§`, as Maven, Gradle, npm, Cargo, Go, NuGet, git, curl and the like say it.
const SHAPES: &[&str] = &[
    "https://§@office.example/maven2/a.jar",
    "https://anna:§@office.example/maven2/a.jar",
    "https://§:x-oauth-basic@office.example/a.git",
    "ssh://anna:§@office.example:22/a.git",
    "anna:§@proxy.office.example:3128",
    "https://office.example/a.jar?X-Amz-Signature=§",
    "https://office.example/a.jar?sig=§&se=1",
    "https://office.example/a.jar?§",
    "Authorization: Bearer §",
    "Authorization: token §",
    "authorization = \"Basic §\"",
    "'Proxy-Authorization: Basic §'",
    "bearer §",
    "password=§",
    "officePassword = '§'",
    "-Dpassword=§",
    "--password §",
    "--token=§",
    "{\"token\":\"§\"}",
    "\"client_secret\": \"§\"",
    "//registry.example/:_authToken=§",
    "_auth=§",
    "NUGET_API_KEY=§",
    "CARGO_REGISTRIES_OFFICE_TOKEN=§",
    "AWS_SECRET_ACCESS_KEY=§",
    "x-api-key: §",
];

/// How the keys of known makers begin: these are found wherever they stand.
const MAKERS: &[&str] = &[
    "ghp_",
    "gho_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "npm_",
    "pypi-",
    "ATATT",
    "ATBB",
    "AKIA",
    "AIza",
    "eyJ",
    "sk-",
];

/// What stays as it is.
const WORDS: &[&str] = &[
    "error: could not find `itoa` in the registry",
    "go: go.mod requires go >= 1.27.5 (running go 1.26.12; GOTOOLCHAIN=local)",
    "src/main.rs:4:12: unexpected token `;`, expected one of these",
    "https://registry.npmjs.org/@babel/core",
    "https://proxy.golang.org/golang.org/x/tools/@v/v0.25.0.zip: 404",
    "http://athens.office:3000/golang.org/x/text/@v/v0.21.0.zip: 404",
    "http://localhost:4873/@scope/name: not found",
    "golang.org/x/text@v0.21.0: missing go.sum entry",
    "commit 670e28d02c1f0a9be7d1c3b5a4e6f8091a2b3c4d by author: anna",
    "Could not resolve com.example:coins:1.0 for project :app",
    "org.gradle.api.internal.artifacts.ivyservice.DefaultLenientConfiguration",
    "git@office.example:acme/app.git: a basic understanding",
];

fn key() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z]{3,8}-[a-z]{4,10}",
        "[A-Za-z0-9]{14,40}",
        "[a-f0-9]{40}",
        "[A-Za-z0-9+]{18,44}={0,2}",
        "[a-z]{4}[!#$%*~.]{1,3}[a-z0-9]{6}",
    ]
}

fn words() -> impl Strategy<Value = Option<&'static str>> {
    prop::option::of(prop::sample::select(WORDS))
}

proptest! {
    #[test]
    fn no_key_is_shown(
        key in key(),
        shape in prop::sample::select(SHAPES),
        (before, after) in (words(), words()),
        by in prop::sample::select(&[" ", "\n", ": "][..]),
    ) {
        // An address ends where a question or a part begins.
        prop_assume!(!(shape.contains("://") && key.contains('#')));
        let one = shape.replace("§", &key);
        let said = before.into_iter().chain([&*one]).chain(after).collect::<Vec<_>>().join(by);
        let shown = without_secrets(&said);
        prop_assert!(!shown.contains(&key), "{said:?} is shown as {shown:?}");
        prop_assert!(before.is_none_or(|b| shown.starts_with(b)), "{said:?} is shown as {shown:?}");
    }

    #[test]
    fn the_keys_of_known_makers_are_found_anywhere(
        maker in prop::sample::select(MAKERS),
        rest in "[A-Za-z0-9]{16,40}",
        (before, after) in (words(), words()),
    ) {
        let said = format!("{} {maker}{rest} {}", before.unwrap_or("("), after.unwrap_or(")"));
        let shown = without_secrets(&said);
        prop_assert!(!shown.contains(&rest), "{said:?} is shown as {shown:?}");
        prop_assert!(after.is_none_or(|a| shown.ends_with(a)), "{said:?} is shown as {shown:?}");
    }

    #[test]
    fn a_long_word_of_no_language_is_a_key(key in "[a-z]{4}[A-Z]{4}[0-9]{4}[A-Za-z0-9]{24}") {
        let shown = without_secrets(&format!("it was not taken: {key}, says the office"));
        prop_assert_eq!(shown, "it was not taken: …, says the office");
    }
}

#[test]
fn what_is_no_key_stays() {
    for words in WORDS {
        assert_eq!(without_secrets(words), *words);
    }
}
