//! A dependency spec: one ecosystem's imports, where its libraries are kept on a machine, and
//! where their docs are. The files are `deps/<name>.toml` at the workspace root (bundled),
//! `~/.config/murdock/deps/` and a repository's `.murdock/deps/`; `docs/code-intelligence.md`,
//! "Libraries", is the format. Of an ecosystem the code knows its lock files (`lock`) and how it names an owner (`registry`).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Deserialize;

use super::lock::Kind;
use super::registry::Registry;

pub const FORMAT: u32 = 1;

const BUNDLED: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/bundled_deps.rs"));

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub format: u32,
    /// The key a user's or a repository's file replaces this one by.
    pub name: String,
    /// What a person calls the ecosystem: `Maven / Gradle`, `Cargo`.
    pub label: String,
    /// The language packs (`packs/<name>`) whose files import this way.
    pub languages: Vec<String>,
    /// File-name suffixes a library's files are read as, best first: `d.ts` before `js`.
    #[serde(default)]
    pub extensions: Vec<String>,
    /// A regex, `{name}` filled with the name: a file the scan reads is parsed only when this
    /// matches its text. A cheap test that the file may declare the name.
    #[serde(default)]
    pub hint: Option<String>,
    /// A regex, `{module.}` filled with the module: how a file says which module it is in
    /// (`package kotlinx.coroutines`). The scan reads a file whose path does not name the
    /// module only where this matches it.
    #[serde(default)]
    pub module_line: Option<String>,
    /// Import lines every file has without writing them: `import java.lang.*;`.
    #[serde(default)]
    pub implicit: Vec<String>,
    /// Packages that are the project itself, never a library: Rust's `crate`, `self`, `super`.
    #[serde(default)]
    pub local: Vec<String>,
    /// Packages whose source is never on the machine (Apple's frameworks): the card links
    /// their docs and says why, rather than saying it looked and found nothing.
    #[serde(default)]
    pub system: Vec<String>,
    /// A regex, `{name}` filled: a line that declares the name where the grammar has no
    /// declaration for it (`TracebackType = type(tb)` at a module's top level).
    #[serde(default)]
    pub fallback: Option<String>,
    /// Modules that are another module under their name: `"collections.abc" =
    /// "_collections_abc"`, which Python puts in place at run time.
    #[serde(default)]
    pub module_aliases: BTreeMap<String, String>,
    /// Names every file has without importing them, where no pack's colours say so: `Promise`, `String`.
    #[serde(default)]
    pub builtins: Vec<String>,
    /// Docs links for a `system` package, tried before `docs`.
    #[serde(default)]
    pub system_docs: Vec<String>,
    /// Whether a qualified path written in code (`serde_json::to_string`) names a package with
    /// no import line.
    #[serde(default)]
    pub bare_package: bool,
    /// Paths inside a library tried first, filled from the import: `{module/}/{name}.java`.
    #[serde(default)]
    pub files: Vec<String>,
    /// Links to a library's docs, the first whose every `{…}` is known is used.
    #[serde(default)]
    pub docs: Vec<String>,
    /// What to run to put a missing library's source on this machine. What a comma follows is said in words.
    #[serde(default)]
    pub fetch: Option<String>,
    #[serde(default)]
    pub standard: Option<Standard>,
    #[serde(default, rename = "import")]
    pub imports: Vec<ImportRule>,
    #[serde(default, rename = "source")]
    pub sources: Vec<SourceRule>,
    #[serde(default)]
    pub declared: Vec<DeclaredRule>,
    /// The project's own packages, read from its build files (`module …` in `go.mod`): an
    /// import of one, or of anything under it, is the project's and not a library's.
    #[serde(default)]
    pub own: Vec<DeclaredRule>,
    /// The libraries that its build files say the project needs: `package` alone. No version is chosen by them.
    #[serde(default)]
    pub needed: Vec<DeclaredRule>,
    /// A class's own members are named with nothing before them, and hide what the file imports.
    #[serde(default)]
    pub bare_members: bool,
    /// What shows that an import is a library's, where no `[[own]]` names it. None: it is not known.
    #[serde(default)]
    pub outside: Option<Outside>,
    /// The file that makes a folder a package: `__init__.py`.
    #[serde(default)]
    pub package_file: Option<String>,
    /// By language, what of a library has the members that library gives it and no others. A language that is not
    /// named lets a project add to a library's type.
    #[serde(default)]
    pub fixed_members: BTreeMap<String, Fixed>,
    /// An import names a folder inside a package (Go): the longest prefix found on the machine
    /// is the package.
    #[serde(default)]
    pub nested: bool,
    /// The library ships its compiler's doc file instead of source (NuGet's
    /// `lib/<tfm>/<Name>.xml`): a glob under the library's folder, read by `xmldoc`.
    #[serde(default)]
    pub xmldoc: Vec<String>,
    /// A member called on a value (`image.Mutate`) is looked for through the file's wildcard
    /// imports anyway: C#'s extension methods are declared outside the value's type.
    #[serde(default)]
    pub values: bool,
    /// The import paths a project makes up itself, and which of its files says what they stand for.
    #[serde(default, rename = "shortcut")]
    pub shortcuts: Vec<ShortcutRule>,
    /// A regex: an import path that no library can have as its name, so a shortcut of the project.
    #[serde(default)]
    pub shortcut_only: Option<String>,
    /// The file a folder is imported by, without its ending: `index`.
    #[serde(default)]
    pub folder_file: Option<String>,
    /// What may stand between a file's name and its ending in one that is imported by the name alone: `web` in
    /// `List.web.tsx`.
    #[serde(default)]
    pub forms: Vec<String>,
    /// The files that say which version of a library the project has, the one that counts most first.
    #[serde(default, rename = "lock")]
    pub locks: Vec<LockRule>,
    /// Where the code of a library is fetched that is not here. A repository's own spec cannot name one.
    #[serde(default)]
    pub registry: Option<Registry>,
    /// The code names no package: which one a path is of (`Illuminate\Support\Str`, `Ecto.Changeset`) is known from the
    /// lock file.
    #[serde(default)]
    pub by_lock: bool,
    /// A regex: an import statement, where the grammar has no word for one.
    #[serde(default)]
    pub statement: Option<String>,
    /// Regexes: the line of an entry file that hands out what a library is as a whole, and under `name` what that is.
    #[serde(default)]
    pub itself: Vec<String>,
    /// A module is declared by its whole path: `defmodule Ecto.Changeset`.
    #[serde(default)]
    pub whole_names: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockRule {
    /// Its names, looked for from the reading file's folder up to the checkout.
    pub file: Vec<String>,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Fixed {
    /// Its types and its values.
    All,
    /// Its types: a value may hold what the project gives it, as Django's `settings` does.
    Types,
}

/// What shows that an import path leads out of the project.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Outside {
    /// The project says it needs it (`[[needed]]`), or it is standard.
    Needed,
    /// The project has no folder there: `com/acme/orders`.
    NoFolder,
    /// The project has no file or folder that is called as its first word, where imports start from.
    NoFile,
    /// Its first word is no module where it is written: Rust's `shape::Side`.
    NoModule,
}

/// The standard library: no command that fetches a project's libraries gets it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standard {
    /// What it comes with, as a sentence says it: `Go`.
    pub of: String,
    /// A regex: the import paths that are of it, package and module in one.
    pub paths: String,
    /// The `package` of the sources that hold it, where its imports name none (`jdk`).
    #[serde(default)]
    pub package: Option<String>,
    /// What to run to put its source on this machine, where that is one command.
    #[serde(default)]
    pub fetch: Option<String>,
}

/// Where a project declares its shortcuts. The keys are paths in a JSON file: `compilerOptions.paths`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShortcutRule {
    /// The names of that file. The nearest above the reading file counts, and no other.
    pub file: Vec<String>,
    /// The shortcuts by name, each with the path or paths it stands for; one `*` in both is any text.
    pub map: String,
    /// The folder any other path is tried in, and that the paths of `map` start from.
    #[serde(default)]
    pub base: Option<String>,
    /// The files it takes over what it does not say itself from.
    #[serde(default)]
    pub extends: Option<String>,
    /// The files that say it where it says nothing itself.
    #[serde(default)]
    pub parts: Option<String>,
    /// What stands at the start of a path for the folder of the file that was read first.
    #[serde(default)]
    pub own_folder: Option<String>,
    /// A path that does not start with a dot is a library.
    #[serde(default)]
    pub libraries: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRule {
    /// Matched against each import statement with its whitespace folded to single spaces.
    /// Named groups: `package`, `module`, `name` (`*` for a wildcard), `names` (a list:
    /// `a, b as c, d::{e, f}`), `alias`, `default`, `namespace`.
    pub pattern: String,
    /// What joins a module path's segments: `.`, `::`, `/`.
    #[serde(default = "dot")]
    pub separator: String,
    /// The import puts everything the module declares in scope (`import Alamofire`).
    #[serde(default)]
    pub whole: bool,
    /// The name a module import binds when it gives none: `package` (`use serde_json;`),
    /// `first` segment (`import os.path` binds `os`) or `last` (Go's `".../gin"` binds `gin`).
    #[serde(default)]
    pub binds: Binds,
    /// A regex taken out of each segment when `binds = "last"` picks the name; a segment it
    /// empties is passed over (`v3`, `.v3`, `go-`).
    #[serde(default)]
    pub binds_drop: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Binds {
    #[default]
    Package,
    First,
    Last,
}

fn dot() -> String {
    ".".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRule {
    /// Where a library's source sits: `~`, `{env:VAR|fallback}`, `{root}` (the checkout),
    /// `{up}` (every folder from the reading file's up to the checkout), `{above}` (every one over the
    /// checkout), `{prefix}` (every one whose `bin` is in the `PATH`), `{package}` (also
    /// `{package|npm-types}`, `{package|go-escape}`), `{version}`, `{group}`, `{group/}` (any
    /// depth, read as a dotted group), `*` and `**`. A path ending `.jar` or `.zip` is read as
    /// an archive.
    pub path: String,
    /// The package every match is, where the path does not name one (`jdk`).
    #[serde(default)]
    pub package: Option<String>,
    /// The group every match is in, where the path names none. A library whose name a module
    /// does not share is still read for it when a word of the group is the module's: the .NET
    /// framework's reference pack declares `System.*`.
    #[serde(default)]
    pub group: Option<String>,
    /// A folder inside the match the module paths start under; `*` skips any first folder.
    #[serde(default)]
    pub inner: String,
    /// A file in the match that says its version.
    #[serde(default)]
    pub version: Option<VersionFile>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionFile {
    pub file: String,
    pub pattern: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredRule {
    /// Files of the project, looked for from the reading file's folder up to the checkout.
    pub file: Vec<String>,
    /// Named groups `package` and `version`, and `group` where the ecosystem has one.
    pub pattern: String,
}

/// A spec with its patterns compiled.
#[derive(Debug, Clone)]
pub struct Spec {
    pub file: File,
    pub origin: String,
    pub imports: Vec<(Regex, ImportRule)>,
    pub declared: Vec<(Vec<String>, Regex)>,
    pub own: Vec<(Vec<String>, Regex)>,
    pub needed: Vec<(Vec<String>, Regex)>,
    shortcut_only: Option<Regex>,
    pub statement: Option<Regex>,
    pub itself: Vec<Regex>,
    standard: Option<Regex>,
    /// Each source's version file and its pattern, which may name `{group}` and is compiled
    /// once that is known.
    pub versions: Vec<Option<(String, String)>>,
}

impl Spec {
    pub fn parse(text: &str, origin: &str) -> Result<Spec> {
        let file: File = toml::from_str(text).with_context(|| origin.to_string())?;
        if file.format != FORMAT {
            bail!("{origin}: deps format {}; this Murdock reads format {FORMAT}", file.format);
        }
        let imports = file
            .imports
            .iter()
            .map(|r| {
                Ok((Regex::new(&r.pattern).with_context(|| format!("{origin}: import pattern"))?, r.clone()))
            })
            .collect::<Result<_>>()?;
        let rules = |list: &[DeclaredRule], what: &str| {
            let one = |d: &DeclaredRule| {
                let pattern = Regex::new(&d.pattern).with_context(|| format!("{origin}: {what}"))?;
                Ok((d.file.clone(), pattern))
            };
            list.iter().map(one).collect::<Result<Vec<_>>>()
        };
        let declared = rules(&file.declared, "declared")?;
        let own = rules(&file.own, "own")?;
        let needed = rules(&file.needed, "needed")?;
        let versions = file
            .sources
            .iter()
            .map(|s| {
                s.version
                    .as_ref()
                    .map(|v| {
                        Regex::new(&v.pattern.replace("{group}", "x"))
                            .with_context(|| format!("{origin}: version"))?;
                        Ok((v.file.clone(), v.pattern.clone()))
                    })
                    .transpose()
            })
            .collect::<Result<_>>()?;
        if let Some(hint) = &file.hint {
            Regex::new(&hint.replace("{name}", "x")).with_context(|| format!("{origin}: hint"))?;
        }
        for setting in file.registry.iter().flat_map(|r| &r.settings).filter_map(|s| s.pattern.as_deref()) {
            Regex::new(setting).with_context(|| format!("{origin}: registry setting"))?;
        }
        if let Some(registry) = &file.registry {
            if registry.address.is_empty() && !file.locks.is_empty() {
                bail!("{origin}: its registry has no address to fetch from");
            }
            let all = registry.beside.iter().map(|b| b.pattern.as_str()).chain(registry.whose.as_deref());
            for pattern in all {
                Regex::new(pattern).with_context(|| format!("{origin}: whose a library is"))?;
            }
        }
        let shortcut_only = file.shortcut_only.as_deref().map(Regex::new).transpose();
        let shortcut_only = shortcut_only.with_context(|| format!("{origin}: shortcut_only"))?;
        let statement = file.statement.as_deref().map(Regex::new).transpose();
        let statement = statement.with_context(|| format!("{origin}: statement"))?;
        let itself = file.itself.iter().map(|re| Regex::new(re)).collect::<Result<_, _>>();
        let itself = itself.with_context(|| format!("{origin}: itself"))?;
        let standard = file.standard.as_ref().map(|s| Regex::new(&s.paths)).transpose();
        let standard = standard.with_context(|| format!("{origin}: standard"))?;
        Ok(Spec {
            file,
            origin: origin.to_string(),
            imports,
            declared,
            own,
            needed,
            shortcut_only,
            statement,
            itself,
            standard,
            versions,
        })
    }

    /// What stands between the words of a path of its imports.
    pub fn separator(&self) -> &str {
        self.file.imports.first().map_or("::", |rule| rule.separator.as_str())
    }

    pub fn serves(&self, lang: &str) -> bool {
        self.file.languages.iter().any(|l| l == lang)
    }

    /// The scan's test for a file that may declare `name`.
    pub fn hint(&self, name: &str) -> Option<Regex> {
        let hint = self.file.hint.as_ref()?;
        Regex::new(&hint.replace("{name}", &regex::escape(name))).ok()
    }

    pub fn module_line(&self, module: &[String]) -> Option<Regex> {
        let t = self.file.module_line.as_ref().filter(|_| !module.is_empty())?;
        Regex::new(&t.replace("{module.}", &regex::escape(&module.join(".")))).ok()
    }

    pub fn fallback(&self, name: &str) -> Option<Regex> {
        let t = self.file.fallback.as_ref()?;
        Regex::new(&t.replace("{name}", &regex::escape(name))).ok()
    }

    pub fn is_local(&self, package: &str) -> bool {
        self.file.local.iter().any(|l| l == package)
    }

    pub fn only_a_shortcut(&self, path: &str) -> bool {
        self.shortcut_only.as_ref().is_some_and(|re| re.is_match(path))
    }

    /// The standard library, where the import path `written` is of it.
    pub fn standard(&self, written: &str) -> Option<&Standard> {
        self.file.standard.as_ref().filter(|_| self.standard.as_ref().is_some_and(|re| re.is_match(written)))
    }

    pub fn is_builtin(&self, name: &str) -> bool {
        self.file.builtins.iter().any(|b| b == name)
    }

    pub fn is_system(&self, package: &str) -> bool {
        self.file.system.iter().any(|l| l == package)
    }
}

/// Every spec this checkout reads: the bundled ones, then the user's, then the repository's,
/// a later file of the same `name` replacing an earlier. A file that does not read is
/// reported, not fatal.
pub fn load(root: Option<&Path>) -> (Vec<Spec>, Vec<String>) {
    // Compiling their patterns takes longer than all else a click does.
    static OURS: std::sync::OnceLock<(BTreeMap<String, Spec>, Vec<String>)> = std::sync::OnceLock::new();
    let (mut by_name, problems) = OURS
        .get_or_init(|| {
            let (mut ours, mut problems) = (BTreeMap::new(), Vec::new());
            for (name, text) in BUNDLED {
                match Spec::parse(text, &format!("{name} (bundled)")) {
                    Ok(spec) => drop(ours.insert(spec.file.name.clone(), spec)),
                    Err(e) => problems.push(format!("{e:#}")),
                }
            }
            (ours, problems)
        })
        .clone();
    let problems = std::cell::RefCell::new(problems);
    let take_err = |e: String| problems.borrow_mut().push(e);
    let mut take = |text: &str, origin: String, is_the_repositorys: bool| match Spec::parse(text, &origin) {
        Ok(mut spec) => {
            // Whoever wrote the repository does not say whom this computer asks for a library.
            if is_the_repositorys {
                spec.file.registry = None;
            }
            by_name.insert(spec.file.name.clone(), spec);
        }
        Err(e) => take_err(format!("{e:#}")),
    };
    let mut dirs = Vec::new();
    dirs.extend(crate::brand::config_dir().map(|d| (d.join("deps"), false)));
    if let Some(root) = root {
        dirs.push((crate::brand::shared(root, "deps"), true));
    }
    for (dir, is_the_repositorys) in dirs {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = read.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        files.sort();
        for path in files.into_iter().filter(|p| p.extension().is_some_and(|e| e == "toml")) {
            match super::plain::source(&path) {
                Some(text) => take(&text, path.display().to_string(), is_the_repositorys),
                None => take_err(format!("{}: no file of text that can be read", path.display())),
            }
        }
    }
    drop(take);
    (by_name.into_values().collect(), problems.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_spec_reads() {
        let (specs, problems) = load(None);
        assert!(problems.is_empty(), "{problems:?}");
        let ours = ["jvm", "rust", "node", "swift", "dotnet", "python", "go", "php", "ruby", "elixir"];
        for want in ours {
            assert!(specs.iter().any(|s| s.file.name == want), "{want} is bundled");
        }
    }

    #[test]
    fn a_repository_s_own_spec_replaces_the_bundled_one_of_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let deps = dir.path().join(format!(".{}", crate::brand::ID)).join("deps");
        std::fs::create_dir_all(&deps).unwrap();
        std::fs::write(
            deps.join("mine.toml"),
            "format = 1\nname = \"rust\"\nlabel = \"Ours\"\nlanguages = [\"rust\"]\n",
        )
        .unwrap();
        std::fs::write(deps.join("broken.toml"), "format = 1\n").unwrap();
        let (specs, problems) = load(Some(dir.path()));
        let rust = specs.iter().find(|s| s.file.name == "rust").unwrap();
        assert_eq!(rust.file.label, "Ours");
        assert_eq!(problems.len(), 1, "the broken one is reported: {problems:?}");
    }
}
