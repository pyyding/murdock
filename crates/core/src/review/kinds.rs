use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::Deserialize;

use super::{Diff, LineKind};
use crate::intel::deps::plain;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Code,
    Tests,
    Evals,
    Docs,
    Config,
    Generated,
}

impl Kind {
    pub const ALL: [Kind; 6] =
        [Kind::Code, Kind::Tests, Kind::Evals, Kind::Docs, Kind::Config, Kind::Generated];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Code => "Code",
            Kind::Tests => "Tests",
            Kind::Evals => "Evals",
            Kind::Docs => "Docs",
            Kind::Config => "Config",
            Kind::Generated => "Generated",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Code => "code",
            Kind::Tests => "tests",
            Kind::Evals => "evals",
            Kind::Docs => "docs",
            Kind::Config => "config",
            Kind::Generated => "generated",
        }
    }

    pub fn parse(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == key)
    }
}

pub fn path(root: &Path) -> PathBuf {
    crate::brand::shared(root, "kinds.toml")
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    code: Vec<String>,
    #[serde(default)]
    tests: Vec<String>,
    #[serde(default)]
    evals: Vec<String>,
    #[serde(default)]
    docs: Vec<String>,
    #[serde(default)]
    config: Vec<String>,
    #[serde(default)]
    generated: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Rules {
    overrides: Vec<(Kind, GlobSet)>,
}

impl Rules {
    pub fn load(root: &Path) -> Result<Self> {
        let at = path(root);
        match plain::text(&at) {
            Ok(text) => Self::parse(&text).with_context(|| format!("reading {}", at.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", at.display())),
        }
    }

    pub fn load_or_default(root: &Path) -> Self {
        Self::load(root).unwrap_or_else(|e| {
            tracing::warn!(target: "murdock::kinds", "{e:#}");
            Self::default()
        })
    }

    pub fn parse(text: &str) -> Result<Self> {
        let f: File = toml::from_str(text)?;
        let lists = [
            (Kind::Code, f.code),
            (Kind::Tests, f.tests),
            (Kind::Evals, f.evals),
            (Kind::Docs, f.docs),
            (Kind::Config, f.config),
            (Kind::Generated, f.generated),
        ];
        let mut overrides = Vec::new();
        for (kind, globs) in lists {
            if globs.is_empty() {
                continue;
            }
            let mut set = GlobSetBuilder::new();
            for g in &globs {
                set.add(Glob::new(g).with_context(|| format!("{} glob `{g}`", kind.key()))?);
            }
            overrides.push((kind, set.build()?));
        }
        Ok(Self { overrides })
    }

    pub fn kind_of(&self, path: &str) -> Kind {
        self.overrides
            .iter()
            .find(|(_, set)| set.is_match(path))
            .map_or_else(|| default_kind(path), |(kind, _)| *kind)
    }
}

fn default_kind(path: &str) -> Kind {
    let lower = path.to_ascii_lowercase();
    let dirs: Vec<&str> = lower.split('/').collect();
    let (name, dirs) = dirs.split_last().map_or(("", &[][..]), |(n, d)| (*n, d));
    let in_dir = |names: &[&str]| dirs.iter().any(|d| names.contains(d));

    let generated_dir = dirs.iter().any(|d| d.starts_with("generated-") || d.starts_with("generated_"));
    if is_generated(name) || generated_dir || in_dir(&["generated", "__generated__", "dist", "vendor"]) {
        return Kind::Generated;
    }
    if in_dir(&["evals", "eval"]) || name.contains(".eval.") {
        return Kind::Evals;
    }
    if in_dir(&[
        "tests",
        "test",
        "__tests__",
        "__mocks__",
        "spec",
        "e2e",
        "testdata",
        "fixtures",
        "__snapshots__",
    ]) || is_test_file(name)
        || is_camel_test(path.rsplit('/').next().unwrap_or(path))
    {
        return Kind::Tests;
    }
    let stem = name.split('.').next().unwrap_or(name);
    let doc_named = matches!(
        stem,
        "license" | "licence" | "readme" | "changelog" | "contributing" | "authors" | "notice" | "copying"
    ) || stem.starts_with("license-")
        || stem.starts_with("licence-");
    if in_dir(&["docs", "doc"])
        || [".md", ".mdx", ".rst", ".adoc"].iter().any(|e| name.ends_with(e))
        || doc_named
    {
        return Kind::Docs;
    }
    if is_config(name, dirs) {
        return Kind::Config;
    }
    Kind::Code
}

fn is_generated(name: &str) -> bool {
    const LOCKS: [&str; 11] = [
        "cargo.lock",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "bun.lockb",
        "gemfile.lock",
        "poetry.lock",
        "composer.lock",
        "go.sum",
        "uv.lock",
        "flake.lock",
    ];
    LOCKS.contains(&name)
        || name.contains(".generated.")
        || name.contains(".min.")
        || name.ends_with(".pb.go")
        || name.ends_with("_pb2.py")
        || name.ends_with(".snap")
}

fn is_camel_test(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    ["Test", "Tests", "Spec", "Specs"].iter().any(|suffix| {
        stem.strip_suffix(suffix)
            .is_some_and(|head| head.ends_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()))
    })
}

fn is_test_file(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    name.contains(".test.")
        || name.contains(".spec.")
        || stem.ends_with("_test")
        || stem.ends_with("_spec")
        || stem.starts_with("test_")
}

fn is_config(name: &str, dirs: &[&str]) -> bool {
    const NAMED: [&str; 12] = [
        "package.json",
        "angular.json",
        "dockerfile",
        "makefile",
        "justfile",
        "docker-compose.yml",
        ".gitignore",
        ".gitattributes",
        ".editorconfig",
        ".npmrc",
        ".nvmrc",
        "bitbucket-pipelines.yml",
    ];
    let ci = [".github", ".circleci", ".gitlab", ".husky", ".vscode", ".idea"];
    NAMED.contains(&name)
        || dirs.iter().any(|d| ci.contains(d) || d.strip_prefix('.') == Some(crate::brand::ID))
        || [".toml", ".yml", ".yaml", ".ini", ".cfg", ".properties", ".gradle", ".gradle.kts", ".env"]
            .iter()
            .any(|e| name.ends_with(e))
        || name.starts_with(".env")
        || name.starts_with("tsconfig")
        || name.starts_with(".eslintrc")
        || name.starts_with(".prettierrc")
        || name.contains(".config.")
        || name == "pom.xml"
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

pub fn split(diff: &Diff, rules: &Rules) -> Vec<(Kind, Count)> {
    let mut counts = [Count::default(); Kind::ALL.len()];
    for f in &diff.files {
        let c = &mut counts[rules.kind_of(&f.path) as usize];
        c.files += 1;
        c.added += f.lines_of(LineKind::Added);
        c.removed += f.lines_of(LineKind::Removed);
    }
    Kind::ALL.into_iter().zip(counts).filter(|(_, c)| c.files > 0).collect()
}

pub fn only(diff: &Diff, rules: &Rules, kind: Kind) -> Diff {
    Diff {
        scope: diff.scope.clone(),
        files: diff.files.iter().filter(|f| rules.kind_of(&f.path) == kind).cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_counts_at_its_place_in_the_reading_order() {
        for (i, k) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(k as usize, i, "{k:?}");
        }
    }

    fn kind(path: &str) -> Kind {
        Rules::default().kind_of(path)
    }

    #[test]
    fn defaults_read_the_usual_layouts() {
        assert_eq!(kind("crates/core/src/review/mod.rs"), Kind::Code);
        assert_eq!(kind(".env.example"), Kind::Config);
        assert_eq!(kind("app/build.gradle.kts"), Kind::Config);
        assert_eq!(kind("web/src/__mocks__/api.ts"), Kind::Tests);
        assert_eq!(kind("src/Latest.java"), Kind::Code);
        assert_eq!(kind("src/licenses.rs"), Kind::Code);
        assert_eq!(kind("CHANGELOG"), Kind::Docs);
        assert_eq!(kind("crates/core/tests/stack.rs"), Kind::Tests);
        assert_eq!(kind("src/app/user.service.spec.ts"), Kind::Tests);
        assert_eq!(kind("pkg/merge_test.go"), Kind::Tests);
        assert_eq!(kind("src/test/java/com/x/UserServiceTest.java"), Kind::Tests);
        assert_eq!(kind("tests/test_api.py"), Kind::Tests);
        assert_eq!(kind("evals/review/cases.json"), Kind::Evals);
        assert_eq!(kind("evals/tests/runner.ts"), Kind::Evals);
        assert_eq!(kind("src/prompt.eval.ts"), Kind::Evals);
        assert_eq!(kind("docs/stack-merge.md"), Kind::Docs);
        assert_eq!(kind("README.md"), Kind::Docs);
        assert_eq!(kind("Cargo.toml"), Kind::Config);
        assert_eq!(kind(".github/workflows/ci.yml"), Kind::Config);
        assert_eq!(kind("tsconfig.app.json"), Kind::Config);
        assert_eq!(kind(".murdock/kinds.toml"), Kind::Config);
        assert_eq!(kind("Cargo.lock"), Kind::Generated);
        assert_eq!(kind("tests/fixtures/pnpm-lock.yaml"), Kind::Generated);
        assert_eq!(kind("src/api.generated.ts"), Kind::Generated);
        assert_eq!(kind("app/src/testDemo/kotlin/NiaAppStateTest.kt"), Kind::Tests);
        assert_eq!(kind("Tests/ParserSpec.swift"), Kind::Tests);
        assert_eq!(kind("src/Services/OrderServiceTests.cs"), Kind::Tests);
        assert_eq!(kind("src/feed/Latest.kt"), Kind::Code, "a word ending in test is not a test");
        assert_eq!(kind("packages/front/src/generated-metadata/graphql.ts"), Kind::Generated);
        assert_eq!(kind("src/generated_api/client.ts"), Kind::Generated);
        assert_eq!(kind("src/generatedThings.ts"), Kind::Code, "a file named so is not a folder");
    }

    #[test]
    fn the_repositorys_globs_come_before_the_defaults() {
        let rules = Rules::parse("evals = [\"bench/**\"]\ncode = [\"tests/support.rs\"]\n").unwrap();
        assert_eq!(rules.kind_of("bench/cases/a.json"), Kind::Evals);
        assert_eq!(rules.kind_of("tests/support.rs"), Kind::Code);
        assert_eq!(rules.kind_of("tests/other.rs"), Kind::Tests);
    }

    #[test]
    fn a_bad_glob_or_key_is_an_error() {
        assert!(Rules::parse("tests = [\"a/[\"]").is_err());
        assert!(Rules::parse("benches = [\"b/**\"]").is_err());
    }

    #[test]
    fn split_counts_lines_by_kind_in_reading_order() {
        let diff = super::super::parse(
            "diff --git a/tests/a.rs b/tests/a.rs\n--- a/tests/a.rs\n+++ b/tests/a.rs\n@@ -1 +1,2 @@\n x\n+y\n\
             diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1 @@\n-x\n-y\n+z\n",
            super::super::Scope::Staged,
        );
        let s = split(&diff, &Rules::default());
        assert_eq!(
            s,
            vec![
                (Kind::Code, Count { files: 1, added: 1, removed: 2 }),
                (Kind::Tests, Count { files: 1, added: 1, removed: 0 }),
            ]
        );
        assert_eq!(only(&diff, &Rules::default(), Kind::Tests).files[0].path, "tests/a.rs");
    }
}
