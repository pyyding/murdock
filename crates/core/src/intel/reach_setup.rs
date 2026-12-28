//! A repository's Reach setup as this Murdock finds it: every part of it that cannot be used,
//! each with where it is, what it costs and what puts it right.
//!
//! The setup is the framework packs (the repository's `.murdock/frameworks/`, this clone's own
//! folder, Murdock's own and the catalog) and `.murdock/review.toml`. Any of it can go out of date
//! under a newer Murdock: a pack from a later `format` or with a key this one does not know, a query
//! the grammar no longer compiles, packs or a review file in a folder Murdock does not read, a review
//! file with a key since taken out. Each loses doors, or the file's settings, without a word.
//! [`check`] names them, and the commands print its one list.
//! Nothing is migrated (pre-alpha): old state is pointed out, and `reach teach` has it set up again.
//!
//! A problem lasts only while it costs something: a refused pack, or a folder of packs that is not
//! read, stops being one once a pack of the same name loads from where packs are read. That is
//! what setting Reach up again does, so following `reach teach` leaves nothing to say.

use std::path::{Path, PathBuf};

use super::Lang;
use super::deps::plain;
pub use super::framework::Whose;
use super::framework::{self, Frameworks};

/// One part of the setup that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: Kind,
    /// The repository's own, or Murdock's.
    pub whose: Whose,
    /// What it is, as a person finds it: `.murdock/frameworks/web`, a folder's real path.
    pub what: String,
    /// Why it is not used, on one line.
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A pack found and not loaded.
    Pack,
    /// An applied pack's query that does not compile against its language's grammar.
    Query,
    /// A folder of packs where none are read; the packs in it no pack loaded elsewhere stands for.
    Folder { packs: Vec<String> },
    /// `.murdock/review.toml` does not parse, so none of it is read.
    ReviewFile,
    /// A review file in a folder Murdock does not read, with none where it does.
    ReviewElsewhere,
}

impl Problem {
    /// What it costs.
    pub fn consequence(&self) -> &'static str {
        match self.kind {
            Kind::Pack | Kind::Query | Kind::Folder { .. } => "doors may be missing",
            Kind::ReviewFile | Kind::ReviewElsewhere => "none of its settings are read",
        }
    }

    /// What puts it right, for the agent that sets Reach up again.
    pub fn remedy(&self, clone: &str) -> String {
        let id = crate::brand::ID;
        match (&self.kind, self.whose) {
            (_, Whose::Murdock) => {
                format!("{}'s own: a newer build of it puts this right", crate::brand::NAME)
            }
            (Kind::Pack, _) => {
                format!("write the pack again in {clone}, in the format `reach teach` describes")
            }
            // The pack loads, so a copy anywhere under it would not: it is put right where it is.
            (Kind::Query, _) => {
                "write this query again where it is, for the grammar `reach teach` names; ask \
                 the person first if the file is committed"
                    .to_string()
            }
            (Kind::Folder { packs }, _) => format!(
                "write {} again in {clone}; once each loads there this folder is no longer read for anything, and \
                 it can be deleted if the person says so",
                packs.join(", ")
            ),
            (Kind::ReviewFile, _) => format!("fix .{id}/review.toml where it says, after asking the person"),
            (Kind::ReviewElsewhere, _) => format!("move it to .{id}/review.toml, after asking the person"),
        }
    }

    /// `what: why; consequence`, as a list shows it.
    pub fn says(&self) -> String {
        format!("{}: {}; {}", self.what, self.why, self.consequence())
    }
}

/// The repository's setup as checked: its problems, and what setting it up again takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setup {
    pub problems: Vec<Problem>,
    /// This clone's own pack folder, as the remedies name it.
    pub clone: String,
}

impl Setup {
    /// The repository's own problems.
    pub fn here(&self) -> impl Iterator<Item = &Problem> {
        self.problems.iter().filter(|p| p.whose == Whose::Repository)
    }
}

/// The setup of the checkout at `root`. Reads the packs, compiles their queries and looks in the
/// checkout's and the clone's hidden folders: off the window's thread.
pub fn check(root: &Path) -> Setup {
    check_with(root, &framework::load(root))
}

/// [`check`] with the packs loaded for `root`.
fn check_with(root: &Path, found: &Frameworks) -> Setup {
    let clone = framework::clone_dir(root);
    let clone_said =
        clone.as_ref().map_or_else(|| "this clone's own pack folder".into(), |d| d.display().to_string());
    let mut problems = packs_missing(root, found);
    problems.extend(queries_refused(root, found));
    let review = crate::review::settings::path(root);
    if let Err(e) = crate::review::settings::repository_read(root) {
        problems.push(Problem {
            kind: Kind::ReviewFile,
            whose: Whose::Repository,
            what: within(root, &review.display().to_string()),
            why: framework::one_line(&e),
        });
    }
    if !review.is_file() {
        problems.extend(review_elsewhere(root));
    }
    Setup { problems, clone: clone_said }
}

/// A pack seen where it does not load from: refused in a folder packs are read from, or left in
/// one they are not.
struct Seen {
    name: String,
    whose: Whose,
    /// The pack's folder; for one left unread, the folder of packs it is in.
    at: PathBuf,
    /// Why it did not load, or would not where packs are read.
    why: Option<String>,
    read_here: bool,
}

/// What every pack problem costs, said once: a pack name seen anywhere that no loaded pack
/// provides. A pack seen and not loaded costs nothing while another of its name loads, wherever
/// from, so writing it again where packs are read is the whole remedy; names are read one way
/// ([`framework::pack_name`], else the folder's), so a refused pack and an unread one match alike.
fn packs_missing(root: &Path, found: &Frameworks) -> Vec<Problem> {
    let loaded: Vec<&str> = found.names().collect();
    let folder_name = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let mut seen: Vec<Seen> = found
        .refused
        .iter()
        .map(|r| {
            let at = PathBuf::from(&r.what);
            Seen {
                name: Some(&at)
                    .filter(|a| a.is_absolute())
                    .and_then(|a| framework::pack_name(a))
                    .unwrap_or_else(|| folder_name(&at)),
                whose: r.source.whose(),
                at,
                why: Some(r.why.clone()),
                read_here: true,
            }
        })
        .collect();
    for dir in elsewhere(root).into_iter().map(|d| d.join("frameworks")) {
        for (pack, read) in framework::read_folder(&dir) {
            let Some(name) = framework::pack_name(&pack) else { continue };
            let why = read.err().map(|e| framework::one_line(&format!("{e:#}")));
            seen.push(Seen { name, whose: Whose::Repository, at: dir.clone(), why, read_here: false });
        }
    }
    let mut out: Vec<Problem> = Vec::new();
    for s in seen.into_iter().filter(|s| !loaded.contains(&s.name.as_str())) {
        if s.read_here {
            out.push(Problem {
                kind: Kind::Pack,
                whose: s.whose,
                what: within(root, &s.at.display().to_string()),
                why: s.why.unwrap_or_default(),
            });
            continue;
        }
        let what = within(root, &s.at.display().to_string());
        // Why it would not load where packs are read either, as it is: what writing it again fixes.
        let note = s.why.map(|w| format!("; {} would not load as it is: {w}", s.name)).unwrap_or_default();
        match out.iter_mut().find(|p| p.what == what && matches!(p.kind, Kind::Folder { .. })) {
            Some(Problem { kind: Kind::Folder { packs }, why, .. }) => {
                packs.push(s.name);
                why.push_str(&note);
            }
            _ => out.push(Problem {
                kind: Kind::Folder { packs: vec![s.name] },
                whose: Whose::Repository,
                what,
                why: note,
            }),
        }
    }
    for p in &mut out {
        if let Kind::Folder { packs } = &p.kind {
            p.why = format!(
                "{} does not read packs here, and no pack loaded is named {}{}",
                crate::brand::NAME,
                packs.join(" or "),
                p.why
            );
        }
    }
    out
}

/// The applied packs' queries that do not compile against the grammar of their language, as a
/// walk would find them. A language this machine has no pack for is skipped: no file of it is
/// read either.
fn queries_refused(root: &Path, found: &Frameworks) -> Vec<Problem> {
    let mut out = Vec::new();
    for a in &found.applied {
        for (lang, text) in &a.framework.queries {
            let Some(language) = Lang::named(lang).and_then(Lang::language) else { continue };
            if let Err(e) = tree_sitter::Query::new(&language, text) {
                let dir = a.framework.dir.as_ref().map_or_else(
                    || a.framework.manifest.name.clone(),
                    |d| within(root, &d.display().to_string()),
                );
                out.push(Problem {
                    kind: Kind::Query,
                    whose: a.framework.source.whose(),
                    what: format!("{dir}/{lang}.scm"),
                    why: e.to_string(),
                });
            }
        }
    }
    out
}

/// A review file in a folder that is not read, where the one that is read is missing: its
/// settings are not applied. Only a file that reads as review settings.
fn review_elsewhere(root: &Path) -> Vec<Problem> {
    let mut out = Vec::new();
    for dir in elsewhere(root).into_iter().filter(|d| d.parent() == Some(root)) {
        let at = dir.join("review.toml");
        let Some(text) = plain::source(&at) else { continue };
        let Ok(layer) = toml::from_str::<crate::review::settings::Layer>(&text) else { continue };
        if layer.is_empty() {
            continue;
        }
        out.push(Problem {
            kind: Kind::ReviewElsewhere,
            whose: Whose::Repository,
            what: within(root, &at.display().to_string()),
            why: format!("{} reads only .{}/review.toml", crate::brand::NAME, crate::brand::ID),
        });
    }
    out
}

/// The hidden folders of the checkout, and the folders of the clone's git directory, that are not
/// Murdock's own: where packs or a review file left under another name would be. Real paths: a
/// linked worktree's git directory is wherever its `.git` file points.
fn elsewhere(root: &Path) -> Vec<PathBuf> {
    let own = format!(".{}", crate::brand::ID);
    let listed = |dir: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> =
            std::fs::read_dir(dir).map(|e| e.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        found.sort();
        found
    };
    let named = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).map(str::to_string).unwrap_or_default();
    let mut out: Vec<PathBuf> = listed(root)
        .into_iter()
        .filter(|p| {
            let n = named(p);
            n.starts_with('.') && n != own && n != ".git" && p.is_dir()
        })
        .collect();
    let common = framework::clone_dir(root).and_then(|d| Some(d.parent()?.parent()?.to_path_buf()));
    if let Some(common) = common {
        out.extend(listed(&common).into_iter().filter(|p| named(p) != crate::brand::ID && p.is_dir()));
    }
    out
}

/// A path under the checkout, written from it (`.murdock/frameworks/web`); any other as it is.
fn within(root: &Path, what: &str) -> String {
    Path::new(what).strip_prefix(root).map_or_else(|_| what.to_string(), |p| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A checkout as `clone_dir` finds one: a `.git` with a `HEAD`, no git run.
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        dir
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A pack this build loads, named `name`, in the folder `dir`.
    fn pack(dir: &Path, name: &str) {
        let toml =
            format!("format = 1\nname = \"{name}\"\nversion = \"1\"\n[paths]\nmigrations = [\"db/**\"]\n");
        write(&dir.join("framework.toml"), &toml);
    }

    /// A pack as an earlier build wrote it: an earlier format and a key since taken out.
    fn stale_pack(dir: &Path, name: &str) {
        write(
            &dir.join("framework.toml"),
            &format!("format = 0\nname = \"{name}\"\nversion = \"1\"\nroutes = [\"src/**\"]\n"),
        );
    }

    fn kinds(s: &Setup) -> Vec<(Kind, String)> {
        s.here().map(|p| (p.kind.clone(), p.what.clone())).collect()
    }

    fn clone(root: &Path) -> PathBuf {
        framework::clone_dir(root).unwrap()
    }

    /// One stale setup: how it is made, the problem it must be said as, and the remedy done the
    /// way `remedy()` says it.
    struct Case {
        name: &'static str,
        stale: fn(&Path),
        said: fn(&Path) -> (Kind, String),
        remedy: fn(&Path),
    }

    fn own(root: &Path) -> PathBuf {
        crate::brand::shared(root, "frameworks")
    }

    fn cases() -> Vec<Case> {
        vec![
            Case {
                // Under names Murdock's own packs do not have: a debug build loads its spring-web
                // and flyway, which cost those copies nothing.
                name: "stale-format packs committed under another folder's name",
                stale: |root| {
                    stale_pack(&root.join(".formerly/frameworks/acme-web"), "acme-web");
                    stale_pack(&root.join(".formerly/frameworks/acme-flyway"), "acme-flyway");
                },
                said: |_| {
                    (
                        Kind::Folder { packs: vec!["acme-flyway".into(), "acme-web".into()] },
                        ".formerly/frameworks".into(),
                    )
                },
                remedy: |root| {
                    pack(&clone(root).join("acme-web"), "acme-web");
                    pack(&clone(root).join("acme-flyway"), "acme-flyway");
                },
            },
            Case {
                name: "packs left in a folder of the clone's git directory",
                stale: |root| pack(&root.join(".git/formerly/frameworks/web"), "web"),
                said: |_| (Kind::Folder { packs: vec!["web".into()] }, ".git/formerly/frameworks".into()),
                remedy: |root| pack(&clone(root).join("web"), "web"),
            },
            Case {
                name: "a pack in an unread folder goes by its manifest's name, not its folder's",
                stale: |root| stale_pack(&root.join(".formerly/frameworks/web-old"), "web"),
                said: |_| (Kind::Folder { packs: vec!["web".into()] }, ".formerly/frameworks".into()),
                remedy: |root| pack(&clone(root).join("web"), "web"),
            },
            Case {
                name: "a refused pack goes by its manifest's name too",
                stale: |root| stale_pack(&own(root).join("web-old"), "web"),
                said: |_| (Kind::Pack, format!(".{}/frameworks/web-old", crate::brand::ID)),
                remedy: |root| pack(&clone(root).join("web"), "web"),
            },
            Case {
                name: "a committed pack of a later format",
                stale: |root| {
                    write(
                        &own(root).join("later/framework.toml"),
                        "format = 9\nname = \"later\"\nversion = \"1\"\n",
                    )
                },
                said: |_| (Kind::Pack, format!(".{}/frameworks/later", crate::brand::ID)),
                remedy: |root| pack(&clone(root).join("later"), "later"),
            },
            Case {
                name: "a refused pack of this clone, written again over itself",
                stale: |root| stale_pack(&clone(root).join("web"), "web"),
                said: |root| (Kind::Pack, within(root, &clone(root).join("web").display().to_string())),
                remedy: |root| pack(&clone(root).join("web"), "web"),
            },
            Case {
                name: "a query the grammar does not compile",
                stale: |root| {
                    pack(&own(root).join("web"), "web");
                    write(&own(root).join("web/rust.scm"), "(no_such_node) @door\n");
                },
                said: |_| (Kind::Query, format!(".{}/frameworks/web/rust.scm", crate::brand::ID)),
                remedy: |root| write(&own(root).join("web/rust.scm"), "(function_item) @door\n"),
            },
            Case {
                name: "a review file with a key since taken out",
                stale: |root| {
                    write(&crate::review::settings::path(root), "order = \"path\"\nlong_gone = 3\n")
                },
                said: |_| (Kind::ReviewFile, format!(".{}/review.toml", crate::brand::ID)),
                remedy: |root| write(&crate::review::settings::path(root), "order = \"path\"\n"),
            },
            Case {
                name: "a review file left in a folder not read",
                stale: |root| write(&root.join(".formerly/review.toml"), "order = \"path\"\n"),
                said: |_| (Kind::ReviewElsewhere, ".formerly/review.toml".into()),
                remedy: |root| {
                    let text = std::fs::read_to_string(root.join(".formerly/review.toml")).unwrap();
                    write(&crate::review::settings::path(root), &text);
                    std::fs::remove_file(root.join(".formerly/review.toml")).unwrap();
                },
            },
        ]
    }

    /// Law: every kind of stale setup is said, as itself and alone, with its cost on one line,
    /// and doing exactly what its remedy says leaves nothing.
    #[test]
    fn every_stale_setup_is_said_and_its_remedy_leaves_nothing() {
        for case in cases() {
            let tmp = repo();
            let root = tmp.path();
            (case.stale)(root);
            let s = check(root);
            assert_eq!(kinds(&s), vec![(case.said)(root)], "{}: {:?}", case.name, s.problems);
            let p = s.here().next().unwrap();
            assert!(!p.says().contains('\n'), "{}: one line", case.name);
            assert!(!p.remedy(&s.clone).is_empty(), "{}", case.name);
            (case.remedy)(root);
            let s = check(root);
            assert_eq!(kinds(&s), vec![], "{}: {:?}", case.name, s.problems);
        }
    }

    /// The remedies the cases do are the ones `remedy()` says: a pack problem's names this
    /// clone's folder, a query's says where it is.
    #[test]
    fn a_remedy_names_where_the_case_puts_it_right() {
        let tmp = repo();
        let root = tmp.path();
        for case in cases() {
            (case.stale)(root);
        }
        let s = check(root);
        for p in s.here() {
            let r = p.remedy(&s.clone);
            match p.kind {
                Kind::Pack | Kind::Folder { .. } => assert!(r.contains(&s.clone), "{r}"),
                Kind::Query => assert!(r.contains("where it is"), "{r}"),
                Kind::ReviewFile | Kind::ReviewElsewhere => {
                    assert!(r.contains(&format!(".{}/review.toml", crate::brand::ID)), "{r}")
                }
            }
        }
    }

    /// Law (finding 2): a manifest an earlier build wrote still counts as a pack in a folder not
    /// read, and says why it would not load as it is; another tool's file in such a folder is not
    /// a pack.
    #[test]
    fn a_stale_pack_in_a_folder_not_read_is_said_with_why_it_would_not_load() {
        let tmp = repo();
        let root = tmp.path();
        stale_pack(&root.join(".formerly/frameworks/acme-web"), "acme-web");
        write(&root.join(".tool/frameworks/x/framework.toml"), "something = 1\n");
        std::fs::create_dir_all(root.join(".vscode")).unwrap();
        let s = check(root);
        let said: Vec<String> = s.here().map(Problem::says).collect();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("acme-web would not load as it is"), "{said:?}");
        assert!(said[0].contains("unknown field `routes`"), "{said:?}");
    }

    /// Law (finding 1): a pack name costs nothing while any loaded pack has it, Murdock's own
    /// among them; one Murdock refused is Murdock's to say, and goes once its own loads.
    #[test]
    fn a_name_any_loaded_pack_provides_costs_nothing_and_murdocks_own_clears() {
        let tmp = repo();
        let root = tmp.path();
        let murdocks = tmp.path().join("murdocks");
        pack(&murdocks.join("acme-web"), "acme-web");
        stale_pack(&root.join(".formerly/frameworks/acme-web"), "acme-web");
        let theirs = |source: framework::Source| {
            let (_, read) = framework::read_folder(&murdocks).pop().unwrap();
            framework::Framework { source, ..read.unwrap() }
        };
        let refused = framework::Refusal {
            what: murdocks.join("acme-web").display().to_string(),
            why: "framework pack format 2".into(),
            source: framework::Source::Checkout(murdocks.clone()),
        };
        let found = Frameworks { refused: vec![refused.clone()], ..Frameworks::default() };
        let s = check_with(root, &found);
        assert_eq!(s.problems.iter().filter(|p| p.whose == Whose::Murdock).count(), 1, "{:?}", s.problems);
        assert_eq!(s.here().count(), 1, "the old folder's pack loads from nowhere: {:?}", s.problems);
        // A newer build: Murdock's own acme-web loads, and with it both go.
        let found = Frameworks {
            idle: vec![theirs(framework::Source::Checkout(murdocks.clone()))],
            ..Frameworks::default()
        };
        assert_eq!(check_with(root, &found).problems, vec![]);
        // The person's MURDOCK_FRAMEWORKS is theirs, as everywhere.
        assert_eq!(framework::Source::Dev(murdocks.clone()).whose(), Whose::Repository);
        let found = Frameworks {
            refused: vec![framework::Refusal { source: framework::Source::Dev(murdocks.clone()), ..refused }],
            ..Frameworks::default()
        };
        assert_eq!(check_with(root, &found).here().filter(|p| p.kind == Kind::Pack).count(), 1);
    }
}
