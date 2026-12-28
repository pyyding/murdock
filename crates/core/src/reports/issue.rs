//! The address of a new issue at the public repository, with its form filled in. The forms and the
//! names of their fields are `.github/ISSUE_TEMPLATE/`.

use super::Report;
use crate::brand::NAME;
use murdock_http::urlencode;

/// GitHub refuses an address of over 8,192 bytes. Somebody who has to log in first gets it encoded once
/// more, as a part of the login page's.
pub const LONGEST: usize = 8000;
const TITLE_CHARS: usize = 100;
const CUT: &str = "\n(cut to fit in the address)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of {
    Problem,
    Idea,
}

impl Of {
    pub const ALL: [Of; 2] = [Of::Problem, Of::Idea];

    pub fn says(self) -> &'static str {
        match self {
            Of::Problem => "Report a problem",
            Of::Idea => "Suggest an idea",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Issues {
    repository: String,
}

impl Issues {
    /// The repository this build was given, or its environment.
    pub fn here() -> Option<Issues> {
        let given = std::env::var(crate::env_var!("REPOSITORY")).ok().filter(|v| !v.is_empty());
        Issues::at(&given.unwrap_or_else(|| crate::update::built::REPOSITORY.into()))
    }

    pub fn at(repository: &str) -> Option<Issues> {
        let repository = repository.trim().trim_end_matches('/');
        repository.starts_with("https://").then(|| Issues { repository: repository.into() })
    }

    /// `None` where `text` is longer than an address holds.
    pub fn form(&self, of: Of, version: &str, system: &str, text: &str) -> Option<String> {
        let form = match of {
            Of::Problem => "bug",
            Of::Idea => "idea",
        };
        let url = self.address(form, &[("version", version), ("system", system), ("what", text.trim())]);
        (urlencode(&url).len() <= LONGEST).then_some(url)
    }

    /// The form of a problem with the crash in it, cut to the part that tells most.
    pub fn crash(&self, report: &Report) -> String {
        let said = report.message.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = format!("Crash: {said}").chars().take(TITLE_CHARS).collect();
        let plus = if report.commit.is_empty() { "" } else { "+" };
        let mut url = self.address(
            "bug",
            &[
                ("title", &title),
                ("version", &format!("{}{plus}{}", report.version, report.commit)),
                ("system", &crate::about::system_of(&report.platform, &report.os, &report.arch)),
                ("what", &format!("{NAME} stopped by itself. I was ")),
                ("report", ""),
            ],
        );
        let text = format!(
            "thread {}\n{}\n\n{}",
            report.thread,
            report.message,
            from_where_it_stopped(&report.backtrace)
        );
        url.push_str(&urlencode(&fitting(text.trim_end(), LONGEST.saturating_sub(urlencode(&url).len()))));
        url
    }

    fn address(&self, form: &str, fields: &[(&str, &str)]) -> String {
        let filled = fields.iter().map(|(id, says)| format!("&{id}={}", urlencode(says)));
        format!("{}/issues/new?template={form}.yml{}", self.repository, filled.collect::<String>())
    }
}

/// Without the frames of the panic itself, which are the same in every report, and without what indents the rest.
fn from_where_it_stopped(backtrace: &str) -> String {
    let lines: Vec<&str> = backtrace.lines().map(str::trim).collect();
    let raises = |l: &&str| l.contains("core::panicking::") || l.contains("std::panicking::begin_panic");
    let after = lines.iter().rposition(raises).map_or(0, |i| i + 1);
    let is_its_place = |l: &&&str| l.starts_with("at ");
    let after = after + lines[after..].iter().take_while(is_its_place).count();
    lines[after..].join("\n")
}

/// The whole lines of `text` that take at most `room` when they are encoded twice.
fn fitting(text: &str, room: usize) -> String {
    let takes = |c: char| urlencode(&urlencode(c.encode_utf8(&mut [0; 4]))).len();
    let all = |text: &str| text.chars().map(takes).sum::<usize>();
    if all(text) <= room {
        return text.into();
    }
    let mut left = room.saturating_sub(all(CUT));
    let end = text.char_indices().find(|(_, c)| {
        let fits = takes(*c) <= left;
        left = left.saturating_sub(takes(*c));
        !fits
    });
    let (kept, rest) = text.split_at(end.map_or(text.len(), |(i, _)| i));
    let whole = if rest.starts_with('\n') { None } else { kept.rsplit_once('\n') };
    format!("{}{CUT}", whole.map_or(kept, |(lines, _)| lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMS: [(&str, &str); 2] = [
        ("bug", include_str!("../../../../.github/ISSUE_TEMPLATE/bug.yml")),
        ("idea", include_str!("../../../../.github/ISSUE_TEMPLATE/idea.yml")),
    ];

    /// GitHub leaves a field it does not know empty, without a word.
    #[test]
    fn every_field_that_is_filled_in_is_on_its_form() {
        let issues = Issues::at("https://github.com/o/r/").unwrap();
        let crash = Report::crash("0.2.0+bb8a6d7", "it broke", "main", "", &Default::default());
        let urls = [
            issues.form(Of::Problem, "0.2.0", "Linux", "It jumps").unwrap(),
            issues.form(Of::Idea, "0.2.0", "Linux", "").unwrap(),
            issues.crash(&crash),
        ];
        for url in urls {
            let (form, fields) = url
                .strip_prefix("https://github.com/o/r/issues/new?template=")
                .and_then(|rest| rest.split_once(".yml&"))
                .unwrap();
            let (_, text) = FORMS.iter().find(|(name, _)| *name == form).unwrap();
            for (id, _) in
                fields.split('&').filter_map(|f| f.split_once('=')).filter(|(id, _)| *id != "title")
            {
                assert!(text.contains(&format!("id: {id}\n")), "{form}.yml has no {id}");
            }
        }
    }

    #[test]
    fn a_build_with_no_repository_offers_nothing() {
        assert!(Issues::at("").is_none() && Issues::at("http://github.com/o/r").is_none());
    }

    #[test]
    fn what_was_written_is_never_cut() {
        let issues = Issues::at("https://github.com/o/r").unwrap();
        let new = |n| issues.form(Of::Problem, "0.2.0", "Linux", &"a".repeat(n));
        assert!(new(7000).unwrap().ends_with(&"a".repeat(7000)) && new(LONGEST).is_none());
    }

    #[test]
    fn a_crash_on_a_mac_says_so() {
        let mut report = Report::crash("0.2.0", "it broke", "main", "", &Default::default());
        (report.platform, report.os, report.arch) = ("macos".into(), "26.1".into(), "aarch64".into());
        let url = Issues::at("https://github.com/o/r").unwrap().crash(&report);
        assert!(url.contains("&system=macOS%2026.1%2C%20aarch64&"), "{url}");
    }

    #[test]
    fn a_crash_starts_at_the_frame_that_raised_it() {
        let trace = "   0: std::backtrace::Backtrace::create\n   1: core::panicking::panic_bounds_check\n             \
             at /rustc/20d/library/core/src/panicking.rs:280:5\n   2: app::list::row\n             at /app/list.rs:12:17";
        assert_eq!(from_where_it_stopped(trace), "2: app::list::row\nat /app/list.rs:12:17");
        assert_eq!(from_where_it_stopped("  0: app::list::row"), "0: app::list::row");
    }
}
