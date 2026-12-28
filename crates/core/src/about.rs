//! What this build is, for `version`, About, reports and updates alike. The number is
//! `update::built::VERSION`; the commit and the time come from the program, since core is not built
//! again for a commit.

use crate::brand::NAME;
use crate::update::built;

#[derive(Debug, Clone, Copy)]
pub struct Build {
    pub commit: &'static str,
    pub edited: bool,
    pub at: &'static str,
}

pub type Fact = (&'static str, String);

impl Build {
    /// `0.1.0+bb8a6d7`, `-dirty` after it when tracked files differed from that commit.
    pub fn version(&self) -> String {
        match self.commit {
            "" => built::VERSION.into(),
            sha => format!("{}+{sha}{}", built::VERSION, if self.edited { "-dirty" } else { "" }),
        }
    }

    /// Reads the system's name from a file, so never while drawing.
    pub fn facts(&self) -> Vec<Fact> {
        self.facts_of(built::RELEASE, &system())
    }

    fn facts_of(&self, release: bool, system: &str) -> Vec<Fact> {
        let kind = if release { "a release" } else { "your own build" };
        let commit = (!self.commit.is_empty()).then(|| {
            format!("{}{}", self.commit, if self.edited { ", with uncommitted changes" } else { "" })
        });
        let at = self.at.parse().ok().and_then(|s| chrono::DateTime::from_timestamp(s, 0));
        [
            ("Version", Some(format!("{}, {kind}", built::VERSION))),
            ("Commit", commit),
            ("Built", at.map(|at| at.format("%Y-%m-%d %H:%M UTC").to_string())),
            ("System", Some(system.into())),
        ]
        .into_iter()
        .filter_map(|(name, says)| Some((name, says?)))
        .collect()
    }
}

pub fn text(facts: &[Fact]) -> String {
    let lines = facts.iter().map(|(name, says)| format!("\n{name}: {says}"));
    std::iter::once(NAME.to_string()).chain(lines).collect()
}

pub fn system() -> String {
    system_of(std::env::consts::OS, &crate::reports::os_version(), std::env::consts::ARCH)
}

/// A Mac's version is a number alone, and a Linux names itself.
pub fn system_of(platform: &str, os: &str, arch: &str) -> String {
    let mac = if platform == "macos" { "macOS " } else { "" };
    format!("{mac}{os}, {arch}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bug_report_says_which_build_it_was() {
        let build = Build { commit: "bb8a6d7", edited: true, at: "1792325043" };
        assert_eq!(build.version(), format!("{}+bb8a6d7-dirty", built::VERSION));
        assert_eq!(
            text(&build.facts_of(false, "Ubuntu 24.04.1 LTS, x86_64")),
            format!(
                "{NAME}\nVersion: {}, your own build\nCommit: bb8a6d7, with uncommitted changes\n\
                 Built: 2026-10-18 12:04 UTC\nSystem: Ubuntu 24.04.1 LTS, x86_64",
                built::VERSION
            )
        );
    }

    #[test]
    fn a_build_from_a_source_archive_names_no_commit() {
        let build = Build { commit: "", edited: false, at: "1792325043" };
        assert_eq!(build.version(), built::VERSION);
        let names: Vec<&str> = build.facts_of(true, "macOS 26.1, aarch64").iter().map(|f| f.0).collect();
        assert_eq!(names, ["Version", "Built", "System"]);
    }
}
