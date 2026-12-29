//! Where a library is kept on this machine: a spec's `[[source]] path` walked against the
//! disk, one folder at a time, with what each `{…}` matched kept as the library's package,
//! version and group.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;

use super::spec::SourceRule;
use crate::intel::exact::{self, Shell};

/// What the walk knows about the machine and the file being read.
#[derive(Debug, Clone)]
pub struct Ctx {
    /// The checkout.
    pub root: PathBuf,
    /// The folder of the file the name was clicked in, inside `root`.
    pub from_dir: PathBuf,
    pub home: Option<PathBuf>,
    /// What a path from `/` in a spec starts at: `/`, and a folder of its own in a test.
    pub machine: PathBuf,
    pub env: BTreeMap<String, String>,
    /// What the person's login shell said of its variables, as far as anybody asked it.
    pub shell: Shell,
    /// Where a file read out of an archive is written so an editor can open it.
    pub cache: PathBuf,
}

impl Ctx {
    pub fn new(root: &Path, from: &str) -> Ctx {
        // Above `.`, which is the checkout itself, is no folder of it.
        let from_dir =
            root.join(from).parent().filter(|dir| dir.starts_with(root)).unwrap_or(root).to_path_buf();
        Ctx {
            root: root.to_path_buf(),
            from_dir,
            home: crate::brand::home(),
            machine: crate::brand::machine(),
            env: crate::brand::believed(
                std::env::vars_os()
                    .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
                    .collect(),
            ),
            shell: match exact::shell_said() {
                Shell::Said(env) => Shell::Said(crate::brand::believed(env)),
                unsaid => unsaid,
            },
            cache: crate::brand::cache_dir().unwrap_or_else(std::env::temp_dir).join("deps"),
        }
    }

    /// Every folder from the reading file's up to the checkout, nearest first.
    pub(super) fn ups(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut at = Some(self.from_dir.as_path());
        while let Some(dir) = at {
            out.push(dir.to_path_buf());
            if dir == self.root || !dir.starts_with(&self.root) {
                break;
            }
            at = dir.parent();
        }
        if out.last().map(PathBuf::as_path) != Some(self.root.as_path()) {
            out.push(self.root.clone());
        }
        out
    }

    /// A spec's path with `~`, `{env:…}` and `{root}` filled. One string for each folder that stands for `{up}`, from the
    /// file's to the checkout, for `{above}`, over the checkout, and for `{prefix}`, whose `bin` is in the `PATH`.
    pub fn fixed(&self, template: &str) -> Vec<String> {
        let on_machine = |path: &str| match path.strip_prefix('/') {
            Some(rest) => self.machine.join(rest).display().to_string(),
            None => path.to_string(),
        };
        let mut t = on_machine(template);
        while let Some(start) = t.find("{env:") {
            let Some(len) = t[start..].find('}') else { break };
            let inner = &t[start + 5..start + len];
            let (var, fallback) = inner.split_once('|').unwrap_or((inner, ""));
            let value =
                self.env.get(var).filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| on_machine(fallback));
            t.replace_range(start..=start + len, &value);
        }
        if let Some(rest) = t.strip_prefix("~/") {
            let Some(home) = &self.home else { return Vec::new() };
            t = format!("{}/{rest}", home.display());
        }
        t = t.replace("{root}", &self.root.display().to_string());
        if t.contains("{up}") {
            return self.ups().iter().map(|d| t.replace("{up}", &d.display().to_string())).collect();
        }
        let each = |name: &str, folders: &mut dyn Iterator<Item = PathBuf>| -> Vec<String> {
            folders.map(|d| t.replace(name, d.display().to_string().trim_end_matches('/'))).collect()
        };
        if t.contains("{above}") {
            return each("{above}", &mut self.root.ancestors().skip(1).map(Path::to_path_buf));
        }
        if t.contains("{prefix}") {
            let all = self.env.get("PATH").map(|path| std::env::split_paths(path).collect::<Vec<_>>());
            let is_one = |bin: &PathBuf| bin.is_absolute() && bin.ends_with("bin");
            let all = all.into_iter().flatten().filter(is_one);
            return each("{prefix}", &mut all.filter_map(|bin| Some(bin.parent()?.to_path_buf())));
        }
        vec![t]
    }
}

/// A library found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub path: PathBuf,
    pub archive: bool,
    pub package: String,
    pub version: Option<String>,
    pub group: Option<String>,
    pub inner: String,
    /// It was fetched by the lock file (`library`).
    pub fetched: Option<super::library::Fetched>,
}

/// Folders a walk may list before it gives up: a Maven repository walked for any package is
/// tens of thousands, and this is a click, not a crawl.
const BUDGET: usize = 60_000;

/// `{package}` in a path, transformed the way the ecosystem stores it on disk.
pub(super) fn transformed(package: &str, how: &str) -> Option<String> {
    match how {
        // `@scope/pkg`'s typings are `@types/scope__pkg`.
        "npm-types" => Some(match package.strip_prefix('@') {
            Some(scoped) => scoped.replacen('/', "__", 1),
            None => package.to_string(),
        }),
        // The module cache writes an upper-case letter as `!` and the letter.
        "go-escape" => Some(package.chars().fold(String::new(), |mut s, c| {
            if c.is_ascii_uppercase() {
                s.push('!');
                s.push(c.to_ascii_lowercase());
            } else {
                s.push(c);
            }
            s
        })),
        _ => None,
    }
}

/// A source's `package` with the wanted package written into it.
pub fn fill(template: &str, package: Option<&str>) -> String {
    let Some(p) = package else { return template.to_string() };
    let mut out = template.replace("{package}", p);
    while let Some(start) = out.find("{package|") {
        let Some(len) = out[start..].find('}') else { break };
        let how = out[start + 9..start + len].to_string();
        out.replace_range(start..=start + len, &transformed(p, &how).unwrap_or_else(|| p.to_string()));
    }
    out
}

/// Lower-case, with `-` and `_` the same: a crate is `tree-sitter` on disk and `tree_sitter`
/// in a `use`.
pub fn fold(s: &str) -> String {
    s.to_lowercase().replace('-', "_")
}

fn fold_pattern(s: &str) -> String {
    let mut out = String::from("(?i:");
    for c in s.chars() {
        match c {
            '-' | '_' => out.push_str("[-_]"),
            c => out.push_str(&regex::escape(&c.to_string())),
        }
    }
    out.push(')');
    out
}

#[derive(Debug, Clone, Default)]
struct Caps {
    package: Option<String>,
    version: Option<String>,
    group: Option<String>,
}

enum Seg {
    Lit(String),
    /// `**` or `{group/}`: any depth, the second kept as the group.
    Deep(bool),
    Pat(String),
}

/// Every place `rule` finds a library, `package` being the one wanted (`None`: any).
pub fn locate(ctx: &Ctx, rule: &SourceRule, package: Option<&str>) -> Vec<Root> {
    let mut out = Vec::new();
    let mut budget = BUDGET;
    for path in ctx.fixed(&rule.path) {
        let mut path = path;
        // A package the path names through a transform is written in literally; so is one
        // with a `/` in it (`@scope/pkg`), which spans folders.
        if let Some(start) = path.find("{package|") {
            let end = start + path[start..].find('}').unwrap_or(0);
            let how = path[start + 9..end].to_string();
            let Some(lit) = package.and_then(|p| transformed(p, &how)) else { continue };
            path.replace_range(start..=end, &lit);
        }
        if let Some(p) = package.filter(|p| p.contains('/')) {
            path = path.replace("{package}", p);
        }
        let path = path.replace("{group/}", "{group…}");
        let segs: Vec<Seg> = path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| match s {
                "**" => Seg::Deep(false),
                "{group…}" => Seg::Deep(true),
                s if s.contains('*') || s.contains('{') => Seg::Pat(s.to_string()),
                s => Seg::Lit(s.to_string()),
            })
            .collect();
        let start = if path.starts_with('/') { PathBuf::from("/") } else { ctx.root.clone() };
        let caps = Caps { package: rule.package.clone().filter(|p| !p.contains('{')), ..Caps::default() };
        walk(&start, &segs, caps, package, &mut budget, &mut |at, caps| {
            let archive = at.is_file()
                && at
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("jar") || e.eq_ignore_ascii_case("zip"));
            // A folder, an archive, or one file that is the whole module (Python's
            // `datetime.py`).
            if !archive && !at.exists() {
                return;
            }
            // A fixed package is the spec's (`jdk`); one written with the wanted package in it
            // names a typing (`@types/{package|npm-types}`), which is what the card should say.
            let fixed = rule.package.as_deref().map(|p| fill(p, package));
            let found = fixed
                .clone()
                .or_else(|| caps.package.clone())
                .or_else(|| package.map(str::to_string))
                .unwrap_or_default();
            if let (Some(want), Some(p)) = (package, rule.package.as_deref())
                && !p.contains("{package")
                && fold(want) != fold(&found)
            {
                return;
            }
            out.push(Root {
                path: at.to_path_buf(),
                archive,
                package: found,
                version: caps.version.clone(),
                group: caps.group.clone().or_else(|| rule.group.clone()),
                inner: rule.inner.clone(),
                fetched: None,
            });
        });
    }
    out
}

/// Every folder under `dir` that `segs` matches, in the order a depth-first walk meets them, with
/// a stack in place of recursion so a deep tree cannot overflow it. A `Subdirs` waits beneath the
/// walk zero folders deep, so the budget is spent in the same order as recursion would.
fn walk(
    dir: &Path,
    segs: &[Seg],
    caps: Caps,
    want: Option<&str>,
    budget: &mut usize,
    hit: &mut dyn FnMut(&Path, &Caps),
) {
    enum Step<'s> {
        Walk(PathBuf, &'s [Seg], Caps),
        /// The folders under this one, each walked with the same `**` and the rest after it.
        Subdirs(PathBuf, &'s [Seg], Caps, bool),
    }
    let mut todo = vec![Step::Walk(dir.to_path_buf(), segs, caps)];
    while let Some(step) = todo.pop() {
        let (dir, segs, caps) = match step {
            Step::Walk(dir, segs, caps) => (dir, segs, caps),
            Step::Subdirs(dir, segs, caps, group) => {
                for name in subdirs(&dir, budget).into_iter().rev() {
                    let mut caps = caps.clone();
                    if group {
                        caps.group = Some(match caps.group {
                            Some(g) => format!("{g}.{name}"),
                            None => name.clone(),
                        });
                    }
                    todo.push(Step::Walk(dir.join(&name), segs, caps));
                }
                continue;
            }
        };
        if *budget == 0 {
            continue;
        }
        let Some((seg, rest)) = segs.split_first() else {
            hit(&dir, &caps);
            continue;
        };
        match seg {
            Seg::Lit(s) => {
                let next = dir.join(s);
                if (rest.is_empty() || next.is_dir()) && next.exists() {
                    todo.push(Step::Walk(next, rest, caps));
                }
            }
            Seg::Deep(group) => {
                // Zero folders deep first, then every folder under this one with the same rest.
                todo.push(Step::Subdirs(dir.clone(), segs, caps.clone(), *group));
                todo.push(Step::Walk(dir, rest, caps));
            }
            Seg::Pat(p) => {
                let Some(re) = compile(p, &caps, want) else { continue };
                let Ok(read) = std::fs::read_dir(&dir) else { continue };
                *budget = budget.saturating_sub(1);
                let mut names: Vec<String> = read
                    .filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                for name in names.into_iter().rev() {
                    let Some(m) = re.captures(&name) else { continue };
                    let mut caps = caps.clone();
                    if let Some(p) = m.name("package") {
                        caps.package = Some(p.as_str().to_string());
                    }
                    if let Some(v) = m.name("version") {
                        caps.version = Some(v.as_str().to_string());
                    }
                    if let Some(g) = m.name("group") {
                        caps.group = Some(g.as_str().to_string());
                    }
                    todo.push(Step::Walk(dir.join(&name), rest, caps));
                }
            }
        }
    }
}

fn subdirs(dir: &Path, budget: &mut usize) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    *budget = budget.saturating_sub(1);
    let mut out: Vec<String> = read
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    out.sort();
    out
}

/// One folder name of a path as a regex. A `{…}` already matched higher up is written in as
/// what it matched, so `{package}-{version}-sources.jar` under `{package}/{version}/` names
/// the same artifact.
fn compile(seg: &str, caps: &Caps, want: Option<&str>) -> Option<Regex> {
    let mut out = String::from("^");
    let mut rest = seg;
    let mut seen = (false, false, false);
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("{package}") {
            match (&caps.package, want) {
                (Some(p), _) => out.push_str(&fold_pattern(p)),
                (None, Some(w)) if !seen.0 => out.push_str(&format!("(?P<package>{})", fold_pattern(w))),
                (None, None) if !seen.0 => out.push_str("(?P<package>.+?)"),
                _ => out.push_str(".+?"),
            }
            seen.0 = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("{version}") {
            match &caps.version {
                Some(v) => out.push_str(&regex::escape(v)),
                None if !seen.1 => out.push_str(r"(?P<version>v?\d[^/]*?)"),
                None => out.push_str(r"v?\d[^/]*?"),
            }
            seen.1 = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("{group}") {
            match &caps.group {
                Some(g) => out.push_str(&regex::escape(g)),
                None if !seen.2 => out.push_str("(?P<group>[^/]+?)"),
                None => out.push_str("[^/]+?"),
            }
            seen.2 = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix('*') {
            out.push_str("[^/]*?");
            rest = r;
        } else {
            let c = rest.chars().next()?;
            out.push_str(&regex::escape(&c.to_string()));
            rest = &rest[c.len_utf8()..];
        }
    }
    out.push('$');
    Regex::new(&out).ok()
}

/// The first existing path matching `path`, whose folders may hold `*` (`../werkzeug-*.dist-info`),
/// matched without regard to case. `..` takes off the folder before it.
pub fn glob_first(path: &Path) -> Option<PathBuf> {
    glob_all(path).into_iter().next()
}

/// Every path a glob of `*` segments matches, in name order.
pub fn glob_all(path: &Path) -> Vec<PathBuf> {
    let mut parts: Vec<String> = Vec::new();
    let absolute = path.is_absolute();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    let mut at = vec![PathBuf::from(if absolute { "/" } else { "." })];
    for part in &parts {
        let mut next = Vec::new();
        for dir in &at {
            if !part.contains('*') {
                let p = dir.join(part);
                if p.exists() {
                    next.push(p);
                }
                continue;
            }
            let pattern = format!("(?i)^{}$", regex::escape(part).replace(r"\*", ".*"));
            let Ok(re) = Regex::new(&pattern) else { return Vec::new() };
            let Ok(read) = std::fs::read_dir(dir) else { continue };
            let mut names: Vec<String> =
                read.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            next.extend(names.into_iter().filter(|n| re.is_match(n)).map(|n| dir.join(n)));
        }
        at = next;
    }
    at
}

/// What a version that comes before its release is called, the earliest first.
const BEFORE: [&[&str]; 6] = [
    &["dev", "snapshot", "nightly", "canary"],
    &["alpha", "a"],
    &["beta", "b"],
    &["milestone", "m"],
    &["pre", "preview", "next"],
    &["rc", "cr", "c"],
];

/// Whether a part is before the release, its end or one of its own, then the part.
pub type VersionKey = Vec<(u8, u64, String)>;

/// To sort by the numbers in the version: `1.10.0` above `1.9.2`, and above its own `1.10.0-rc1`.
pub fn version_key(v: &str) -> VersionKey {
    const EARLIER: u8 = 0;
    const END: u8 = 1;
    const PART: u8 = 2;
    let mut key = Vec::new();
    for part in v.split(|c: char| !c.is_ascii_alphanumeric()) {
        let (number, rest) =
            part.split_at(part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len());
        let word = rest.trim_end_matches(|c: char| c.is_ascii_digit());
        let after = &rest[word.len()..];
        let word = word.to_ascii_lowercase();
        // `1.0b1` is a beta, and `1.0.2b` a release.
        let is_one = !word.is_empty() && (word.len() > 1 || !after.is_empty());
        let Some(at) = BEFORE.iter().position(|all| is_one && all.contains(&word.as_str())) else {
            key.push((PART, number.parse().unwrap_or(0), rest.to_string()));
            continue;
        };
        if !number.is_empty() {
            key.push((PART, number.parse().unwrap_or(0), String::new()));
        }
        key.push((EARLIER, at as u64, String::new()));
        if !after.is_empty() {
            key.push((PART, after.parse().unwrap_or(0), String::new()));
        }
    }
    key.push((END, 0, String::new()));
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(root: &Path) -> Ctx {
        Ctx {
            root: root.join("repo"),
            from_dir: root.join("repo/web/src"),
            home: Some(root.join("home")),
            machine: root.join("machine"),
            env: BTreeMap::new(),
            shell: Default::default(),
            cache: root.join("cache"),
        }
    }

    fn rule(path: &str) -> SourceRule {
        SourceRule { path: path.into(), package: None, inner: String::new(), version: None, group: None }
    }

    /// GitHub's machine has a JDK in `/usr/lib/jvm`, and two tests found it there.
    #[test]
    fn a_path_of_the_machine_is_the_machine_s_and_in_a_test_the_test_s_own() {
        let at =
            |machine: &str, path: &str| Ctx { machine: machine.into(), ..ctx(Path::new("/x")) }.fixed(path);
        for path in ["/usr/lib/jvm/*/lib/src.zip", "{env:JAVA_HOME|/usr/lib/jvm/*}/lib/src.zip"] {
            assert_eq!(at("/", path), ["/usr/lib/jvm/*/lib/src.zip"]);
            assert_eq!(at("/x/machine", path), ["/x/machine/usr/lib/jvm/*/lib/src.zip"]);
        }
        let ctx = Ctx::new(Path::new("/x"), "a.java");
        assert_ne!(ctx.machine, Path::new("/"));
        assert_eq!(ctx.env.get("PATH"), None, "nor is a variable believed that names a place of the machine");
    }

    #[test]
    fn a_gradle_cache_names_the_package_version_and_group_of_each_jar() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("home/.gradle/caches/modules-2/files-2.1/com.google.code.gson/gson/2.10.1/abc123/gson-2.10.1-sources.jar");
        std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
        std::fs::write(&jar, b"").unwrap();
        // The class jar beside it is not a source.
        std::fs::write(jar.with_file_name("gson-2.10.1.jar"), b"").unwrap();
        let r = rule(
            "{env:GRADLE_USER_HOME|~/.gradle}/caches/modules-2/files-2.1/{group}/{package}/{version}/*/{package}-{version}-sources.jar",
        );
        let found = locate(&ctx(dir.path()), &r, None);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].package, "gson");
        assert_eq!(found[0].version.as_deref(), Some("2.10.1"));
        assert_eq!(found[0].group.as_deref(), Some("com.google.code.gson"));
        assert!(found[0].archive);
        assert!(locate(&ctx(dir.path()), &r, Some("guava")).is_empty(), "only the package asked for");
    }

    #[test]
    fn a_maven_group_is_read_off_any_depth_of_folders() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join(
            "home/.m2/repository/org/apache/commons/commons-lang3/3.14.0/commons-lang3-3.14.0-sources.jar",
        );
        std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
        std::fs::write(&jar, b"").unwrap();
        let r = rule("~/.m2/repository/{group/}/{package}/{version}/{package}-{version}-sources.jar");
        let found = locate(&ctx(dir.path()), &r, Some("commons-lang3"));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].group.as_deref(), Some("org.apache.commons"));
        assert_eq!(found[0].version.as_deref(), Some("3.14.0"));
    }

    #[test]
    fn a_crate_is_found_however_its_name_is_spelt() {
        let dir = tempfile::tempdir().unwrap();
        for v in ["tree-sitter-0.25.1", "tree-sitter-0.27.0", "tree-sitter-highlight-0.27.0"] {
            std::fs::create_dir_all(dir.path().join("home/.cargo/registry/src/index.crates.io-1/").join(v))
                .unwrap();
        }
        let r = rule("{env:CARGO_HOME|~/.cargo}/registry/src/*/{package}-{version}");
        let mut found = locate(&ctx(dir.path()), &r, Some("tree_sitter"));
        found.sort_by_key(|r| r.version.clone());
        let versions: Vec<_> = found.iter().map(|r| r.version.clone().unwrap()).collect();
        assert_eq!(versions, ["0.25.1", "0.27.0"], "and not tree-sitter-highlight");
    }

    #[test]
    fn node_modules_is_looked_for_from_the_file_up() {
        let dir = tempfile::tempdir().unwrap();
        let near = dir.path().join("repo/web/node_modules/@stripe/stripe-js");
        let far = dir.path().join("repo/node_modules/@stripe/stripe-js");
        let types = dir.path().join("repo/node_modules/@types/stripe__stripe-js");
        for d in [&near, &far, &types] {
            std::fs::create_dir_all(d).unwrap();
        }
        let found = locate(&ctx(dir.path()), &rule("{up}/node_modules/{package}"), Some("@stripe/stripe-js"));
        assert_eq!(found.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), [near, far]);
        let typed = locate(
            &ctx(dir.path()),
            &rule("{up}/node_modules/@types/{package|npm-types}"),
            Some("@stripe/stripe-js"),
        );
        assert_eq!(typed.len(), 1);
    }

    #[test]
    fn versions_sort_by_their_numbers() {
        let rising = [
            "0.3",
            "1.9.2",
            "1.10.0-dev",
            "1.10.0-alpha2",
            "1.10.0b1",
            "1.10.0-beta.2",
            "1.10.0-M3",
            "1.10.0rc1",
            "1.10.0-rc2",
            "1.10.0-rc10",
            "1.10.0",
            "1.10.0.1",
            "1.10.0a",
            "1.10.1-jre",
            "1.10.2",
        ];
        for pair in rising.windows(2) {
            assert!(version_key(pair[0]) < version_key(pair[1]), "{pair:?}");
        }
    }

    proptest::proptest! {
        /// Law: versions sort by their numbers, and what comes before a release by any name sorts under it and
        /// over every release before it.
        #[test]
        fn a_release_is_after_its_candidates_and_before_the_next(
            a in proptest::array::uniform3(0u64..12),
            b in proptest::array::uniform3(0u64..12),
            word in proptest::sample::select(BEFORE.concat()),
            n in 1u64..20,
            sep in "[-.]?",
        ) {
            let said = |v: [u64; 3]| format!("{}.{}.{}", v[0], v[1], v[2]);
            let key = |v: &str| version_key(v);
            proptest::prop_assert_eq!(key(&said(a)).cmp(&key(&said(b))), a.cmp(&b));
            let early = format!("{}{sep}{word}{n}", said(a));
            proptest::prop_assert!(key(&early) < key(&said(a)), "{early}");
            proptest::prop_assert!(key(&early) < key(&format!("{}{sep}{word}{}", said(a), n + 1)), "{early}");
            if b < a {
                proptest::prop_assert!(key(&said(b)) < key(&early), "{early}");
            }
        }
    }
}
