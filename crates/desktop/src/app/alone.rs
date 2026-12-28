use super::{Main, Resume, toasts::ToastAct};
use crate::{
    icon::Icon,
    theme::Theme,
    typo::{Role, Size, Typeset},
    ui::{Tips, button, dot},
};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, SharedString, div, px};
use murdock_core::config::{NoConnection, RepoRef, Unusable};
use murdock_core::forge::{ErrorKind, expiry};
use murdock_core::session::HostDown;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Alone {
    says: String,
    detail: String,
    fix: Fix,
    shows: Shows,
}

/// What the list has instead of the host's answer. Of several repositories the one that knows least says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Shows {
    /// Branches from git: whether one has a pull request is not known.
    GitAlone,
    /// What the host said in an earlier run, at this moment in Unix seconds.
    LastRead(u64),
    /// What was read since the window opened.
    AsRead,
}

impl Shows {
    fn of(down: Option<&HostDown>) -> Self {
        match down.map(|d| d.read_at) {
            None => Shows::AsRead,
            Some(None) => Shows::GitAlone,
            Some(Some(at)) => Shows::LastRead(at),
        }
    }

    fn says(self) -> String {
        match self {
            Shows::GitAlone => "Showing local branches only. Which have a pull request is not known".into(),
            Shows::LastRead(at) => format!("Showing what was read {}", crate::when::ago_secs(at)),
            Shows::AsRead => "Showing what was last read".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Fix {
    Retry,
    Token(String, &'static str),
    Settings,
    /// The connection a repository is bound to, signed in again (or added again under its name).
    SignIn(murdock_core::forge::ProviderKind, String),
    /// Its row in Settings › Repositories, where a connection is chosen for it.
    Choose(RepoRef),
}

impl Alone {
    fn of(
        down: Option<&HostDown>,
        repo: &str,
        connection: Option<&str>,
        expired: Option<expiry::Expired>,
    ) -> Option<Self> {
        let shows = Shows::of(down);
        if let Some(e) = expired {
            let fix = Fix::Token(e.connection.clone(), e.fix());
            return Some(Self { says: e.says(), detail: e.said, fix, shows });
        }
        let down = down?;
        let host = connection.unwrap_or("the host");
        let (says, fix) = match down.kind {
            ErrorKind::Auth => (format!("The host refused the token for {host}"), Fix::Settings),
            ErrorKind::Scope => (format!("The token for {host} may not read pull requests"), Fix::Settings),
            ErrorKind::Network => ("No connection to the host".to_string(), Fix::Retry),
            ErrorKind::Timeout => ("The host did not answer in time".to_string(), Fix::Retry),
            ErrorKind::Limited => (format!("The request limit for {host} is reached"), Fix::Retry),
            // One repository's own answer, which says nothing of the connection's others.
            _ => (format!("Can't reach {repo}"), Fix::Retry),
        };
        Some(Self { says, detail: down.said.clone(), fix, shows })
    }

    /// The connection a repository is bound to cannot read it, or none is chosen among several, so
    /// nothing is asked for it.
    fn unbound(repo: &RepoRef, why: &NoConnection) -> Option<Self> {
        let host = repo.provider?;
        let (says, fix) = match why {
            NoConnection::Unusable(id, Unusable::Gone) => {
                (format!("The connection “{id}” is not set up any more"), Fix::SignIn(host, id.clone()))
            }
            NoConnection::Unusable(id, Unusable::SignedOut) => {
                (format!("The connection “{id}” is signed out"), Fix::SignIn(host, id.clone()))
            }
            NoConnection::Unusable(id, Unusable::OtherHost) => (
                format!("{} names “{id}”, a connection to another host", repo.full_name()),
                Fix::Choose(repo.clone()),
            ),
            NoConnection::Ambiguous(_) => {
                (format!("Choose the connection that reads {}", repo.full_name()), Fix::Choose(repo.clone()))
            }
            NoConnection::Missing => return None,
        };
        Some(Self { says, detail: why.says(repo), fix, shows: Shows::GitAlone })
    }
}

fn paused(id: &str) -> Option<HostDown> {
    let until = expiry::limited(id)?;
    let said = expiry::Limited { connection: id.to_string(), until }.to_string();
    Some(HostDown { said, kind: ErrorKind::Limited, read_at: None })
}

#[derive(Debug, Clone, Copy, Default)]
struct Known {
    expired: bool,
    paused: bool,
    line: bool,
    asking: bool,
}

fn is_connections(kind: ErrorKind, known: Known) -> bool {
    match kind {
        ErrorKind::Network | ErrorKind::Timeout => true,
        ErrorKind::Scope => known.expired,
        ErrorKind::Auth => known.expired || known.line || known.asking,
        ErrorKind::Limited => known.paused || known.line || known.asking,
        ErrorKind::Host => known.line || known.asking,
        ErrorKind::NotFound | ErrorKind::Other => false,
    }
}

impl Main {
    pub(super) fn job_failed(&mut self, ix: usize, text: String, kind: ErrorKind, asking: bool) -> bool {
        if self.connection_tells(ix, &text, kind, asking) {
            return false;
        }
        // Its line over the list says the host is away already, and nobody asked for this.
        if self.host_is_away(ix) {
            self.note(text);
            return false;
        }
        self.of_a_read(ix, |this| match kind.is_credentials() {
            true => this.fail_kind(text, kind),
            false => this.warn(text, Some(ToastAct::Refresh)),
        });
        true
    }

    /// What `says` records is about a read of `ix`, whatever operation runs beside it.
    pub(super) fn of_a_read(&mut self, ix: usize, says: impl FnOnce(&mut Self)) {
        let context = self.repos.get(ix).is_some().then(|| self.repos.read_context(ix));
        let running = std::mem::replace(&mut self.running.op_context, context);
        says(self);
        self.running.op_context = running;
    }

    /// Says why a tidy failed, once the list of that repository is read: whether the host is away is known
    /// then, and its line says it.
    pub(super) fn tell_untidied(&mut self) {
        let reading = |ix: usize| self.repos.get(ix).is_some_and(|r| r.read.reading());
        let (wait, told) = std::mem::take(&mut self.running.untidied).into_iter().partition(|u| reading(u.0));
        self.running.untidied = wait;
        let told: Vec<(usize, String, ErrorKind)> = told;
        for (ix, text, kind) in told {
            self.job_failed(ix, text, kind, true);
        }
    }

    pub(super) fn connection_tells(&mut self, ix: usize, text: &str, kind: ErrorKind, asking: bool) -> bool {
        let token = self.token_of(ix);
        let known = Known {
            expired: token.as_deref().is_some_and(|id| expiry::expired(id).is_some()),
            paused: token.as_deref().is_some_and(|id| expiry::limited(id).is_some()),
            line: self.list_tells(ix) && self.repos.get(ix).is_some_and(|r| r.offline.is_some()),
            asking,
        };
        if !is_connections(kind, known) {
            return false;
        }
        tracing::info!(target: "murdock::ui", "the connection's: {text}");
        match kind {
            ErrorKind::Network | ErrorKind::Timeout if known.line => {
                self.notices.latch_offline();
            }
            ErrorKind::Network | ErrorKind::Timeout => {
                self.notices.went_offline();
            }
            ErrorKind::Auth | ErrorKind::Scope => self.tell_expired(),
            _ => {}
        }
        true
    }

    pub(super) fn host_is_away(&self, ix: usize) -> bool {
        self.repos.get(ix).is_some_and(|r| r.offline.is_some())
    }

    /// Whether it has a host that nothing is asked of, as no connection reads it.
    pub(super) fn host_unasked(&self, ix: usize) -> bool {
        self.repos.get(ix).is_some_and(|r| r.session.forge.is_away())
    }

    pub(super) fn token_refused(&self, ix: usize) -> bool {
        self.repos.get(ix).and_then(|r| r.offline.as_ref()).is_some_and(|down| down.kind.is_credentials())
    }

    fn list_in_view(&self) -> bool {
        self.onboarding.is_none() && self.at_home()
    }

    pub(super) fn list_tells(&self, ix: usize) -> bool {
        self.list_in_view() && self.queried_repos().contains(&ix)
    }

    pub(super) fn list_tells_token(&self, id: &str) -> bool {
        self.list_in_view()
            && !self.notices.hid_expired.contains(id)
            && self.queried_repos().into_iter().any(|ix| self.token_of(ix).as_deref() == Some(id))
    }

    fn token_of(&self, ix: usize) -> Option<String> {
        let asks = !self.repos.get(ix)?.session.repo.is_local();
        asks.then(|| self.repos.connection_id(ix)).flatten()
    }

    fn alone(&self) -> Vec<Alone> {
        let mut out: Vec<Alone> = Vec::new();
        for ix in self.queried_repos() {
            let Some(repo) = self.repos.get(ix) else { continue };
            let s = &repo.session;
            if !s.repo.is_local()
                && let Err(why) = s.config.connection_of(&s.repo)
                && let Some(one) = Alone::unbound(&s.repo, &why)
            {
                if !out.iter().any(|a| a.says == one.says) {
                    out.push(one);
                }
                continue;
            }
            let id = self.token_of(ix);
            if id.as_ref().is_some_and(|id| self.notices.hid_expired.contains(id)) {
                continue;
            }
            let expired = id.as_deref().and_then(expiry::expired);
            // Its own line says it.
            let coming = self.line_tells(ix) && self.nav.place.one().is_none();
            if coming && expired.is_none() && repo.offline.as_ref().is_some_and(|d| !d.kind.is_credentials())
            {
                continue;
            }
            let paused = id.as_deref().and_then(paused);
            let down = paused.as_ref().or(repo.offline.as_ref());
            let Some(mut one) = Alone::of(down, &s.repo.full_name(), id.as_deref(), expired) else {
                continue;
            };
            one.shows = Shows::of(repo.offline.as_ref());
            match out.iter_mut().find(|a| a.says == one.says) {
                Some(same) => same.shows = same.shows.min(one.shows),
                None => out.push(one),
            }
        }
        out
    }

    pub(super) fn alone_lines(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lines = self.alone().into_iter().enumerate().map(|(i, a)| {
            let way = match &a.fix {
                Fix::Retry => button(("alone-fix", i), "Retry")
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.ask_again(cx))),
                Fix::Token(id, says) => {
                    let id = id.clone();
                    button(("alone-fix", i), *says).on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            this.resume(Resume::Token(id.clone()), window, cx)
                        },
                    ))
                }
                Fix::Settings => button(("alone-fix", i), "Open settings").on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.resume(Resume::Settings, window, cx)),
                ),
                Fix::SignIn(host, id) => {
                    let (host, id) = (*host, id.clone());
                    button(("alone-fix", i), "Sign in").on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            this.open_settings(None, window, cx);
                            this.with_settings(|s| s.sign_in_again(host, &id, cx));
                        },
                    ))
                }
                Fix::Choose(repo) => {
                    let repo = repo.clone();
                    button(("alone-fix", i), "Choose").on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            this.open_repo_settings(repo.clone(), window, cx)
                        },
                    ))
                }
            };
            let hide = match &a.fix {
                Fix::Token(id, _) => Some(id.clone()),
                _ => None,
            };
            let detail = SharedString::from(a.detail.clone());
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(t.border)
                .child(div().flex_none().child(dot(t.warning)))
                .child(
                    div()
                        .id(("alone-says", i))
                        .flex_1()
                        .min_w_0()
                        .type_size(Size::Small)
                        .text_color(t.text)
                        .child(crate::select::read(a.says))
                        .child(div().typeset(t, Role::Meta).child(crate::select::read(a.shows.says())))
                        .tip(detail),
                )
                .child(way.small().outlined())
                .children(hide.map(|id| {
                    button(("alone-hide", i), "")
                        .icon(Icon::Close)
                        .small()
                        .tooltip("Hide this until the token changes; it stays unasked until then")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.notices.hid_expired.insert(id.clone());
                            crate::frames::notify(cx);
                        }))
                }))
                .min_h(px(44.)) // grid: two lines of text and their padding.
                .into_any_element()
        });
        lines.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(kind: ErrorKind) -> HostDown {
        HostDown { said: "GET https://host/x: no".into(), kind, read_at: None }
    }

    #[test]
    fn a_failure_any_job_would_meet_is_the_connections() {
        let nothing = Known::default();
        let expired = Known { expired: true, ..nothing };
        let line = Known { line: true, ..nothing };
        let paused = Known { paused: true, ..nothing };
        for known in [nothing, expired, line, paused] {
            for kind in [ErrorKind::Network, ErrorKind::Timeout] {
                assert!(is_connections(kind, known), "{kind:?} {known:?}");
            }
            for kind in [ErrorKind::NotFound, ErrorKind::Other] {
                assert!(!is_connections(kind, known), "{kind:?} {known:?}");
            }
        }
        assert!(is_connections(ErrorKind::Auth, expired) && is_connections(ErrorKind::Scope, expired));
        assert!(!is_connections(ErrorKind::Scope, line));
        assert!(!is_connections(ErrorKind::Auth, nothing) && !is_connections(ErrorKind::Host, nothing));
        assert!(!is_connections(ErrorKind::Limited, nothing));
        assert!(is_connections(ErrorKind::Limited, paused) && is_connections(ErrorKind::Limited, line));
        assert!(is_connections(ErrorKind::Host, line));
    }

    #[test]
    fn a_connection_says_what_is_wrong_and_offers_what_fixes_that() {
        let held = |why| expiry::Expired { connection: "work".into(), said: "401 no".into(), why };
        let of = |kind, why: Option<expiry::Why>| {
            Alone::of(Some(&down(kind)), "acme/api", Some("work"), why.map(held)).unwrap()
        };
        let refused = of(ErrorKind::Auth, Some(expiry::Why::Refused));
        assert_eq!(refused.fix, Fix::Token("work".into(), "Replace token"));
        assert_eq!(refused.detail, "401 no");
        let lacks = of(ErrorKind::Scope, Some(expiry::Why::Lacks));
        assert_eq!(lacks.fix, Fix::Token("work".into(), "Review permissions"));
        assert_ne!(refused.says, lacks.says);
        for kind in [ErrorKind::Network, ErrorKind::Timeout, ErrorKind::Limited, ErrorKind::Host] {
            let a = of(kind, None);
            assert_eq!(a.fix, Fix::Retry);
            assert!(!a.says.contains("http"), "{}", a.says);
        }
        let early = Alone::of(None, "acme/api", Some("work"), Some(held(expiry::Why::Refused))).unwrap();
        assert_eq!((early.says.as_str(), early.shows), (refused.says.as_str(), Shows::AsRead));
        assert_eq!(of(ErrorKind::Network, Some(expiry::Why::Refused)), refused);
        assert_eq!(Alone::of(None, "acme/api", Some("work"), None), None);
        let other = Alone::of(Some(&down(ErrorKind::Network)), "acme/web", Some("home"), None).unwrap();
        assert_eq!(other.says, of(ErrorKind::Network, None).says);
        assert_ne!(
            Alone::of(Some(&down(ErrorKind::Auth)), "acme/web", Some("home"), None).unwrap().says,
            of(ErrorKind::Auth, None).says
        );
    }

    #[test]
    fn one_repositorys_failure_names_it_and_a_missing_connection_is_said_with_its_fix() {
        // A 404 is the repository's: its connection's other repositories still answer.
        let lost = Alone::of(Some(&down(ErrorKind::NotFound)), "acme/webapp", Some("work"), None).unwrap();
        assert!(lost.says.contains("acme/webapp") && !lost.says.contains("work"), "{}", lost.says);
        let repo = RepoRef {
            provider: Some(murdock_core::forge::ProviderKind::Bitbucket),
            workspace: "acme".into(),
            repo: "webapp".into(),
        };
        let bitbucket = murdock_core::forge::ProviderKind::Bitbucket;
        for (why, fix) in [
            (Unusable::Gone, Fix::SignIn(bitbucket, "me".into())),
            (Unusable::SignedOut, Fix::SignIn(bitbucket, "me".into())),
            (Unusable::OtherHost, Fix::Choose(repo.clone())),
        ] {
            let one = Alone::unbound(&repo, &NoConnection::Unusable("me".into(), why)).unwrap();
            assert!(one.says.contains("me") && one.shows == Shows::GitAlone, "{}", one.says);
            assert!(one.detail.contains("Settings") || one.detail.contains("[[repos]]"), "{}", one.detail);
            assert_eq!(one.fix, fix);
        }
        let several = Alone::unbound(&repo, &NoConnection::Ambiguous(Vec::new())).unwrap();
        assert_eq!((several.fix, several.shows), (Fix::Choose(repo.clone()), Shows::GitAlone));
        assert!(several.says.contains("acme/webapp"), "{}", several.says);
        assert_eq!(Alone::unbound(&repo, &NoConnection::Missing), None);
    }

    /// A tidy fails before the list of the same repository has said that its host is away.
    #[gpui::test]
    fn a_tidy_that_failed_waits_for_what_the_list_says(cx: &mut gpui::TestAppContext) {
        let (main, cx, _fake, _, _dir) = crate::app::ops::asked_merge_wiring::window(cx);
        for away in [true, false] {
            main.update(cx, |m, _| {
                m.notices.toasts = Default::default();
                m.notices.unseen = None;
                m.repos.get_mut(0).unwrap().read.start(None);
                m.running.untidied.push((0, "tidy failed: no network".into(), ErrorKind::Other));
                m.tell_untidied();
                assert!(m.notices.toasts.is_empty() && m.notices.unseen.is_none());
                let repo = m.repos.get_mut(0).unwrap();
                repo.offline = away.then(|| down(ErrorKind::Network));
                repo.read.settle(super::super::Load::Ready(Vec::new()));
                m.tell_untidied();
                assert!(m.running.untidied.is_empty());
                assert_eq!((m.notices.toasts.is_empty(), m.notices.unseen.is_none()), (away, away));
                assert!(m.history.activity.iter().any(|a| a.text.contains("idy failed")));
            });
        }
    }
}
