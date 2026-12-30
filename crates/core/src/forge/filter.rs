use std::fmt;

use super::{PrState, PullRequest};
use crate::fuzzy::Query;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    Open,
    Merged,
    Declined,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::Open, Status::Merged, Status::Declined];

    pub fn word(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Merged => "merged",
            Status::Declined => "declined",
        }
    }

    pub fn of(state: PrState) -> Option<Status> {
        match state {
            PrState::Open => Some(Status::Open),
            PrState::Merged => Some(Status::Merged),
            PrState::Declined | PrState::Superseded => Some(Status::Declined),
            PrState::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Who {
    Me,
    Named(String),
}

impl Who {
    fn parse(value: &str) -> Who {
        if value.eq_ignore_ascii_case("@me") { Who::Me } else { Who::Named(value.to_string()) }
    }

    fn is(&self, name: &str, me: bool) -> bool {
        match self {
            Who::Me => me,
            Who::Named(n) => n.eq_ignore_ascii_case(name),
        }
    }
}

impl fmt::Display for Who {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Who::Me => f.write_str("@me"),
            Who::Named(n) => f.write_str(&quoted(n)),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Filter {
    pub states: Vec<Status>,
    pub author: Option<Who>,
    pub reviewer: Option<Who>,
    /// Whose review an open pull request waits for. One that is closed waited for whoever was asked.
    pub waits_on: Option<Who>,
    pub not_author: Option<Who>,
    pub not_reviewer: Option<Who>,
    pub not_waits_on: Option<Who>,
    pub base: Option<String>,
    pub head: Option<String>,
    pub words: Vec<String>,
    pub draft: Option<bool>,
}

impl Filter {
    pub fn of_states(states: &[Status]) -> Filter {
        let mut f = Filter::default();
        f.set_states(states);
        f
    }

    pub fn set_states(&mut self, states: &[Status]) {
        let mut states = states.to_vec();
        states.sort();
        states.dedup();
        if states.len() == Status::ALL.len() {
            states.clear();
        }
        self.states = states;
    }

    pub fn parse(text: &str) -> Filter {
        let mut f = Filter::default();
        let mut states = Vec::new();
        for token in tokens(text) {
            match token.to_ascii_lowercase().as_str() {
                "is:draft" => {
                    f.draft = Some(true);
                    states.push(Status::Open);
                    continue;
                }
                "-is:draft" | "draft:false" => {
                    f.draft = Some(false);
                    continue;
                }
                _ => {}
            }
            let Some((key, value)) = token.split_once(':').filter(|(k, v)| !k.is_empty() && !v.is_empty())
            else {
                f.words.push(token);
                continue;
            };
            let value = value.trim_matches('"');
            match key.to_ascii_lowercase().as_str() {
                "-author" => {
                    f.not_author = Some(Who::parse(value));
                    continue;
                }
                "-reviewer" => {
                    f.not_reviewer = Some(Who::parse(value));
                    continue;
                }
                "-review-requested" => {
                    f.not_waits_on = Some(Who::parse(value));
                    continue;
                }
                _ => {}
            }
            match (key.to_ascii_lowercase().as_str(), value.to_ascii_lowercase().as_str()) {
                ("is" | "state", "open") => states.push(Status::Open),
                ("is" | "state", "merged") => states.push(Status::Merged),
                ("is" | "state", "declined" | "superseded") => states.push(Status::Declined),
                ("is" | "state", "closed") => states.extend([Status::Merged, Status::Declined]),
                ("is", "pr" | "pull-request") => {}
                ("author", _) => f.author = Some(Who::parse(value)),
                ("reviewer" | "reviewed-by", _) => f.reviewer = Some(Who::parse(value)),
                ("review-requested", _) => f.waits_on = Some(Who::parse(value)),
                ("base", _) => f.base = Some(value.to_string()),
                ("head", _) => f.head = Some(value.to_string()),
                _ => f.words.push(token),
            }
        }
        f.set_states(&states);
        f
    }

    pub fn is_empty(&self) -> bool {
        *self == Filter::default()
    }

    pub fn matches(&self, pr: &PullRequest) -> bool {
        let state_ok =
            self.states.is_empty() || Status::of(pr.state).is_some_and(|s| self.states.contains(&s));
        let author_ok = self.author.as_ref().is_none_or(|w| w.is(&pr.author, pr.author_is_me));
        let reviewer_ok =
            self.reviewer.as_ref().is_none_or(|w| pr.reviewers.iter().any(|r| w.is(&r.name, r.is_me)));
        let waits = |r: &super::Reviewer| {
            pr.state != PrState::Open || r.unanswered() && !pr.draft && !(r.is_me && pr.author_is_me)
        };
        let waits_on = |w: &Who| pr.reviewers.iter().any(|r| w.is(&r.name, r.is_me) && waits(r));
        let waits_ok =
            self.waits_on.as_ref().is_none_or(waits_on) && !self.not_waits_on.as_ref().is_some_and(waits_on);
        let not_author_ok = self.not_author.as_ref().is_none_or(|w| !w.is(&pr.author, pr.author_is_me));
        let not_reviewer_ok =
            self.not_reviewer.as_ref().is_none_or(|w| !pr.reviewers.iter().any(|r| w.is(&r.name, r.is_me)));
        let base_ok = self.base.as_ref().is_none_or(|b| *b == pr.destination_branch);
        let head_ok = self.head.as_ref().is_none_or(|h| *h == pr.source_branch);
        let words_ok = self.words_fit(Some(pr.id), &[&pr.title, &pr.source_branch, &pr.author]);
        let draft_ok = self.draft.is_none_or(|d| d == pr.draft);
        state_ok
            && draft_ok
            && author_ok
            && reviewer_ok
            && waits_ok
            && not_author_ok
            && not_reviewer_ok
            && base_ok
            && head_ok
            && words_ok
    }

    /// "#6" is number 6 and nothing else; a bare 6 may stand in the texts too.
    pub fn words_fit(&self, id: Option<u64>, texts: &[&str]) -> bool {
        self.words.iter().all(|w| {
            let named = number(w);
            named.is_some() && named == id
                || !(named.is_some() && w.starts_with('#')) && Query::new(w).held_by(texts)
        })
    }

    /// The pull request is looked for by its number.
    pub fn names(&self, id: u64) -> bool {
        self.words.iter().any(|w| number(w) == Some(id))
    }

    /// Looked for as "#6", which is one pull request in each repository.
    pub fn is_a_number(&self) -> bool {
        self.words.iter().any(|w| w.starts_with('#') && number(w).is_some())
    }

    pub fn bbql(&self, me: Option<&str>) -> Option<String> {
        let mut parts = Vec::new();
        if let (Some(Who::Me), Some(me)) = (&self.author, me) {
            parts.push(format!("author.uuid=\"{}\"", without_quotes_or_backslashes(me)));
        }
        let asked = [&self.reviewer, &self.waits_on].contains(&&Some(Who::Me));
        if let (true, Some(me)) = (asked, me) {
            parts.push(format!("reviewers.uuid=\"{}\"", without_quotes_or_backslashes(me)));
        }
        if let (Some(Who::Me), Some(me)) = (&self.not_author, me) {
            parts.push(format!("author.uuid!=\"{}\"", without_quotes_or_backslashes(me)));
        }
        if let Some(b) = &self.base {
            parts.push(format!("destination.branch.name=\"{}\"", murdock_bitbucket::query_text(b)));
        }
        if let Some(h) = &self.head {
            parts.push(format!("source.branch.name=\"{}\"", murdock_bitbucket::query_text(h)));
        }
        for w in &self.words {
            if let Some(n) = number(w).filter(|_| w.starts_with('#')) {
                parts.push(format!("id={n}"));
                continue;
            }
            let w = without_quotes_or_backslashes(w);
            let mut either = vec![format!("title ~ \"{w}\""), format!("source.branch.name ~ \"{w}\"")];
            if let Some(n) = number(&w) {
                either.push(format!("id={n}"));
            }
            parts.push(format!("({})", either.join(" OR ")));
        }
        (!parts.is_empty()).then(|| parts.join(" AND "))
    }
}

impl fmt::Display for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out: Vec<String> = Vec::new();
        if self.draft == Some(true) && self.states == [Status::Open] {
            out.push("is:draft".into());
        } else if self.states == [Status::Merged, Status::Declined] {
            out.push("is:closed".into());
        } else {
            out.extend(self.states.iter().map(|s| format!("is:{}", s.word())));
        }
        match (self.draft, self.states.as_slice()) {
            (Some(true), [Status::Open]) | (None, _) => {}
            (Some(true), _) => out.push("is:draft".into()),
            (Some(false), _) => out.push("-is:draft".into()),
        }
        if let Some(a) = &self.author {
            out.push(format!("author:{a}"));
        }
        if let Some(r) = &self.reviewer {
            out.push(format!("reviewer:{r}"));
        }
        if let Some(r) = &self.waits_on {
            out.push(format!("review-requested:{r}"));
        }
        if let Some(a) = &self.not_author {
            out.push(format!("-author:{a}"));
        }
        if let Some(r) = &self.not_reviewer {
            out.push(format!("-reviewer:{r}"));
        }
        if let Some(r) = &self.not_waits_on {
            out.push(format!("-review-requested:{r}"));
        }
        if let Some(b) = &self.base {
            out.push(format!("base:{}", quoted(b)));
        }
        if let Some(h) = &self.head {
            out.push(format!("head:{}", quoted(h)));
        }
        out.extend(self.words.iter().map(|w| quoted(w)));
        f.write_str(&out.join(" "))
    }
}

fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                if cur.contains(':') {
                    cur.push(c);
                }
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn quoted(s: &str) -> String {
    if s.contains(char::is_whitespace) { format!("\"{s}\"") } else { s.to_string() }
}

fn number(word: &str) -> Option<u64> {
    let digits = word.strip_prefix('#').unwrap_or(word);
    digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.parse().ok())?
}

fn without_quotes_or_backslashes(s: &str) -> String {
    s.chars().filter(|c| *c != '"' && *c != '\\').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_in_a_branchs_name_is_part_of_the_name() {
        let f = Filter { head: Some("fix-\"it\"".into()), base: Some("ma\"in".into()), ..Filter::default() };
        let asks = r#"destination.branch.name="ma\"in" AND source.branch.name="fix-\"it\"""#;
        assert_eq!(f.bbql(None).as_deref(), Some(asks));
    }

    #[test]
    fn not_mine_leaves_out_mine_and_mine_to_review() {
        let f = Filter::parse("-author:@me -reviewer:@me");
        assert_eq!(f.to_string(), "-author:@me -reviewer:@me");
        let mut theirs = pr(1, "x", PrState::Open);
        theirs.reviewers.clear();
        assert!(f.matches(&theirs));
        let asked = pr(2, "x", PrState::Open);
        assert!(!f.matches(&asked));
        let mut mine = pr(3, "x", PrState::Open);
        mine.reviewers.clear();
        mine.author_is_me = true;
        assert!(!f.matches(&mine));
    }

    use crate::forge::Reviewer;

    fn pr(id: u64, title: &str, state: PrState) -> PullRequest {
        PullRequest {
            id,
            title: title.into(),
            state,
            author: "Jane Doe".into(),
            author_is_me: false,
            source_branch: "feat/login".into(),
            reviewer_is_me: true,
            reviewers: vec![Reviewer {
                id: None,
                name: "Astrid".into(),
                approved: false,
                changes_requested: false,
                asked_again: false,
                is_me: true,
                avatar: None,
            }],
            ..crate::forge::fake::plain()
        }
    }

    #[test]
    fn the_text_form_reads_back_as_itself() {
        for text in [
            "is:merged",
            "is:closed",
            "is:draft",
            "is:open -is:draft",
            "is:open is:merged",
            "author:@me reviewer:\"Jane Doe\" base:main head:feat/x login page",
            "reviewer:@me review-requested:@me",
            "-reviewer:@me -review-requested:@me",
            "",
        ] {
            assert_eq!(Filter::parse(text).to_string(), text, "{text}");
        }
    }

    #[test]
    fn github_words_are_understood_and_unknown_ones_are_searched_for() {
        let f = Filter::parse("is:pr is:closed review-requested:@me label:bug");
        assert_eq!(f.states, [Status::Merged, Status::Declined]);
        assert_eq!(f.waits_on, Some(Who::Me));
        assert_eq!(f.words, ["label:bug"]);
        assert!(Filter::parse("is:open is:merged is:declined").states.is_empty(), "every state is none");
    }

    #[test]
    fn a_filter_matches_on_every_part_it_names() {
        let merged = pr(12, "Login page", PrState::Merged);
        assert!(Filter::parse("is:closed").matches(&merged));
        assert!(Filter::parse("is:declined").matches(&pr(1, "x", PrState::Superseded)));
        assert!(!Filter::parse("is:open").matches(&merged));
        assert!(Filter::parse("author:\"jane doe\" reviewer:@me base:main").matches(&merged));
        assert!(!Filter::parse("author:@me").matches(&merged));
        assert!(Filter::parse("LOGIN #12").matches(&merged));
        assert!(Filter::parse("12").matches(&merged));
        assert!(!Filter::parse("logout").matches(&merged));
    }

    /// The law, over every number, title and branch here: "#n" finds number n alone, wherever n is written; a bare
    /// n finds it too, and what has n in its title or its branch.
    #[test]
    fn a_number_with_its_sign_finds_that_pull_request_alone() {
        let ids = [1, 6, 16, 160, 416];
        let titles = ["PAY-416 Usage alerts", "Balance for 6 handlers", "#1 again", "Login"];
        for (id, title, branch) in ids.into_iter().flat_map(|id| {
            titles.into_iter().flat_map(move |t| ["pay-16", "feat/login"].map(|branch| (id, t, branch)))
        }) {
            let mut pr = pr(id, title, PrState::Open);
            pr.source_branch = branch.into();
            for n in ids {
                let says = format!("{n} and #{id} {title} on {branch}");
                let (signed, bare) = (Filter::parse(&format!("#{n}")), Filter::parse(&n.to_string()));
                assert_eq!(signed.matches(&pr), id == n, "#{says}");
                let written = [title, branch].iter().any(|t| t.contains(&n.to_string()));
                assert_eq!(bare.matches(&pr), id == n || written, "{says}");
                assert!(signed.names(n) && bare.names(n));
                assert!(!signed.words_fit(None, &[title, branch]), "no number yet, {says}");
            }
        }
        assert_eq!(Filter::parse("#6").bbql(None), Some("id=6".into()));
    }

    #[test]
    fn bitbucket_is_asked_what_it_can_answer() {
        let f = Filter::parse("author:@me author:x base:main \"a\\b\" 7");
        assert_eq!(
            f.bbql(Some("{u}")),
            Some(
                "destination.branch.name=\"main\" AND (title ~ \"ab\" OR source.branch.name ~ \"ab\") \
                 AND (title ~ \"7\" OR source.branch.name ~ \"7\" OR id=7)"
                    .into()
            ),
            "a named author is left to `matches`, the last author word wins"
        );
        assert_eq!(Filter::parse("author:@me").bbql(Some("{u}")), Some("author.uuid=\"{u}\"".into()));
        assert_eq!(Filter::parse("author:@me").bbql(None), None);
    }
}
