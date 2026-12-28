//! Law: nothing private this machine knows leaves it in a report, and what says nothing of anyone
//! stays readable.
//!
//! Source:           decided 2026-12-13: a report's home directories, tokens, remote addresses
//!                   and repository names are taken out before it is written; `docs/reports.md`,
//!                   with the names of devices and of the person since 2026-12-14
//! Domain:           lines made of harmless words with private things among them, each in the
//!                   shapes a log, a panic's message and a backtrace have them: an address with or
//!                   without a login, a path of a home, a token behind its name or by itself, a
//!                   name on its own, in a branch, in another case. The name of a device (this
//!                   machine, a paired one, a phone, one that was revoked), kept before the scrubber
//!                   was made or after, in the lines that write it, and each private word of it
//!                   alone; the person's own name. Words that say only what kind of device it is
//!                   are harmless: the list is `KINDS` in `scrub.rs`. A teammate a host's answer named
//!                   (an author, a reviewer, a member, who commented), written as their name, a word of it,
//!                   their handle, what people make of a name (`anna.berg`, `aberg`) and in a branch. The
//!                   words of a branch, a person's or a bot's, and of a bot's name are harmless. Held
//!                   apart: a folder with a space in it, whose second half is a word like any other; a
//!                   private word the machine does not know, such as a pull request's title or a
//!                   teammate no host named here; a teammate's nickname or a name without its accents; a name
//!                   of one or two plain letters; a name this machine no longer keeps; a teammate called by a
//!                   word of the log's own (`LOG_WORDS`)
//! Reference:        the private things themselves, which the test made and the scrubber is told
//!                   only the names of; the harmless words, which it made too
//! Production path:  `reports::Scrub::told`, which `Scrub::of` is with this computer's own names,
//!                   over a made-up machine folder, and of the people `people::in_answer`
//!                   finds; `Scrub::knows`, which says when to make it again;
//!                   `Scrub::clean`, which `Report::crash` and `Report::feedback` put everything
//!                   through but what the person typed
//! Prove it rejects: `the_law_can_fail` gives it a scrubber that was told no names, only whole
//!                   ones, or the ones of a moment ago

use murdock_core::config::{Config, RepoRef};
use murdock_core::remote::client::Remote;
use murdock_core::remote::grants::{Grants, Scope};
use murdock_core::remote::machine::Machine;
use murdock_core::reports::Scrub;
use proptest::prelude::*;
use std::path::Path;

/// A private thing, how it stands in the text, what else is there and must stay, and who knows it
/// by a name.
#[derive(Debug, Clone)]
struct Planted {
    secrets: Vec<String>,
    text: String,
    stays: Vec<&'static str>,
    named: Named,
}

#[derive(Debug, Clone, PartialEq)]
enum Named {
    No,
    Config(String),
    Device(Device),
    Person(String),
    Teammate(Teammate),
}

/// Who told this machine of them, and what of them was told.
#[derive(Debug, Clone, PartialEq)]
struct Teammate {
    told: Told,
    name: String,
    handle: String,
    /// Of the pull request that named them.
    branch: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Told {
    Author,
    Reviewer,
    Member,
    Commenter,
    /// No teammate: a program that opened a pull request.
    Bot,
}

/// A name this machine keeps of a device, where, and whether since the scrubber was made.
#[derive(Debug, Clone, PartialEq)]
struct Device {
    name: String,
    kept: Kept,
    since: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kept {
    Phone,
    Revoked,
    Paired,
    /// Where a paired machine is reached: its name on the network.
    Address,
    Mine,
    /// What the system calls this computer, and what else is handed over as a name.
    System,
}

/// Letters no harmless word here has in this order, so finding them again means something. Some end as a key
/// begins: `sk-`, `AKIA`, `gho_`.
fn private() -> impl Strategy<Value = String> {
    prop_oneof![9 => "[a-z]{2,6}zq[a-z]{1,5}", 1 => "[a-z]{2,4}zq(sk|akia|gho|eyj)"]
}

fn token() -> impl Strategy<Value = String> {
    prop_oneof![
        "ghp_[A-Za-z0-9]{36}",
        "github_pat_[A-Za-z0-9]{22}_[A-Za-z0-9]{59}",
        "glpat-[A-Za-z0-9_-]{20}",
        "ATATT3[A-Za-z0-9_=-]{60}",
        "eyJ[A-Za-z0-9_-]{20}\\.[A-Za-z0-9_-]{30}\\.[A-Za-z0-9_-]{20}",
        "[0-9][a-f0-9]{39}",
    ]
}

/// A name a person has, in one word.
fn called() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => private(),
        2 => private().prop_map(|s| s[..1].to_uppercase() + &s[1..]),
        1 => prop::sample::select(vec!["Zo\u{eb}zq", "\u{674e}\u{5a1c}", "O'Zqara", "O\u{2019}Zqara"])
            .prop_map(str::to_string),
    ]
}

/// What a name of a device is made of. A host name has no apostrophe, so its `annas` is Anna.
const DEVICES: &[&str] = &[
    "{0}'s iPhone",
    "{0}\u{2019}s iPhone",
    "{0}\u{2019}s MacBook Pro",
    "{0} {1}'s MacBook Air",
    "{0} and {1}\u{2019}s iPad",
    "MacBook Pro {0}",
    "{0} iPhone 15",
    "{0}s-mbp.local",
    "{0}s-MacBook-Pro",
    "{0}-laptop",
    "{0}",
    "{0} {1} {2}",
];

/// The lines of `remote/server.rs`, `client.rs`, `usage.rs` and `contract/mod.rs` with a device's name in
/// them, as they write them, and what of each has to be readable.
const WRITTEN: &[(&str, &[&str])] = &[
    ("INFO murdock::remote: GET /v1/usage by {} (a1b2c3d4) ms=41", &["GET", "by", "(a1b2c3d4)", "ms=41"]),
    ("paired {} as a1b2c3d4 (Act)", &["paired", "as", "a1b2c3d4", "(Act)"]),
    ("{} may not run deploy", &["may not run deploy"]),
    ("run deploy for {} (a1b2c3d4)", &["run deploy for", "(a1b2c3d4)"]),
    ("review:7: m2 has it, says {}", &["review:7: m2 has it, says"]),
    ("review:7: {} has no say: unavailable (timeout)", &["review:7:", "has no say: unavailable (timeout)"]),
    ("refused (426): {} runs 0.2.0, which is too old", &["(426):", "runs 0.2.0, which is too old"]),
    ("is too old for {}, which runs 0.2.0", &["is too old for", ", which runs 0.2.0"]),
    ("keeping {}'s usage: no space", &["keeping", "usage: no space"]),
    ("lookup {}: not known", &["lookup", ": not known"]),
    ("{}", &[]),
];

fn of_a_device() -> impl Strategy<Value = Planted> {
    let kept = prop::sample::select(vec![
        Kept::Phone,
        Kept::Revoked,
        Kept::Paired,
        Kept::Address,
        Kept::Mine,
        Kept::System,
    ]);
    (
        [called(), called(), called()],
        prop::sample::select(DEVICES),
        prop::sample::select(WRITTEN),
        (kept, any::<bool>()),
        // As it is kept, or one word of it.
        prop::option::weighted(0.4, (0..3usize, any::<bool>())),
        0..4u8,
    )
        .prop_map(|(who, shape, (line, stays), (kept, since), word, case)| {
            // Only a name on the network can be an address.
            let shape = if kept == Kept::Address { "{0}s-mbp.local" } else { shape };
            let who = match kept {
                Kept::Address => who.map(|w| w.chars().filter(char::is_ascii_alphabetic).collect()),
                _ => who,
            };
            let secrets: Vec<String> = (0..3)
                .filter(|i| shape.contains(&format!("{{{i}}}")))
                .map(|i| who[i].clone())
                .filter(|s: &String| !s.is_empty())
                .collect();
            let name = shape.replace("{0}", &who[0]).replace("{1}", &who[1]).replace("{2}", &who[2]);
            let written = match word {
                Some((i, owns)) if !secrets.is_empty() => {
                    format!("{}{}", secrets[i % secrets.len()], if owns { "\u{2019}s" } else { "" })
                }
                _ => name.clone(),
            };
            let written = match case {
                0 => written.to_uppercase(),
                1 => written.to_lowercase(),
                // As another keyboard has it.
                2 => written.replace('\u{2019}', "'"),
                _ => written,
            };
            Planted {
                text: line.replace("{}", &written),
                secrets,
                stays: stays.to_vec(),
                named: Named::Device(Device { name, kept, since }),
            }
        })
}

/// What git commits as: two words, in what `git/copy.rs` has the log write, and by itself.
fn of_the_person() -> impl Strategy<Value = Planted> {
    let lines: Vec<(&str, &[&str])> = vec![
        ("git config user.name {0} {1} ms=41 ok=true", &["git config user.name", "ms=41 ok=true"]),
        ("git config user.name {0} {1} (slow) ms=41", &["git config user.name", "(slow) ms=41"]),
        ("by {0} {1}, 2 files", &["by", ", 2 files"]),
        ("by {1}", &["by"]),
        ("{0}", &[]),
    ];
    ([called(), called()], prop::sample::select(lines), any::<bool>()).prop_map(
        |(who, (line, stays), global)| Planted {
            text: line.replace("{0}", &who[0]).replace("{1}", &who[1]),
            stays: stays.to_vec(),
            // One set for a single repository is only known by what stands before it.
            named: match line.contains("user.name") && !global {
                true => Named::No,
                false => Named::Person(who.join(" ")),
            },
            secrets: who.to_vec(),
        },
    )
}

/// Lines that name a teammate or a branch, as the app and git write them.
const OF_A_TEAMMATE: &[(&str, &[&str])] = &[
    ("INFO murdock::ui: asking {}", &["INFO murdock::ui: asking"]),
    ("add reviewer {} on #7", &["add reviewer", "on #7"]),
    ("{} cannot review this pull request", &["cannot review this pull request"]),
    ("#12: {}'s approval was dropped", &["#12:", "approval was dropped"]),
    ("{}", &[]),
];
const OF_A_BRANCH: &[(&str, &[&str])] = &[
    ("git push origin {} ms=41 ok=true", &["git push origin", "ms=41 ok=true"]),
    ("git rev-parse refs/heads/{}^{commit}", &["git rev-parse refs/heads/"]),
    ("{} not deleted after its merge: 422", &["not deleted after its merge: 422"]),
    ("fatal: couldn't find remote ref {}", &["fatal: couldn't find remote ref"]),
];

fn of_a_teammate() -> impl Strategy<Value = Planted> {
    use Told::*;
    let told = prop::sample::select(vec![Author, Reviewer, Member, Commenter]);
    let shape = prop::sample::select(vec!["{}/fix-login", "users/{}/fix", "feature/{}/KAN-2", "{}/a/b"]);
    let lines = (prop::sample::select(OF_A_TEAMMATE), prop::sample::select(OF_A_BRANCH), any::<bool>());
    ((called(), private()), private(), told, shape, lines, 0..8usize, any::<bool>()).prop_map(
        |((first, last), handle, told, shape, (line, branch_line, in_branch), form, upper)| {
            // What each way of hearing of somebody lets the machine know them by.
            let of_the_name = vec![
                (format!("{first} {last}"), vec![first.clone(), last.clone()]),
                (first.clone(), vec![first.clone()]),
                (last.clone(), vec![last.clone()]),
                (format!("{first}.{last}"), vec![first.clone(), last.clone()]),
                (format!("{first}{last}"), vec![first.clone(), last.clone()]),
                (format!("{}{last}", first.chars().next().unwrap()), vec![last.clone()]),
            ];
            let of_the_handle = vec![(handle.clone(), vec![handle.clone()])];
            let known = match told {
                Author | Commenter => of_the_name,
                Reviewer | Member | Bot => [of_the_name, of_the_handle].concat(),
            };
            let (written, secrets) = known[form % known.len()].clone();
            let written = if upper { written.to_uppercase() } else { written };
            let (line, stays) = if in_branch { branch_line } else { line };
            let written = if in_branch { shape.replace("{}", &written).replace(' ', "-") } else { written };
            Planted {
                text: line.replace("{}", &written),
                stays: stays.to_vec(),
                secrets,
                named: Named::Teammate(Teammate {
                    told,
                    name: format!("{first} {last}"),
                    branch: "fix".into(),
                    handle,
                }),
            }
        },
    )
}

/// Pull requests whose branches and bots are called by everyday words, and a line of the log with those.
fn of_everyday_words() -> impl Strategy<Value = Planted> {
    const WORDS: &[&str] = &[
        "npm",
        "yarn",
        "cargo",
        "lodash",
        "actions",
        "docker",
        "release",
        "feature",
        "run",
        "ready",
        "login",
        "file",
        "hotfix",
        "dependabot",
        "renovate",
        "session",
        "page",
        "cache",
        "not",
    ];
    let word = || prop::sample::select(WORDS);
    let shape =
        prop::sample::select(vec!["{0}/{1}_and_{2}/x-1.2", "{0}-{1}/{2}", "users/{0}/{1}", "{0}/{1}/{2}"]);
    let bot = prop::option::of(prop::sample::select(vec!["{0}-{1}[bot]", "{2} Bot", "project_1_bot_{0}"]));
    ([word(), word(), word()], shape, bot, private()).prop_map(|(w, shape, bot, person)| {
        let fill = |t: &str| t.replace("{0}", w[0]).replace("{1}", w[1]).replace("{2}", w[2]);
        let (told, name) = bot.map_or((Told::Author, person), |bot| (Told::Bot, fill(bot)));
        Planted {
            text: format!("{} {} and {} ran", w[0], w[1], w[2]),
            secrets: vec![],
            stays: vec![w[0], w[1], "and", w[2], "ran"],
            named: Named::Teammate(Teammate { told, handle: name.clone(), name, branch: fill(shape) }),
        }
    })
}

/// What is known of the teammates in `text`, found where the app finds it.
fn teammates(text: &Text) -> Vec<String> {
    use murdock_core::forge::{Comment, Member, PullRequest, Reviewer};
    use murdock_core::people::in_answer;
    let pr = |author: &str, branch: &str, reviewers: Vec<Reviewer>| -> PullRequest {
        let reviewers = serde_json::to_value(reviewers).unwrap();
        serde_json::from_value(serde_json::json!({
            "id": 7, "title": "t", "description": "", "state": "Open", "author": author, "author_is_me": false,
            "source_branch": branch, "source_commit": null, "destination_branch": "main", "comment_count": 0,
            "approvals": 0, "reviewer_is_me": false, "reviewers": reviewers, "created_on": "", "updated_on": "",
            "url": null,
        }))
        .unwrap()
    };
    let one = |t: &Teammate| match t.told {
        Told::Author | Told::Bot => in_answer(&pr(&t.name, &t.branch, vec![])),
        Told::Reviewer => {
            let reviewer =
                serde_json::json!({"id": t.handle, "name": t.name, "approved": false, "is_me": false});
            in_answer(&vec![pr("", &t.branch, vec![serde_json::from_value(reviewer).unwrap()])])
        }
        Told::Member => in_answer(&vec![Member {
            id: "42".into(),
            name: t.name.clone(),
            avatar: None,
            handle: t.handle.clone(),
        }]),
        Told::Commenter => {
            let comment = serde_json::json!({"id": 1, "author": t.name, "author_is_me": false, "body": "",
                "created_on": "", "parent": null, "deleted": false, "inline": null});
            in_answer(&serde_json::from_value::<Comment>(comment).unwrap())
        }
    };
    named(text)
        .filter_map(|n| if let Named::Teammate(t) = n { Some(one(t)) } else { None })
        .flatten()
        .collect()
}

/// A secret in one of `lines`, where each has `{}`.
fn written_in(
    secret: impl Strategy<Value = String>,
    lines: &'static [&str],
) -> impl Strategy<Value = Planted> {
    (secret, prop::sample::select(lines)).prop_map(|(s, t)| Planted {
        text: t.replace("{}", &s),
        secrets: vec![s],
        stays: vec![],
        named: Named::No,
    })
}

// stack: boxed; nested unions unboxed put half a megabyte of debug frames on the stack.
fn planted() -> BoxedStrategy<Planted> {
    let quote = prop::sample::select(vec![("", ""), ("\"", "\""), ("'", "'"), ("(", ")"), ("`", "`")]);
    let shapes = prop_oneof![
        written_in(
            private(),
            &[
                "https://host.example/{}/x",
                "https://me:pw@{}.example/a",
                "git@{}.example:team/x.git",
                "ssh://git@host/{}",
                "GET https://api.example/repos/{}/pulls?page=2"
            ]
        ),
        written_in(
            private(),
            &[
                "/home/{}/code/a.rs",
                "/Users/{}/Library/x",
                "~/{}/notes",
                "path=/home/{}",
                "at /var/home/{}/src/lib.rs:12:5",
                "/srv/{}",
                "{}@mail.example"
            ]
        ),
        written_in(
            token(),
            &[
                "{}",
                "Authorization: Bearer {}",
                "token={}",
                "\"token\": \"{}\"",
                "password: {}",
                "x-api-key={}",
                "basic {}"
            ]
        ),
        // Short enough to pass for a word, and only what stands before it says what it is.
        written_in(
            "[a-z]{3}zq[0-9]{2}",
            &[
                "bearer {}",
                "access_token={}",
                "password: {}",
                "secret = {}",
                "Authorization: Bearer {}",
                "DB_PASSWORD={}",
                "--token {}",
                "Authorization: Basic {}",
                "\"authorization\": \"token {}\"",
                "token: Some(\"{}\")",
                "password: \"{}\"",
            ]
        ),
        (
            private(),
            prop::sample::select(vec![
                "{}",
                "repo={}",
                "team/{}",
                "{}/main",
                "fix-{}-nowhere",
                "{}.git",
                "src/{}/a.rs",
                "UPPER:{}"
            ])
        )
            .prop_map(|(s, t)| {
                let as_written = if t.starts_with("UPPER") { s.to_uppercase() } else { s.clone() };
                Planted {
                    text: t.replace("{}", &as_written),
                    secrets: vec![s.clone()],
                    stays: vec![],
                    named: Named::Config(s),
                }
            }),
    ];
    let shapes = prop_oneof![
        3 => shapes.boxed(),
        2 => of_a_device().boxed(),
        1 => of_the_person().boxed(),
        2 => of_a_teammate().boxed(),
        1 => of_everyday_words().boxed(),
    ];
    (shapes, quote).prop_map(|(p, (a, b))| Planted { text: format!("{a}{}{b}", p.text), ..p }).boxed()
}

/// What a report is for. None of these may go, wherever it stands.
const HARMLESS: &[&str] = &[
    "panicked",
    "at",
    "index",
    "out",
    "of",
    "bounds:",
    "the",
    "len",
    "is",
    "3",
    "murdock::git:",
    "ms=41",
    "ok=true",
    "status=404",
    "crates/desktop/src/app/mod.rs:1165:9",
    "/murdock/crates/core/src/git/mod.rs:88:1",
    "/rustc/abc/library/std/src/panicking.rs:697:5",
    "core::option::unwrap_failed",
    "2026-12-14",
    "10:22:31.004",
    "WARN",
    "a/b",
    "0x7f3a",
    "HEAD~2",
    "x=y",
    // Between words of their own, so that none completes a device's name beside it.
    "an iPhone too",
    "one MacBook Pro more",
    "a laptop lid",
    "this machine",
    "std::net::tcp",
];

fn line() -> impl Strategy<Value = Vec<(String, Option<Planted>)>> {
    let word = prop::sample::select(HARMLESS).prop_map(|w| (w.to_string(), None));
    prop::collection::vec(
        prop_oneof![3 => word, 2 => planted().prop_map(|p| (p.text.clone(), Some(p)))],
        1..12,
    )
}

fn text() -> impl Strategy<Value = Vec<Vec<(String, Option<Planted>)>>> {
    prop::collection::vec(line(), 1..5)
}

type Text = [Vec<(String, Option<Planted>)>];

/// What came through that should not have, or did not and should have.
fn broken(text: &Text, scrub: &Scrub) -> Option<String> {
    let lines: Vec<String> =
        text.iter().map(|l| l.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(" ")).collect();
    let out = scrub.clean(&lines.join("\n"));
    let plain = |s: &str| s.to_lowercase().replace('\u{2019}', "'");
    let low = plain(&out);
    for p in text.iter().flatten().filter_map(|(_, p)| p.as_ref()) {
        if let Some(s) = p.secrets.iter().find(|s| low.contains(&plain(s))) {
            return Some(format!("{s} came through: {out}"));
        }
    }
    if out.lines().count() != lines.len() {
        return Some(format!("the lines moved: {out}"));
    }
    for (line, out) in text.iter().zip(out.lines()) {
        let mut rest = out;
        for (word, p) in line {
            let stay = match p {
                None => vec![word.as_str()],
                Some(p) => p.stays.clone(),
            };
            for word in stay {
                match rest.split_once(word) {
                    Some((_, after)) => rest = after,
                    None => return Some(format!("{word} was lost: {out}")),
                }
            }
        }
    }
    None
}

fn named(text: &Text) -> impl Iterator<Item = &Named> {
    text.iter().flatten().filter_map(|(_, p)| Some(&p.as_ref()?.named))
}

fn favourite(repo: &str) -> RepoRef {
    toml::from_str(&format!("provider = \"github\"\nworkspace = \"c\"\nrepo = \"{repo}\"")).unwrap()
}

/// A config with each name, and each with more after it, which the text has not.
fn config(text: &Text) -> Config {
    let names = named(text).filter_map(|n| match n {
        Named::Config(s) => Some([s.clone(), format!("{s}-no"), format!("{s}-now")]),
        _ => None,
    });
    let mut config = Config::default();
    config.ui.favourites = names.flatten().map(|repo| favourite(&repo)).collect();
    config
}

/// The devices of `text` kept before the scrubber was made or `since`, put in `dir` by what the app
/// puts them there with. A paired machine's token would go to the keyring, so that file is written.
fn keep(dir: &Path, text: &Text, since: bool) {
    let mut paired = Vec::new();
    for d in named(text).filter_map(|n| match n {
        Named::Device(d) if since || !d.since => Some(d),
        _ => None,
    }) {
        match d.kept {
            Kept::Phone | Kept::Revoked if d.since == since => {
                let grants = Grants::at(dir);
                let code = grants.issue_code(Scope::Act, 600, 1).unwrap();
                let (_, grant) = grants.redeem(&code, &d.name, 2).unwrap();
                if d.kept == Kept::Revoked {
                    grants.revoke(&grant.id, 3).unwrap();
                }
            }
            Kept::Phone | Kept::Revoked | Kept::System => {}
            Kept::Mine => {
                Machine::rename(dir, &d.name).unwrap();
            }
            Kept::Paired | Kept::Address => {
                let there = d.kept == Kept::Address;
                let (name, url) = match there {
                    true => ("studio".into(), format!("http://{}:7457", d.name)),
                    false => (d.name.clone(), "http://127.0.0.1:1".into()),
                };
                let id = format!("m{}", paired.len());
                paired.push(Remote { id, name, url, token: String::new(), scope: Scope::Read });
            }
        }
    }
    if !paired.is_empty() {
        std::fs::write(dir.join("remotes.json"), serde_json::to_string(&paired).unwrap()).unwrap();
    }
}

/// This machine has one name: where a text has more, the last is kept and the others are the system's.
fn one_name_each(mut text: Vec<Vec<(String, Option<Planted>)>>) -> Vec<Vec<(String, Option<Planted>)>> {
    let mut mine = false;
    for (_, p) in text.iter_mut().flatten().rev() {
        if let Some(Planted { named: Named::Device(d), .. }) = p
            && d.kept == Kept::Mine
            && std::mem::replace(&mut mine, true)
        {
            d.kept = Kept::System;
        }
    }
    text
}

fn told(dir: &Path, text: &Text) -> Scrub {
    let system = named(text).filter_map(|n| match n {
        Named::Device(d) if d.kept == Kept::System => Some(d.name.clone()),
        _ => None,
    });
    let person = named(text).filter_map(|n| match n {
        Named::Person(s) => Some(s.clone()),
        _ => None,
    });
    Scrub::told(&config(text), dir, system, person).and_people(teammates(text))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: if std::env::var("PROPTEST_CASES").is_ok() { ProptestConfig::default().cases } else { 2048 }, ..ProptestConfig::default() })]

    #[test]
    fn nothing_private_leaves_and_the_rest_stays(text in text().prop_map(one_name_each)) {
        let dir = tempfile::tempdir().unwrap();
        Machine::load_or_create(dir.path(), Some("studio")).unwrap();
        keep(dir.path(), &text, false);
        let mut scrub = told(dir.path(), &text);
        prop_assert!(scrub.knows(dir.path()));
        keep(dir.path(), &text, true);
        if !scrub.knows(dir.path()) {
            scrub = told(dir.path(), &text);
        }
        prop_assert_eq!(broken(&text, &scrub), None);
    }
}

/// Every place a config has a private name in.
#[test]
fn every_name_the_config_has_is_known() {
    let mut config: Config = toml::from_str(
        r#"
        [[connections]]
        provider = "github"
        email = "person.zqb@mail.example"
        host = "git.zqc.example"
        [[connections]]
        name = "work-zqd"
        provider = "bitbucket"
        token = "tok-zqe"
        email = "person.zqf@mail.example"
        workspaces = ["space-zqg"]
        tracker = { provider = "jira", site = "zqh.atlassian.net", token = "tok-zqi" }
        [[repos]]
        provider = "gitlab"
        workspace = "group-zqj/sub-zqk"
        repo = "repo-zql"
        path = "/home/a/dir-zqm"
        [[ui.favourites]]
        workspace = "fav-zqn"
        repo = "fav-zqo"
        "#,
    )
    .unwrap();
    config.env_tokens.insert(murdock_core::forge::ProviderKind::GitHub, "tok-zqa".into());
    let said = "tok-zqa person.zqb git.zqc.example work-zqd tok-zqe person.zqf space-zqg zqh.atlassian.net tok-zqi group-zqj sub-zqk repo-zql dir-zqm fav-zqn fav-zqo";
    let dir = tempfile::tempdir().unwrap();
    let scrub = Scrub::told(&config, dir.path(), [], []);
    let out = scrub.clean(said);
    assert!(!out.contains("zq"), "{out}");
    assert_eq!(scrub.clean("gitlab said no to murdock"), "gitlab said no to murdock");
}

/// Names that are there and cannot be read are names nobody can look for.
#[test]
fn a_file_of_names_that_cannot_be_read_lets_nothing_through() {
    for file in ["machine.json", "remotes.json", "grants.json"] {
        let dir = tempfile::tempdir().unwrap();
        let of = || Scrub::told(&Config::default(), dir.path(), [], []);
        let before = of();
        assert_eq!(before.clean("a line"), "a line");
        std::fs::write(dir.path().join(file), "{").unwrap();
        assert!(!before.knows(dir.path()), "{file}");
        assert_eq!(of().clean("a line"), "<withheld>", "{file}");
        let shut = of();
        assert!(shut.knows(dir.path()), "{file}");
        std::fs::remove_file(dir.path().join(file)).unwrap();
        assert!(!shut.knows(dir.path()), "{file}");
    }
}

/// What overlaps goes as one, whatever kinds it is of and whichever begins first.
#[test]
fn what_overlaps_goes_as_one() {
    let dir = tempfile::tempdir().unwrap();
    let scrub = |names: &[&str], people: &[&str]| {
        let mut config = Config::default();
        config.ui.favourites = names.iter().map(|repo| favourite(repo)).collect();
        Scrub::told(&config, dir.path(), [], []).and_people(people.iter().map(|p| p.to_string()))
    };
    for (names, people, text, out) in [
        // Law, 2026-12-19: only the key went, and `AAZQAAAZQ` stood.
        (
            &[][..],
            &["aazqa aazqakia"][..],
            "git push origin AAZQAAAZQAKIA/fix-login ms=41",
            "git push origin <secret> ms=41",
        ),
        (&["mizqsk"], &[], "fix-mizqsk-nowhere is gone", "fix-<secret> is gone"),
        (&["abzq-cd", "cd-efzq"], &[], "at abzq-cd-efzq now", "at <name> now"),
        (&[], &["ann-bozq", "bozq-cyd"], "by ann-bozq-cyd now", "by <name> now"),
        (&[], &[], "in /srv/abAKIAabcdef%zq/x now", "in <path> now"),
        (&[], &[], "a my_access_token=abzq1234567 b", "a my_access_token=<secret> b"),
        (&["abzq"], &[], "token=abzq, abzq/main", "token=<secret>, <name>/main"),
    ] {
        assert_eq!(scrub(names, people).clean(text), out, "{text}");
    }
}

/// `Mac’s` names someone where `Mac` does not, and nobody is left with an `’s`.
#[test]
fn whose_it_is_is_a_name_however_it_is_typed() {
    let dir = tempfile::tempdir().unwrap();
    for kept in ["Mac's iPhone", "Mac\u{2019}s iPhone"] {
        let scrub = Scrub::told(&Config::default(), dir.path(), [kept.to_string()], []);
        for said in ["Mac", "macs", "Mac's", "Mac\u{2019}s"] {
            assert_eq!(scrub.clean(&format!("by {said} iPad")), "by <name> iPad", "{kept}: {said}");
        }
        assert_eq!(scrub.clean(&format!("by {kept} (a1)")), "by <name> (a1)");
    }
    let scrub = Scrub::told(&Config::default(), dir.path(), ["MacBook Pro".into(), "iPhone 15".into()], []);
    assert_eq!(scrub.clean("by MacBook Pro, iPhone 15"), "by MacBook Pro, iPhone 15");
}

#[test]
fn the_law_can_fail() {
    let one = |text: &str, secret: &str, named: Named| {
        let p = Planted { secrets: vec![secret.into()], text: text.into(), stays: vec![], named };
        vec![vec![(p.text.clone(), Some(p))]]
    };
    let text = one("repo=abzqc", "abzqc", Named::Config("abzqc".into()));
    assert!(broken(&text, &Scrub::default()).is_some());
    assert!(broken(&text, &Scrub::new(["abzqc"])).is_none());
    // And one that takes everything.
    let text = vec![vec![("panicked".to_string(), None)]];
    assert!(broken(&text, &Scrub::new(["panicked"])).is_some());

    // One that knows a device by its whole name alone, and one that was made before it was paired.
    let name = "Abzqc\u{2019}s iPhone";
    let phone = Named::Device(Device { name: name.into(), kept: Kept::Phone, since: true });
    let text = one("by abzqc", "abzqc", phone);
    assert!(broken(&text, &Scrub::new([name])).is_some());
    let dir = tempfile::tempdir().unwrap();
    let before = told(dir.path(), &text);
    keep(dir.path(), &text, true);
    assert!(broken(&text, &before).is_some());
    assert!(broken(&text, &told(dir.path(), &text)).is_none());

    // One that was told nobody else's name.
    let berta =
        Teammate { told: Told::Author, name: "Berzqta Ek".into(), handle: "b".into(), branch: "b".into() };
    let text = one("git push origin berzqta/fix", "berzqta", Named::Teammate(berta));
    assert!(broken(&text, &Scrub::told(&Config::default(), dir.path(), [], [])).is_some());
    assert!(broken(&text, &told(dir.path(), &text)).is_none());
}

/// A team of thousands is known by all its names, and costs a log no more than one does.
#[test]
fn a_team_of_thousands_fits() {
    let dir = tempfile::tempdir().unwrap();
    let team = (0..4000).map(|i| format!("First{i:04x}zq Last{i:04x}zq"));
    let scrub = Scrub::told(&Config::default(), dir.path(), [], []).and_people(team);
    let log = "INFO murdock::ui: asking First0f00zq to look at last0001zq/fix\n".repeat(1000);
    let out = scrub.clean(&log);
    assert_eq!(out.lines().next(), Some("INFO murdock::ui: asking <name> to look at <name>/fix"));
}
