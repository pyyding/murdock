use std::collections::BTreeSet;
use std::sync::RwLock;
use std::time::Duration;

use crate::forge::ErrorKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Error,
    Warning,
    Info,
    Success,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub title: String,
    pub detail: Option<String>,
}

const TITLE_MAX: usize = 64;

/// Before what git said itself, in an error that has already said it in plain words.
pub const GIT_SAID: &str = ". Git said: ";

/// What git said in the errors a message is made of, to stand at its end: what the message says after an error is
/// for a person, and [`plain`] cuts all that git said.
#[derive(Default)]
pub struct GitSaid(Vec<String>);

impl GitSaid {
    /// The error in plain words.
    pub fn plain(&mut self, e: &anyhow::Error) -> String {
        let whole = format!("{e:#}");
        let told = plain(&whole).trim_end_matches('.').to_string();
        if told != whole.trim_end_matches('.') {
            self.0.push(whole);
        }
        told
    }

    pub fn after(self, text: String) -> String {
        if self.0.is_empty() { text } else { format!("{text}{GIT_SAID}{}", self.0.join("\n")) }
    }
}

/// Two messages in one, each on its line, with what git said in either at the end.
pub fn joined(first: &str, then: &str) -> String {
    let (a, b) = (first.split_once(GIT_SAID), then.split_once(GIT_SAID));
    let git = a.iter().chain(&b).map(|(_, git)| git.to_string()).collect();
    GitSaid(git).after(format!("{}\n{}", a.map_or(first, |a| a.0), b.map_or(then, |b| b.0)))
}

/// `text` with no raw git in it, for a toast or a card. The whole of it is in History and in what a copy takes.
pub fn plain(text: &str) -> std::borrow::Cow<'_, str> {
    if let Some((said, _)) = text.split_once(GIT_SAID) {
        return said.into();
    }
    if let Some((doing, says)) = host_said(text) {
        return format!("{doing}{says}").into();
    }
    let ran = |at: usize| {
        let named = at == 0 || text[..at].ends_with([' ', '(', '\n']);
        let sub = text[at + 4..].chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '-');
        named && sub && text[at..].lines().next().is_some_and(|line| line.contains(" failed: "))
    };
    let Some(at) = text.match_indices("git ").map(|(at, _)| at).find(|at| ran(*at)) else {
        return text.into();
    };
    // On a line of its own, it is under what says it already.
    if let Some(told) = text[..at].strip_suffix('\n') {
        return told.trim_end().into();
    }
    let said = text[at..].split_once(" failed: ").map_or("", |(_, said)| said);
    // What it was doing for itself is nothing to a person.
    let doing = text[..at].trim_end_matches("asking origin where its branches are: ");
    format!("{doing}{}", in_words(said)).into()
}

/// What was being done, and what the host said no with in its own words: without its code and the address that was asked.
/// The merge of one is not named again, as all that says this names it.
pub fn host_said(text: &str) -> Option<(&str, &str)> {
    let text = text.split_once(GIT_SAID).map_or(text, |(said, _)| said);
    let (at, says) = ["Bitbucket ", "github ", "gitlab ", "Jira "].iter().find_map(|host| {
        let at = text
            .match_indices(host)
            .map(|(at, _)| at)
            .find(|at| text[..*at].is_empty() || text[..*at].ends_with([' ', '\n']))?;
        let rest = &text[at + host.len()..];
        let code =
            rest.get(..3).filter(|code| code.starts_with('4') && code.bytes().all(|b| b.is_ascii_digit()))?;
        let rest = &rest[code.len()..];
        let says = match rest.strip_prefix(": ") {
            Some(says) => says,
            None => {
                rest.strip_prefix(" (")?
                    .split_once(") on ")?
                    .1
                    .split_once(": ")
                    .filter(|(url, _)| !url.contains(' '))?
                    .1
            }
        };
        // A body that holds no sentence, or only the name of the code, says less than the code.
        let bare = says.trim_start_matches(code).trim().trim_end_matches('.');
        let bare = ["", "Forbidden", "Unauthorized", "Not Found", "Bad Request", "Conflict"].contains(&bare);
        (!bare && !says.starts_with(['{', '<'])).then_some((at, says))
    })?;
    let doing = &text[..at];
    let merges = doing.rfind("merging #").filter(|at| doing[*at..].contains(" → "));
    Some((&doing[..merges.unwrap_or(at)], says))
}

/// The same as a sentence of its own.
pub fn plain_sentence(text: &str) -> String {
    capitalised(&plain(text))
}

/// What git said, in a few words.
fn in_words(said: &str) -> String {
    let says = |any: &[&str]| any.iter().any(|s| said.contains(s));
    if says(&["Permission denied (", "Authentication failed", "could not read Username"]) {
        return "origin did not take the key or the password".into();
    }
    if says(&REFUSED) {
        return "origin does not let you in, or has no such repository".into();
    }
    if origin_away(said) {
        return "origin does not answer".into();
    }
    if says(&["stale info", "[rejected]", "fetch first"]) {
        return "it has moved on origin since".into();
    }
    if says(&["cannot lock ref"]) && says(&["but expected"]) {
        return "a branch here moved in the meantime. Try again".into();
    }
    let line = said.lines().find_map(|l| l.strip_prefix("fatal: ").or(l.strip_prefix("error: ")));
    match line.or(said.lines().next()).filter(|l| !l.is_empty()) {
        Some(line) => format!("git could not do it: {}", crate::text::truncate(line, 120)),
        None => "git could not do it".into(),
    }
}

/// An answer of origin's, though git ends it with the words it has for none.
const REFUSED: [&str; 6] = [
    "error: 401",
    "error: 403",
    "error: 404",
    "Repository not found",
    "could not be found",
    "Permission to ",
];

/// Whether git got no answer from the repository it pushes to and fetches from.
pub fn origin_away(text: &str) -> bool {
    const SAID: [&str; 6] = [
        "origin does not answer",
        "Could not read from remote repository",
        "does not appear to be a git repository",
        "unable to access",
        "Connection timed out",
        "Connection refused",
    ];
    let refused = text.contains("Permission denied (") || REFUSED.iter().any(|s| text.contains(s));
    unreachable(text) || !refused && SAID.iter().any(|s| text.contains(s))
}

pub fn split(text: &str) -> Said {
    // What was done is the title, however much that is, and under it the host has the first word.
    if let Some((doing, says)) = host_said(text.trim())
        && let doing = doing.trim_end_matches([':', ' '])
        && !doing.is_empty()
        && doing.len() <= TITLE_MAX
        && !doing.contains('\n')
    {
        return Said { title: capitalised(doing), detail: Some(capitalised(says)) };
    }
    let text = plain(text.trim());
    let text = text.trim();
    let first = text.lines().next().unwrap_or_default();
    let at = first
        .find(" failed: ")
        .map(|i| (i + " failed".len(), i + " failed: ".len()))
        .or_else(|| first.find(": ").filter(|&i| i <= TITLE_MAX).map(|i| (i, i + 2)));
    // The first sentence is a title of its own.
    let ends = first.find(". ").filter(|&i| i <= TITLE_MAX && at.is_none_or(|(end, _)| i < end));
    let at = ends.map(|i| (i, i + 2)).or(at);
    // One word before a colon is a name: `main: deleted`.
    let named = at.is_some_and(|(end, _)| !first[..end].contains(' ') && !WORDS.contains(&&first[..end]));
    let (title, detail) = match at {
        Some((end, rest)) => (&first[..end], Some(&text[rest..])),
        None => (first, (first.len() < text.len()).then(|| text[first.len()..].trim())),
    };
    Said {
        title: if named { title.into() } else { capitalised(title.trim()) },
        detail: detail.map(str::trim).filter(|d| !d.is_empty()).map(capitalised),
    }
}

pub fn kind_line(kind: ErrorKind) -> Option<&'static str> {
    match kind {
        ErrorKind::Auth => Some("The host rejected the token"),
        ErrorKind::Scope => Some("The token lacks a permission this needs"),
        ErrorKind::Network => Some("No connection to the host"),
        ErrorKind::Timeout => Some("The host did not answer in time"),
        ErrorKind::NotFound | ErrorKind::Limited | ErrorKind::Host | ErrorKind::Other => None,
    }
}

pub fn unreachable(text: &str) -> bool {
    const SAID: [&str; 7] = [
        "could not reach ",
        "no answer from ",
        "Could not resolve host",
        "Could not resolve hostname",
        "Network is unreachable",
        "Temporary failure in name resolution",
        "nodename nor servname provided",
    ];
    SAID.iter().any(|s| text.contains(s))
}

/// How long what was done can be taken back where it was said.
pub const TAKES_BACK: Duration = Duration::from_secs(5);

/// What the button of a toast is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    None,
    /// It went right, and the button takes it back or tells more of it.
    TakesBack,
    /// It is a question, or the way on from what went wrong.
    WayOn,
}

/// How long it stays by itself. None: what went wrong, or asks, waits to be dismissed.
pub fn lifetime(tone: Tone, button: Button) -> Option<Duration> {
    match (tone, button) {
        (Tone::Error, _) | (_, Button::WayOn) => None,
        (Tone::Warning, Button::TakesBack) => Some(Duration::from_secs(8)),
        (Tone::Info | Tone::Success, Button::TakesBack) => Some(TAKES_BACK),
        (Tone::Warning, Button::None) => Some(Duration::from_secs(5)),
        (Tone::Info | Tone::Success, Button::None) => Some(Duration::from_secs(3)),
    }
}

/// What stands before a colon and names nothing.
const WORDS: [&str; 4] = ["stopped", "error", "fatal", "warning"];
/// The branches that read as a plain word, of every repository read since the start.
static BRANCHES: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());

fn reads_as_a_word(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_lowercase() || c == '\'')
}

/// Keeps `names` as they are spelled in every message from here on, also once the branches are gone.
pub fn knows_branches<'a>(names: impl IntoIterator<Item = &'a str>) {
    let words = names.into_iter().filter(|n| reads_as_a_word(n));
    let known = BRANCHES.read().unwrap_or_else(|e| e.into_inner());
    let new: Vec<String> = words.filter(|n| !known.contains(*n)).map(str::to_string).collect();
    drop(known);
    if !new.is_empty() {
        BRANCHES.write().unwrap_or_else(|e| e.into_inner()).extend(new);
    }
}

/// With a capital, unless it starts with a name, which stays as it is spelled: `pay-412`, `origin:`, or a branch
/// that git has read.
pub fn capitalised(s: &str) -> String {
    let word = s.split_whitespace().next().unwrap_or_default();
    let word = word.strip_suffix(':').filter(|w| WORDS.contains(w)).unwrap_or(word);
    let bare = word.trim_end_matches([',', ';', '.']);
    let named = bare.trim_end_matches(':');
    let named = named.strip_suffix("'s").unwrap_or(named);
    let branch = BRANCHES.read().unwrap_or_else(|e| e.into_inner()).contains(named);
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if reads_as_a_word(bare) && !branch => c.to_uppercase().chain(chars).collect(),
        _ => s.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_that_moved_as_it_was_written_is_not_told_in_gits_words() {
        let said = "git update-ref --stdin failed: fatal: commit: cannot lock ref 'refs/heads/beta': is at 7bcffc7 but \
                    expected 53e2f68";
        assert_eq!(plain(said), "a branch here moved in the meantime. Try again");
    }

    /// Whichever host, whatever it was asked for and whatever was being done: its own sentence stands, and neither the
    /// code nor the address does.
    #[test]
    fn a_host_that_says_no_is_heard_in_its_own_words() {
        let says = "The branch main needs two approvals. Only one person has approved it: Ann.";
        let bitbucket = |status, url: &str| {
            let body = serde_json::json!({ "error": { "message": says } }).to_string();
            murdock_bitbucket::HttpError { status, url: url.into(), body }.to_string()
        };
        let github = crate::forge::github::HttpError { status: 422, message: says.into() }.to_string();
        let gitlab = crate::forge::gitlab::HttpError { status: 405, message: says.into() }.to_string();
        let url = "https://api.example.org/2.0/pullrequests/12/merge?x=1:2";
        for no in [bitbucket(400, url), bitbucket(403, "fake://merge"), bitbucket(404, url), github, gitlab] {
            for (doing, left) in [
                ("", ""),
                ("push failed: ", "push failed: "),
                ("opening the pull request from a onto b: ", "opening the pull request from a onto b: "),
                ("merging #12 (a → b): ", ""),
                ("#12 did not merge: merging #12 (a → b) by rebase: ", "#12 did not merge: "),
            ] {
                let text = format!("{doing}{no}");
                assert_eq!(plain(&text), format!("{left}{says}"), "{text}");
                let said = split(&text);
                match left.is_empty() {
                    true => assert_eq!(said.title, "The branch main needs two approvals"),
                    false => assert_eq!(said.detail.as_deref(), Some(says), "{text}"),
                }
            }
        }
        // What was made plain already keeps the raw answer at its end, which is no second one.
        let twice = format!("moving it, which was not done: {says}{GIT_SAID}{}", bitbucket(403, url));
        assert_eq!(
            (host_said(&twice), plain(&twice)),
            (None, format!("moving it, which was not done: {says}").into())
        );
        let trouble = [
            bitbucket(502, url),
            "github 403: <html>".to_string(),
            "github 404: ".to_string(),
            "github 404: Not Found".to_string(),
            "gitlab 403: 403 Forbidden".to_string(),
            "a github 40 thing".to_string(),
        ];
        for text in trouble {
            assert_eq!(plain(&text), text);
        }
    }

    #[test]
    fn what_git_said_is_told_in_a_few_words() {
        for (text, says) in [
            (
                "undo failed: origin/export-3 has moved since; nothing was undone. Git said: git push --atomic failed: x",
                "undo failed: origin/export-3 has moved since; nothing was undone",
            ),
            (
                "pushing feat: asking origin where its branches are: git ls-remote --heads origin failed: fatal: Could not read \
                 from remote repository.\n\nPlease make sure you have the correct access rights",
                "pushing feat: origin does not answer",
            ),
            (
                "reading #8 again failed: git fetch --quiet origin failed: git@host: Permission denied (publickey).\n\
                 fatal: Could not read from remote repository.",
                "reading #8 again failed: origin did not take the key or the password",
            ),
            (
                "reading #8 again failed: git fetch --quiet origin failed: remote: Permission to x/y denied.\n\
                 fatal: unable to access 'https://host/x/y/': The requested URL returned error: 403",
                "reading #8 again failed: origin does not let you in, or has no such repository",
            ),
            (
                "git checkout main failed: error: unable to unlink old 'dist/a.js': Permission denied",
                "git could not do it: unable to unlink old 'dist/a.js': Permission denied",
            ),
            (
                "feat: their commits conflict with yours; `git rebase origin/feat` in a terminal\n\
                 git -c a=b rebase --quiet failed: error: could not apply 1a2b",
                "feat: their commits conflict with yours; `git rebase origin/feat` in a terminal",
            ),
            (
                "git checkout main failed: error: pathspec 'main' did not match",
                "git could not do it: pathspec 'main' did not match",
            ),
            (
                "a rebase is in progress; finish it (`git rebase --continue` or `--abort`) first",
                "a rebase is in progress; finish it (`git rebase --continue` or `--abort`) first",
            ),
            ("push failed: origin refused feat: protected", "push failed: origin refused feat: protected"),
        ] {
            assert_eq!(plain(text), says);
        }
        let said = split("undo failed: git push --quiet origin failed: ! [rejected] a -> a (stale info)");
        assert_eq!(said.title, "Undo failed");
        assert_eq!(said.detail.as_deref(), Some("It has moved on origin since"));
    }

    /// What is left to do stands after an error, and goes with none of git's words.
    #[test]
    fn what_a_message_says_after_git_is_kept() {
        let mut git = GitSaid::default();
        let why = git.plain(&anyhow::anyhow!("git branch -D b failed: error: no\nhint: x"));
        let text = git.after(format!("deleting b: {why}. Not done either: decline #5"));
        assert_eq!(plain(&text), "deleting b: git could not do it: no. Not done either: decline #5");
        assert!(text.contains("hint: x"), "it is all there: {text}");
        let both = joined(&text, "c is not restacked");
        assert!(plain(&both).ends_with("decline #5\nc is not restacked"), "{both}");
        assert!(both.ends_with("hint: x"), "{both}");
        assert_eq!(GitSaid::default().plain(&anyhow::anyhow!("no such branch")), "no such branch");
    }

    #[test]
    fn a_failure_splits_at_what_failed_and_keeps_every_cause_in_the_detail() {
        let said = split("push failed: origin refused feat: protected branch");
        assert_eq!(said.title, "Push failed");
        assert_eq!(said.detail.as_deref(), Some("Origin refused feat: protected branch"));
    }

    #[test]
    fn a_line_with_no_failure_splits_at_its_first_colon_when_that_reads_as_a_title() {
        let said = split("acme/web: the host did not answer, so the list is git alone");
        assert_eq!(said.title, "acme/web", "a name is not a word");
        assert_eq!(split("main: deleted").title, "main");
        assert_eq!(split("fatal: no such ref").title, "Fatal");
        assert_eq!(
            capitalised("stopped: the checkout could not follow"),
            "Stopped: the checkout could not follow"
        );
        assert_eq!(split("pay-412 deleted (was 1a2b)").title, "pay-412 deleted (was 1a2b)");
        assert_eq!(said.detail.as_deref(), Some("The host did not answer, so the list is git alone"));
        let long = format!("{}: tail", "x".repeat(TITLE_MAX + 1));
        assert_eq!(split(&long).detail, None, "a colon this far in is not a title's end");
    }

    #[test]
    fn a_reason_begins_as_a_sentence_and_a_name_stays_as_it_is_written() {
        let detail = |text: &str| split(text).detail.unwrap();
        assert_eq!(
            detail("decline failed: the host does not answer now, so nothing was sent"),
            "The host does not answer now, so nothing was sent"
        );
        assert_eq!(detail("push failed: can't reach origin"), "Can't reach origin");
        knows_branches(["main", "zq"]);
        for name in [
            "feat-b moved",
            "zq has zr's commits",
            "zq's parent moved",
            "zq, which moved",
            "main is checked out in work/api",
            "src/lib.rs is gone",
            "`git push` was refused",
            "#12 changed",
            "v2 is out",
        ] {
            assert_eq!(detail(&format!("push failed: {name}")), name);
        }
    }

    #[test]
    fn a_plain_sentence_is_all_title_and_a_second_line_is_the_detail() {
        assert_eq!(split("merge the stack: wait").title, "Merge the stack");
        let said = split("restack stopped\nconflict in src/lib.rs");
        assert_eq!(said.title, "Restack stopped");
        assert_eq!(said.detail.as_deref(), Some("Conflict in src/lib.rs"));
        assert_eq!(split("nothing to do").detail, None);
        let said = split("Restacked and pushed #7. export-3 is not restacked: it moved. Pull it first");
        assert_eq!(said.title, "Restacked and pushed #7");
        assert_eq!(said.detail.as_deref(), Some("export-3 is not restacked: it moved. Pull it first"));
    }

    #[test]
    fn no_connection_and_no_answer_read_as_unreachable_and_a_refusal_does_not() {
        assert!(unreachable("reading acme/web again failed: could not reach the host (dns error)"));
        assert!(unreachable("could not reach GitHub: io: connection refused"));
        assert!(unreachable("no answer from Jira in time (timed out)"));
        assert!(unreachable("fetch failed: ssh: Could not resolve hostname bitbucket.org"));
        assert!(!unreachable("push failed: origin refused feat: protected branch"));
        assert!(!unreachable("Bitbucket 500 on /pullrequests"));
    }

    #[test]
    fn what_went_right_goes_by_itself_and_what_went_wrong_or_asks_waits() {
        assert!(lifetime(Tone::Warning, Button::None) > lifetime(Tone::Info, Button::None));
        for tone in [Tone::Info, Tone::Success] {
            assert!(lifetime(tone, Button::None).is_some());
            assert_eq!(lifetime(tone, Button::TakesBack), Some(TAKES_BACK));
            assert!(lifetime(tone, Button::TakesBack) > lifetime(tone, Button::None));
        }
        for tone in [Tone::Error, Tone::Warning, Tone::Info, Tone::Success] {
            assert_eq!(lifetime(tone, Button::WayOn), None);
        }
        for button in [Button::None, Button::TakesBack, Button::WayOn] {
            assert_eq!(lifetime(Tone::Error, button), None);
        }
        assert_eq!(lifetime(Tone::Warning, Button::TakesBack), Some(Duration::from_secs(8)));
    }

    #[test]
    fn the_kinds_a_person_reads_better_than_a_status_code_are_said_in_words() {
        assert!(kind_line(ErrorKind::Auth).is_some_and(|l| l.contains("token")));
        assert!(kind_line(ErrorKind::Timeout).is_some());
        assert_eq!(kind_line(ErrorKind::Host), None, "the host's own refusal says more");
    }
}
