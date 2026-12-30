//! What a person is offered to pick from: where they worked lately, what is cloned here, and what the hosts list.

use std::path::PathBuf;

use super::repositories::Cloned;
use crate::config::{Config, Connection, NoConnection, RepoRef};
use crate::forge::directory::{RepoSummary, holds};
use crate::forge::lately::Lately;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Lately,
    Here,
    Others,
}

/// One repository that can be picked, with all that the sources said of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The accounts that could be meant. One, or a person has to say which.
    pub connections: Vec<String>,
    /// Whether the host said through each of them that it reads it. A clone alone does not say that.
    told: bool,
    pub summary: RepoSummary,
    pub lately: Option<Lately>,
    /// Whether nothing says that it is one of `connections` at all.
    unsure: bool,
    /// Its clone on this computer.
    pub cloned: Option<PathBuf>,
}

impl Offer {
    pub fn repo(&self) -> &RepoRef {
        &self.summary.repo
    }

    pub fn of(connections: Vec<String>, summary: RepoSummary) -> Self {
        Offer { connections, told: true, summary, lately: None, unsure: false, cloned: None }
    }

    /// The account that reads it, where that is known.
    pub fn connection(&self) -> Option<&str> {
        match &self.connections[..] {
            [one] if !self.unsure => Some(one),
            _ => None,
        }
    }

    /// Takes what `other` knows and this one does not.
    fn learn(&mut self, other: Offer) {
        if other.told && !self.told {
            (self.connections, self.told, self.unsure) = (other.connections, true, false);
        } else if other.told == self.told {
            self.connections.extend(other.connections);
            self.connections.sort();
            self.connections.dedup();
            self.unsure |= other.unsure;
        }
        let (mine, theirs) = (&mut self.summary, other.summary);
        mine.ssh_url = mine.ssh_url.take().or(theirs.ssh_url);
        mine.https_url = mine.https_url.take().or(theirs.https_url);
        mine.avatar = mine.avatar.take().or(theirs.avatar);
        mine.changed = mine.changed.take().or(theirs.changed);
        self.lately = self.lately.take().or(other.lately);
        self.cloned = self.cloned.take().or(other.cloned);
    }
}

pub fn worked_in(lately: Vec<(String, Lately)>) -> Vec<Offer> {
    let of = |(connection, l): (String, Lately)| Offer {
        lately: Some(l.clone()),
        ..Offer::of(vec![connection], RepoSummary::of(l.repo))
    };
    lately.into_iter().map(of).collect()
}

/// The clones an account here can read.
pub fn cloned(cfg: &Config, here: &[Cloned]) -> Vec<Offer> {
    let of = |c: &Cloned| {
        let (connections, unsure) = match cfg.binding(&c.repo, Some(&c.path)) {
            Ok(one) if one.auth.has_token() => (vec![one.id()], false),
            Err(NoConnection::Ambiguous(could)) => (could.iter().map(Connection::id).collect(), true),
            _ => return None,
        };
        let summary = RepoSummary::of(c.repo.clone());
        Some(Offer { connections, told: false, summary, lately: None, unsure, cloned: Some(c.path.clone()) })
    };
    here.iter().filter(|c| c.repo.provider.is_some()).filter_map(of).collect()
}

pub fn listed(found: Vec<(Vec<String>, RepoSummary)>) -> Vec<Offer> {
    found.into_iter().map(|(connections, summary)| Offer::of(connections, summary)).collect()
}

/// The groups as they stand on the page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offers {
    pub groups: Vec<(Source, Vec<Offer>)>,
}

impl Offers {
    pub fn all(&self) -> impl Iterator<Item = &Offer> {
        self.groups.iter().flat_map(|(_, offers)| offers)
    }

    pub fn get(&self, repo: &RepoRef) -> Option<&Offer> {
        self.all().find(|o| o.repo().same(repo))
    }

    /// Adds what a source said. A repository that stands already stays where it is and only learns; the new ones
    /// go to the end of their group, and a new group goes below the others: with nothing in it where the source had
    /// nothing new, so that what comes later has that place.
    pub fn add(&mut self, source: Source, offers: Vec<Offer>) {
        let mut new: Vec<Offer> = Vec::new();
        for offer in offers {
            let standing = self.groups.iter_mut().flat_map(|(_, all)| all).chain(&mut new);
            match standing.into_iter().find(|had| had.repo().same(offer.repo())) {
                Some(had) => had.learn(offer),
                None => new.push(offer),
            }
        }
        match self.groups.iter_mut().find(|(s, _)| *s == source) {
            Some((_, all)) => all.extend(new),
            None => self.groups.push((source, new)),
        }
    }

    /// The ones a search finds: those already here in their order, then what the hosts found beyond them.
    pub fn named(&self, query: &str, found: &[(Vec<String>, RepoSummary)]) -> Vec<Offer> {
        let mut out: Vec<Offer> = self.all().filter(|o| holds(&o.summary, query)).cloned().collect();
        for (connections, summary) in found {
            if !out.iter().any(|o| o.repo().same(&summary.repo)) {
                let known = self.get(&summary.repo).cloned();
                out.push(known.unwrap_or_else(|| Offer::of(connections.clone(), summary.clone())));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_of_a_host_nobody_knows_is_offered_through_no_account() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("api");
        std::fs::create_dir_all(path.join(".git")).unwrap();
        std::fs::write(path.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let from = |url: &str| {
            std::fs::write(path.join(".git/config"), format!("[remote \"origin\"]\n\turl = {url}\n"))
                .unwrap();
            let cfg = Config::parse("[[connections]]\nprovider = \"github\"\ntoken = \"t\"\n").unwrap();
            let repo = RepoRef {
                provider: Some(crate::forge::ProviderKind::GitHub),
                workspace: "acme".into(),
                repo: "api".into(),
            };
            let here = Cloned { repo, path: path.clone(), checkouts: Vec::new() };
            cloned(&cfg, &[here]).pop().map(|o| o.connection().map(str::to_string))
        };
        assert_eq!(from("git@github.com:acme/api.git"), Some(Some("github".into())));
        assert_eq!(from("git@github.work:acme/api.git"), Some(None));
        assert_eq!(from("https://github.work/acme/api.git"), None);
    }
    use crate::forge::ProviderKind;
    use proptest::prelude::*;

    const NAMES: [&str; 6] = ["api", "API", "web", "jobs", "infra", "docs"];

    fn offers() -> impl Strategy<Value = Vec<Offer>> {
        let one = (prop::sample::select(&NAMES[..]), any::<bool>(), any::<bool>());
        prop::collection::vec(one, 0..6).prop_map(|all| {
            let of = |(name, cloned, changed): (&str, bool, bool)| {
                let repo = RepoRef {
                    provider: Some(ProviderKind::GitHub),
                    workspace: "acme".into(),
                    repo: name.into(),
                };
                let mut offer = Offer::of(vec!["home".into()], RepoSummary::of(repo));
                offer.cloned = cloned.then(|| format!("/code/{name}").into());
                offer.summary.changed = changed.then(|| "2026-12-24".into());
                offer
            };
            all.into_iter().map(of).collect()
        })
    }

    fn said() -> impl Strategy<Value = Vec<(Source, Vec<Offer>)>> {
        let source = prop::sample::select(vec![Source::Lately, Source::Here, Source::Others]);
        prop::collection::vec((source, offers()), 0..6)
    }

    proptest! {
        /// Whatever answers, in whatever order: nothing that stands moves up or down past another, a new group is
        /// below the rest, each repository stands once, and what any source knew of it is there.
        #[test]
        fn a_late_source_moves_nothing_and_loses_nothing(said in said()) {
            let mut on_page = Offers::default();
            let names = |o: &Offers| o.all().map(|o| o.repo().repo.to_lowercase()).collect::<Vec<_>>();
            for (source, offers) in &said {
                let before = on_page.clone();
                on_page.add(*source, offers.clone());
                let (was, is) = (names(&before), names(&on_page));
                let stood: Vec<_> = is.iter().filter(|n| was.contains(n)).cloned().collect();
                prop_assert_eq!(&stood, &was);
                if !before.groups.iter().any(|(s, _)| s == source) {
                    prop_assert!(is.starts_with(&was));
                }
            }
            for (_, offers) in &said {
                for o in offers {
                    let stands: Vec<_> = on_page.all().filter(|h| h.repo().same(o.repo())).collect();
                    prop_assert_eq!(stands.len(), 1);
                    prop_assert!(stands[0].cloned.is_some() || o.cloned.is_none());
                    prop_assert!(stands[0].summary.changed.is_some() || o.summary.changed.is_none());
                }
            }
            for (source, _) in &said {
                prop_assert_eq!(on_page.groups.iter().filter(|(s, _)| s == source).count(), 1);
            }
        }

        /// A search shows every one it could mean, once, and those that stood keep their order when the hosts answer.
        #[test]
        fn a_search_adds_below_what_it_shows_at_once(said in said(), found in offers(), query in "[aiw]") {
            let mut on_page = Offers::default();
            said.into_iter().for_each(|(source, offers)| on_page.add(source, offers));
            let found: Vec<_> = found.into_iter().filter(|o| holds(&o.summary, &query))
                .map(|o| (o.connections, o.summary)).collect();
            let (first, then) = (on_page.named(&query, &[]), on_page.named(&query, &found));
            prop_assert!(then.starts_with(&first));
            prop_assert!(then.iter().all(|o| holds(&o.summary, &query)));
            for (_, r) in &found {
                prop_assert_eq!(then.iter().filter(|o| o.repo().same(&r.repo)).count(), 1);
            }
        }
    }
}
