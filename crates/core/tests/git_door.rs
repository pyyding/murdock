//! Git is run in one place, `git/mod.rs`, where a name a person chose has to become a revision
//! first (`git/rev.rs`). A `git` started anywhere else would take the bare name again.

//! Where git keeps refs, HEAD and reflogs is known in one place too, `git/layout.rs`: a file read anywhere
//! else is missing, or never moves, in a repository that keeps them in tables.

#[allow(dead_code)] // A line here is a driver there: `oracle_stack_others.rs`.
#[path = "world/operation.rs"]
mod operation;
mod support;

use murdock_core as _;

use std::path::{Path, PathBuf};

use support::tool::files_under;

/// The files that start git themselves, and why `git::start` cannot do it for them.
const STARTS: &[(&str, &str)] = &[
    ("core/src/git/start.rs", "the place itself"),
    ("desktop/build.rs", "asks which commit it builds, before core is built"),
    ("desktop/src/app/line_written_on.rs", "a law's own repositories"),
    ("release/src/main.rs", "the release tool, never in the app"),
];

/// The files that ask `git::start` for one, and why a branch's name cannot reach it.
const APART: &[(&str, &str)] = &[
    ("core/src/git/start.rs", "starts it"),
    ("core/src/git/mod.rs", "the place itself"),
    ("core/src/git/grep.rs", "reads its lines as they come; the revision goes through `Git::rev`"),
    ("core/src/forge/fake.rs", "the pretend host's own repository, as a host would hold it"),
    ("desktop/src/app/onboarding.rs", "reads the person's email from git's settings"),
    ("desktop/src/update.rs", "the app's own checkout, by names written in the code"),
];

/// What moves a branch, a checkout or the stack's own record, as a call is written.
const MOVERS: &[&str] = &[
    ".move_branches(",
    ".update_branch(",
    ".rebase_onto(",
    ".rebase_abort(",
    ".merge_in(",
    ".checkout(",
    ".checkout_new(",
    ".point_head_at(",
    ".rename_branch(",
    ".fast_forward_branch(",
    ".apply_and_amend(",
    ".remove_worktree(",
    ".upload(",
    ".put_remote_branch(",
    ".delete_remote_branch(",
    ".commit_data_ref(",
    "store.save(git",
    "git.delete_branch(",
    "git.fast_forward(",
    "git.commit(",
];

/// What merges, declines or points a pull request elsewhere at the host.
const TELLS_THE_HOST: &[&str] = &[
    "rules::merge",
    "rules::schedule",
    ".merge_stack(",
    ".schedule_merge(",
    ".delete_merged(",
    ".decline(",
    ".update_pr_destination(",
];

/// Functions of the stack that write no more than whom a pull request asks for a review.
const ASKS_PEOPLE: [&str; 2] = ["asked::change", "asked::choose"];

/// How a function takes what a person was shown. What a yes does not name in one of these is refused.
const SHOWN: &[&str] = &[
    "&Pin",
    "&plan::Pin",
    "&Plan",
    "&Yes",
    "&Asks",
    "&[Back]",
    "&[Deed]",
    "&Agreed",
    "&effect::Agreed",
    "&cleanup::Shown",
    "&MergeRequest",
    "&Entry",
    "&[Meets]",
    "&WentTo",
    "pr: &PullRequest",
    "was: Was",
    "seen: &str",
];

/// Those that take none, and what holds instead.
const SHOWN_NOTHING: &[(&str, &str)] = &[
    ("hop::create", "makes a branch, and git refuses a name that is taken"),
    ("hop::go", "only checks out, and git refuses where that writes over a change"),
    ("hop::hop", "the same"),
    ("hop::hop_back", "the same"),
    ("placed::follow", "writes down where the host has a pull request, and moves no branch"),
    (
        "pull::pull_remote",
        "typed: drops only what somebody took off origin, and stops where a person has to pick",
    ),
    ("stack::amend", "the patch is the lines that were struck, and applies whole or not at all"),
    ("stack::clean_up", "a branch goes only where one that stays has its work"),
    ("stack::cleanup_merged_branch", "the branch goes only where trunk has the same files"),
    ("stack::dismiss_offer", "the record alone"),
    ("stack::new_pr", "the record alone"),
    ("stack::pull_trunk", "only fast-forwards"),
    ("stack::set_pr_text", "the record alone"),
    ("stack::sync", "what needs a yes is asked and left"),
    ("stack::tidy", "the same"),
    ("stack::tidy_heard", "the same"),
    ("stack::track", "the record alone"),
    ("stack::track_known", "the record alone"),
    ("stack::undismiss", "the record alone"),
    ("stack::untrack", "the record alone"),
    ("stack::untrack_with", "the record alone"),
];

/// What names a place git keeps refs in, beside a path.
const PLACES: &[&str] = &[
    "packed-refs",
    "logs/",
    "join(\"logs\")",
    "join(\"refs",
    "join(\"HEAD\")",
    "join(crate::brand::DATA_REF",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "ORIG_HEAD",
    "reftable",
    "tables.list",
    "\".invalid\"",
];

/// The files that name one, and why they may.
const PLACES_APART: &[(&str, &str)] = &[
    ("core/src/git/layout.rs", "the place itself"),
    ("core/src/git/fetch.rs", "names a setting of git, for how long it waits for a lock"),
    ("desktop/build.rs", "runs before core is built; a wrong answer is one build too few"),
];

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    let is_code = |f: &PathBuf| f.extension().is_some_and(|e| e == "rs") && f.file_stem().unwrap() != "tests";
    found.extend(files_under(dir).into_iter().filter(is_code));
}

/// The files with a line of code, outside tests, that `names` what is looked for.
fn files_that(names: impl Fn(&str) -> bool) -> Vec<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found: Vec<String> = code()
        .iter()
        .filter(|(_, code)| code.lines().filter(|l| !l.trim_start().starts_with("//")).any(&names))
        .map(|(file, _)| file.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/"))
        .collect();
    found.sort_unstable();
    found
}

/// Every source file with its code, without its tests.
fn code() -> Vec<(PathBuf, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for one in std::fs::read_dir(crates).unwrap().map(|e| e.unwrap().path()) {
        files.extend(Some(one.join("build.rs")).filter(|f| f.is_file()));
        if one.join("src").is_dir() {
            sources(&one.join("src"), &mut files);
        }
    }
    assert!(files.len() > 100, "the sources are not where this looks");
    let read = |file: PathBuf| {
        let text = std::fs::read_to_string(&file).unwrap();
        let own = |whose: &str| text.find(&format!("#[cfg(test)]\n{whose}"));
        let tests = ["mod ", "pub(super) mod tests {", "pub(crate) mod tests {"].into_iter().filter_map(own);
        (file, text[..tests.min().unwrap_or(text.len())].to_string())
    };
    files.into_iter().map(read).collect()
}

fn apart(list: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<String> = list.iter().map(|(file, _)| file.to_string()).collect();
    files.sort_unstable();
    files
}

#[test]
fn where_refs_are_kept_is_known_in_one_place() {
    assert_eq!(
        files_that(|line| PLACES.iter().any(|p| line.contains(p))),
        apart(PLACES_APART),
        "ask `git::layout`, which knows files and tables, or say in PLACES_APART why the file cannot"
    );
}

#[test]
fn git_is_started_in_one_place() {
    assert_eq!(
        files_that(|line| {
            let starts = line.contains("Command::new(") || line.contains(".program(");
            starts && ["\"git\"", "/git\""].iter().any(|git| line.contains(git))
        }),
        apart(STARTS),
        "start it with `git::start::git`: an app opened from the Dock finds no other git's hooks"
    );
    assert_eq!(
        // Each names where it runs, however it was imported.
        files_that(|line| ["At::Nowhere", "At::Folder(", "At::GitDir("].iter().any(|at| line.contains(at))),
        apart(APART),
        "run git through `git::Git`, or say in APART why no branch's name can reach it"
    );
}

#[test]
fn only_git_and_the_stack_move_a_branch() {
    let moves = |line: &str| MOVERS.iter().any(|m| line.contains(m));
    let elsewhere: Vec<String> = files_that(moves)
        .into_iter()
        .filter(|f| !f.starts_with("core/src/git/") && !f.starts_with("core/src/stack/"))
        .filter(|f| f != "desktop/src/cli/reviewer_cmds.rs") // `checkout()` there only reads
        .collect();
    assert!(elsewhere.is_empty(), "{elsewhere:?} move one themselves: that is an operation of `stack`");
}

/// What is moved is written down for undo because the operation takes a `Recording`, which only
/// `journal::recorded` makes.
#[test]
fn an_operation_of_the_stack_is_handed_its_record() {
    let mut open = Vec::new();
    for (file, code) in code() {
        let Some(name) = file.to_str().unwrap().split_once("core/src/stack/").map(|(_, n)| n) else {
            continue;
        };
        for (at, _) in code.match_indices("\npub fn ") {
            let one = code[at + 1..].split("\n}\n").next().unwrap();
            let (head, body) = one.split_once(" {\n").unwrap_or((one, ""));
            if MOVERS.iter().any(|m| body.contains(m)) && !head.contains("&Recording") {
                let called = head["pub fn ".len()..].split(['(', '<']).next().unwrap();
                open.push(format!("stack/{name}: {called}"));
            }
        }
    }
    assert!(open.is_empty(), "{open:?}: take a `&Recording`");
    assert_eq!(
        files_that(|line| line.contains("Recording::unkept(")),
        ["core/src/stack/rehearse.rs"],
        "run it in `journal::recorded`: only a copy that is thrown away has no record"
    );
    let all = code();
    let journal = all.iter().find(|(file, _)| file.ends_with("git/journal.rs")).expect("it is there");
    let own = journal.1.split_once("\nimpl Recording {").unwrap().1.split("\n}\n").next().unwrap();
    let own: Vec<&str> = own.split("    pub fn ").skip(1).map(|one| one.split('(').next().unwrap()).collect();
    assert_eq!(own, ["at", "unkept"], "what is handed one asks the stack to move a branch");
}

/// The functions of `code` that a caller elsewhere can reach, each with its head and its body.
fn entries(code: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let one = |at: usize| {
        let one = code[at + 1..].split("\n}\n").next().unwrap();
        let (head, body) = one.split_once(" {\n").unwrap_or((one, ""));
        (head["pub fn ".len()..].split(['(', '<']).next().unwrap(), head, body)
    };
    code.match_indices("\npub fn ").map(move |(at, _)| one(at))
}

/// Every function that writes heads, origin or a merge, as the table names it, with its head.
fn writers(code: &[(PathBuf, String)]) -> Vec<(String, &str)> {
    let mut found = Vec::new();
    for (file, code) in code {
        let file = file.to_str().unwrap().replace('\\', "/");
        if let Some((_, name)) = file.split_once("core/src/stack/") {
            let of = match name.split(['/', '.']).next().unwrap() {
                "mod" => "stack",
                of => of,
            };
            let writes = |head: &str, body: &str| {
                head.contains("&Recording")
                    || body.contains("journal::undo(")
                    || MOVERS.iter().chain(TELLS_THE_HOST).any(|m| body.contains(m))
            };
            let all = entries(code).filter(|(_, head, body)| writes(head, body));
            found.extend(all.map(|(called, head, _)| (format!("{of}::{called}"), head)));
        }
        if file.ends_with("core/src/review/words.rs") {
            let writes = entries(code).filter(|(.., body)| body.contains(".update_comment("));
            found.extend(writes.map(|(called, head, _)| (format!("words::{called}"), head)));
        }
        if file.ends_with("core/src/git/journal.rs") {
            found.extend(entries(code).filter(|e| e.0 == "undo").map(|e| ("journal::undo".to_string(), e.1)));
        }
    }
    found.retain(|(f, _)| !ASKS_PEOPLE.contains(&f.as_str()));
    found
}

/// One that is in no line has no law that it leaves other people's work alone.
#[test]
fn every_function_that_writes_is_in_the_table_of_operations() {
    let code = code();
    let mut found: Vec<String> = writers(&code).into_iter().map(|(called, _)| called).collect();
    let mut table: Vec<&str> = operation::Operation::ALL.iter().flat_map(|o| o.doors()).copied().collect();
    found.sort_unstable();
    table.sort_unstable();
    found.dedup();
    table.dedup();
    assert_eq!(
        found, table,
        "give it a line in `world/operation.rs` and a driver in `oracle_stack_others.rs`"
    );
}

/// It would not see what is open on the host now.
#[test]
fn an_undo_is_held_against_the_pull_requests() {
    let undoes = |line: &str| line.contains("journal::undo(");
    assert_eq!(files_that(undoes), ["core/src/stack/undo.rs"], "call `stack::undo::undo`");
}

/// A pull once left its plan out, which its type allowed, and deleted what the plan had not said.
#[test]
fn every_function_that_writes_takes_what_was_shown() {
    let code = code();
    let (mut without, mut may_leave_out) = (Vec::new(), Vec::new());
    for (called, head) in writers(&code) {
        // An optional one is none: whoever has nothing to hand over is not stopped.
        let takes = |s: &&str| head.match_indices(*s).any(|(at, _)| !head[..at].ends_with("Option<"));
        if !SHOWN.iter().any(takes) {
            without.push(called.clone());
        }
        let left_out = |s: &&str| head.contains(&format!("Option<{s}"));
        if SHOWN.iter().any(left_out) || ["seen: Option<", "was: Option<"].iter().any(|s| head.contains(s)) {
            may_leave_out.push(called);
        }
    }
    assert!(may_leave_out.is_empty(), "{may_leave_out:?}: take it, not an option of it");
    let mut known: Vec<&str> = SHOWN_NOTHING.iter().map(|(called, _)| *called).collect();
    without.sort_unstable();
    known.sort_unstable();
    assert_eq!(
        without, known,
        "take what the person was shown, or say in SHOWN_NOTHING what holds where nothing was"
    );
}

#[test]
fn only_the_stack_tells_the_host_what_becomes_of_a_pull_request() {
    let tells = |line: &str| TELLS_THE_HOST.iter().any(|m| line.contains(m)) && !line.contains("fake.");
    let elsewhere: Vec<String> = files_that(tells)
        .into_iter()
        .filter(|f| !f.starts_with("core/src/forge/") && !f.starts_with("core/src/stack/"))
        .collect();
    assert!(elsewhere.is_empty(), "{elsewhere:?} tell it themselves: that is an operation of `stack`");
}
