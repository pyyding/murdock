use super::Main;
use super::toasts::ToastAct;
use crate::off::Off;
use gpui::Context;
use murdock_core::forge::registry;
use murdock_core::notice::{self, Tone};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

const OFFLINE: &str = "offline";
const PROBE_EVERY: Duration = Duration::from_secs(15);
/// While the network is likely on its way back, as after a laptop is opened.
const PROBE_SOON: Duration = Duration::from_secs(2);
const SOON_FOR: Duration = Duration::from_secs(60);
const CONNECT_WITHIN: Duration = Duration::from_secs(3);
const READ_EVERY: Duration = Duration::from_secs(60);

impl super::state::Notices {
    pub(super) fn is_offline(&self) -> bool {
        self.offline.is_some()
    }

    pub(super) fn latch_offline(&mut self) -> bool {
        let first = self.offline.is_none();
        if first {
            tracing::info!(target: "murdock::ui", "offline");
            self.offline = Some(Instant::now());
        }
        self.retract(OFFLINE);
        first
    }

    pub(super) fn went_offline(&mut self) -> bool {
        if !self.latch_offline() {
            return false;
        }
        let said = notice::Said {
            title: "You're offline".into(),
            detail: Some("The host can't be reached; what's on screen is the last read".into()),
        };
        self.tell(Tone::Warning, OFFLINE, said, None, Some(ToastAct::Refresh));
        true
    }
}

impl crate::app::Repos {
    pub(in crate::app) fn probe_hosts(&self) -> Vec<&'static str> {
        if murdock_core::brand::rehearsed() {
            return Vec::new();
        }
        let mut hosts: Vec<&'static str> =
            self.iter().filter_map(|r| registry::info(r.session.forge.kind()).api_host).collect();
        hosts.sort_unstable();
        hosts.dedup();
        hosts
    }
}

impl crate::app::state::Notices {
    pub(super) fn quiet_offline(
        &mut self,
        tone: Tone,
        text: &str,
        line: Option<&str>,
        refresh: bool,
    ) -> bool {
        let unreachable = notice::unreachable(text)
            || line.is_some_and(|l| {
                Some(l) == notice::kind_line(murdock_core::forge::ErrorKind::Network)
                    || Some(l) == notice::kind_line(murdock_core::forge::ErrorKind::Timeout)
            });
        if !unreachable {
            return false;
        }
        self.went_offline();
        tone == Tone::Warning || refresh
    }
}

impl Main {
    pub(super) fn back_online(&mut self) {
        let Some(since) = self.notices.offline.take() else { return };
        tracing::info!(target: "murdock::ui", secs = since.elapsed().as_secs(), "online");
        self.notices.retract(OFFLINE);
        self.notice(Tone::Success, "back online: the host answers again");
    }

    pub(super) fn watch_online(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (mut since_read, mut probed) = (Instant::now(), Instant::now());
            let mut reached: Option<Instant> = None;
            loop {
                cx.background_executor().timer(PROBE_SOON).await;
                let Ok(Some(hosts)) = this.update(cx, |this, _| {
                    let away = this.notices.is_offline() || this.some_wait_for_a_network();
                    let offline = this.notices.offline.map(|at| at.elapsed());
                    let due = looks_now(offline, reached.map(|at| at.elapsed()), probed.elapsed());
                    (away && due && this.attended()).then(|| this.repos.probe_hosts())
                }) else {
                    if this.update(cx, |_, _| ()).is_err() {
                        break;
                    }
                    continue;
                };
                probed = Instant::now();
                let answered = if hosts.is_empty() {
                    since_read.elapsed() >= READ_EVERY
                } else {
                    cx.background_executor().off(move || hosts.iter().any(|h| reaches(h))).await
                };
                if !answered {
                    continue;
                }
                since_read = Instant::now();
                reached = Some(since_read);
                if this
                    .update(cx, |this, cx| {
                        tracing::info!(target: "murdock::ui", "a host answers: reading again");
                        if this.reading.detail.is_some() {
                            this.reload_detail(cx);
                        }
                        this.reload_list(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}

/// By how long ago it went offline, a host was last reached, and one was last looked for. One that is reached but whose
/// reads fail, as behind a hotel's sign-in page, is read again no sooner than every `PROBE_EVERY`.
fn looks_now(offline: Option<Duration>, reached: Option<Duration>, probed: Duration) -> bool {
    let soon = offline.is_some_and(|ago| ago < SOON_FOR) && reached.is_none_or(|ago| ago >= PROBE_EVERY);
    soon || probed >= PROBE_EVERY
}

fn reaches(host: &str) -> bool {
    host.to_socket_addrs()
        .map(|mut addrs| addrs.any(|a| TcpStream::connect_timeout(&a, CONNECT_WITHIN).is_ok()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_looked_for_sooner_only_in_the_first_minute() {
        let s = Duration::from_secs;
        assert!(looks_now(Some(s(4)), None, s(2)), "just gone: the network may be back in a moment");
        assert!(!looks_now(Some(s(61)), None, s(2)));
        assert!(looks_now(Some(s(61)), None, s(15)));
        assert!(!looks_now(Some(s(20)), Some(s(2)), s(2)), "reached, and its reads failed");
        assert!(looks_now(Some(s(20)), Some(s(15)), s(15)));
        assert!(!looks_now(None, None, s(2)), "something else waits for a network");
    }
}
