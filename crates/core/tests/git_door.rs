//! Git is run in one place, `git/mod.rs`, where a name a person chose has to become a revision
//! first (`git/rev.rs`). A `git` started anywhere else would take the bare name again.

//! Where git keeps refs, HEAD and reflogs is known in one place too, `git/layout.rs`: a file read anywhere
//! else is missing, or never moves, in a repository that keeps them in tables.

mod support;

use murdock_core as _;

use std::path::{Path, PathBuf};

use support::tool::files_under;

/// The files that start git themselves, and why a branch's name cannot reach them.
const APART: &[(&str, &str)] = &[
    ("core/src/git/mod.rs", "the place itself"),
    ("core/src/git/grep.rs", "reads its lines as they come; the revision goes through `Git::rev`"),
    ("core/src/forge/fake.rs", "the pretend host's own repository, as a host would hold it"),
    ("desktop/build.rs", "asks which commit it builds, by names written in the code"),
    ("desktop/src/app/line_written_on.rs", "a law's own repositories, by names written in the code"),
    ("desktop/src/app/onboarding.rs", "reads the person's email from git's settings"),
    ("desktop/src/update.rs", "the app's own checkout, by names written in the code"),
    ("release/src/main.rs", "the release tool, never in the app"),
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
    ".upload(",
    ".push_commit_to(",
    ".put_remote_branch(",
    ".delete_remote_branch(",
    ".commit_data_ref(",
    "store.save(git",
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
        files_that(|line| line.contains("Command::new(\"git\")")),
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
}
