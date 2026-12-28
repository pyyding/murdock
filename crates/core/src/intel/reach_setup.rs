//! A repository's Reach setup as this Murdock finds it: every part of it that cannot be used,
//! each with where it is, what it costs and what puts it right.
//!
//! The setup is the framework packs (the repository's `.murdock/frameworks/`, this clone's own
//! folder, Murdock's own and the catalog) and `.murdock/review.toml`. Any of it can fall out of step with
//! the Murdock that reads it: a pack of a later `format` or with a key this one does not know, a query
//! the grammar does not compile, a review file that does not parse. Each loses doors, or the file's
//! settings, without a word. [`check`] names them, and the commands print its one list.
//!
//! A problem lasts only while it costs something: a refused pack stops being one once a pack of the same
//! name loads. That is what setting Reach up again does, so following `reach teach` leaves nothing to say.

use std::path::Path;

use super::Lang;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A pack found and not loaded.
    Pack,
    /// An applied pack's query that does not compile against its language's grammar.
    Query,
    /// `.murdock/review.toml` does not parse, so none of it is read.
    ReviewFile,
}

impl Problem {
    /// What it costs.
    pub fn consequence(&self) -> &'static str {
        match self.kind {
            Kind::Pack | Kind::Query => "doors may be missing",
            Kind::ReviewFile => "none of its settings are read",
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
            (Kind::ReviewFile, _) => format!("fix .{id}/review.toml where it says, after asking the person"),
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

/// The setup of the checkout at `root`. Reads the packs, compiles their queries: off the window's
/// thread.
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
    Setup { problems, clone: clone_said }
}

/// The packs refused where packs are read. One costs nothing while another of its name loads, wherever from,
/// so writing it again is the whole remedy. Its name is what [`framework::pack_name`] reads, else its folder's.
fn packs_missing(root: &Path, found: &Frameworks) -> Vec<Problem> {
    let loaded: Vec<&str> = found.names().collect();
    let name = |at: &Path| {
        let said = at.is_absolute().then(|| framework::pack_name(at)).flatten();
        said.unwrap_or_else(|| at.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string())
    };
    let missing = found.refused.iter().filter(|r| !loaded.contains(&name(Path::new(&r.what)).as_str()));
    missing
        .map(|r| Problem {
            kind: Kind::Pack,
            whose: r.source.whose(),
            what: within(root, &r.what),
            why: r.why.clone(),
        })
        .collect()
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

/// A path under the checkout, written from it (`.murdock/frameworks/web`); any other as it is.
fn within(root: &Path, what: &str) -> String {
    Path::new(what).strip_prefix(root).map_or_else(|_| what.to_string(), |p| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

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

    /// A pack this build refuses: another format, and a key it does not know.
    fn refused_pack(dir: &Path, name: &str) {
        write(
            &dir.join("framework.toml"),
            &format!("format = 0\nname = \"{name}\"\nversion = \"1\"\nroutes = [\"src/**\"]\n"),
        );
    }

    fn kinds(s: &Setup) -> Vec<(Kind, String)> {
        s.here().map(|p| (p.kind, p.what.clone())).collect()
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
                name: "a refused pack goes by its manifest's name, not its folder's",
                stale: |root| refused_pack(&own(root).join("web-old"), "web"),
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
                stale: |root| refused_pack(&clone(root).join("web"), "web"),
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
                name: "a review file with a key it does not know",
                stale: |root| {
                    write(&crate::review::settings::path(root), "order = \"path\"\nlong_gone = 3\n")
                },
                said: |_| (Kind::ReviewFile, format!(".{}/review.toml", crate::brand::ID)),
                remedy: |root| write(&crate::review::settings::path(root), "order = \"path\"\n"),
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
                Kind::Pack => assert!(r.contains(&s.clone), "{r}"),
                Kind::Query => assert!(r.contains("where it is"), "{r}"),
                Kind::ReviewFile => {
                    assert!(r.contains(&format!(".{}/review.toml", crate::brand::ID)), "{r}")
                }
            }
        }
    }

    /// Law (finding 1): a pack name costs nothing while any loaded pack has it, Murdock's own
    /// among them; one Murdock refused is Murdock's to say, and goes once its own loads.
    #[test]
    fn a_name_any_loaded_pack_provides_costs_nothing_and_murdocks_own_clears() {
        let tmp = repo();
        let root = tmp.path();
        let murdocks = tmp.path().join("murdocks");
        pack(&murdocks.join("acme-web"), "acme-web");
        refused_pack(&own(root).join("acme-web"), "acme-web");
        let theirs = |source: framework::Source| {
            let (_, read) = framework::read_packs(&murdocks, &source).pop().unwrap();
            read.unwrap()
        };
        let refused = framework::Refusal {
            what: murdocks.join("acme-web").display().to_string(),
            why: "framework pack format 2".into(),
            source: framework::Source::Checkout(murdocks.clone()),
        };
        let here = framework::Refusal {
            what: own(root).join("acme-web").display().to_string(),
            source: framework::Source::Repository(own(root)),
            ..refused.clone()
        };
        let both = vec![refused.clone(), here];
        let found = Frameworks { refused: both.clone(), ..Frameworks::default() };
        let s = check_with(root, &found);
        assert_eq!(s.problems.iter().filter(|p| p.whose == Whose::Murdock).count(), 1, "{:?}", s.problems);
        assert_eq!(s.here().count(), 1, "the repository's own is refused too: {:?}", s.problems);
        // Once Murdock's own acme-web loads, both go.
        let found = Frameworks {
            refused: both,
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
