use semver::Version;
use serde::{Deserialize, Serialize};

pub const KEPT: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub version: Version,
    pub notes: Vec<String>,
}

include!(concat!(env!("OUT_DIR"), "/release_notes.rs"));

pub fn bundled() -> &'static [News] {
    static NEWS: std::sync::LazyLock<Vec<News>> = std::sync::LazyLock::new(|| {
        let mut all = collect(NOTES.iter().copied());
        if let Ok(here) = super::built::VERSION.parse::<Version>() {
            all.retain(|n| n.version <= here);
        }
        all
    });
    &NEWS
}

pub fn collect<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<News> {
    let mut all: Vec<News> = files
        .into_iter()
        .filter_map(|(name, text)| Some(News { version: name.parse().ok()?, notes: notes(text) }))
        .collect();
    all.sort_by(|a, b| b.version.cmp(&a.version));
    all
}

fn notes(text: &str) -> Vec<String> {
    let (mut bullets, mut lines, mut comment, mut open) = (Vec::<String>::new(), Vec::new(), false, false);
    for line in text.lines().map(str::trim) {
        if comment || line.starts_with("<!--") {
            comment = !line.ends_with("-->");
            open = false;
        } else if line.is_empty() || line.starts_with('#') {
            open = false;
        } else if let Some(bullet) = line.strip_prefix("- ") {
            bullets.push(bullet.trim().to_string());
            open = true;
        } else if open {
            let last = bullets.last_mut().expect("a bullet is open");
            last.push(' ');
            last.push_str(line);
        } else {
            lines.push(line.to_string());
        }
    }
    if bullets.is_empty() { lines } else { bullets }
}

pub fn lines(news: &[News]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in news.iter().filter(|n| !n.notes.is_empty()) {
        if news.len() > 1 {
            out.push(n.version.to_string());
        }
        out.extend(n.notes.iter().map(|l| format!("· {l}")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_the_bullets_however_they_were_wrapped() {
        assert_eq!(
            notes("# 0.2.0\n\n- One thing\n- Another, said\n  at length\n"),
            vec!["One thing", "Another, said at length"]
        );
        assert_eq!(notes("# 0.2.0\n\nJust words.\n"), vec!["Just words."]);
        assert_eq!(notes("# 0.2.0\n\n<!-- not\nthis -->\n\n- This\n\nAnd a word after.\n"), vec!["This"]);
    }

    #[test]
    fn news_is_newest_first_by_version_and_not_by_name() {
        let all = collect([("0.9.0", "- a"), ("0.10.0", "- b"), ("README", "- c")]);
        assert_eq!(all.iter().map(|n| n.version.to_string()).collect::<Vec<_>>(), vec!["0.10.0", "0.9.0"]);
    }

    #[test]
    fn several_versions_are_each_named() {
        let all = collect([("0.2.0", "- b\n- c"), ("0.1.0", "- a")]);
        assert_eq!(lines(&all[1..]), vec!["· a"]);
        assert_eq!(lines(&all), vec!["0.2.0", "· b", "· c", "0.1.0", "· a"]);
    }

    #[test]
    fn the_notes_in_the_repository_all_read() {
        assert!(!bundled().is_empty());
        assert!(bundled().iter().all(|n| !n.notes.is_empty()));
    }
}
