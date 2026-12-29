//! The computer in use: which ask stands, and what the person said to it.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use super::is_number;

/// From the ask to the setup.
pub const LASTS: Duration = Duration::from_secs(5 * 60);

/// The computer that asks fetches each second. One that has not for so long was closed, or its ask was given up.
const GIVEN_UP: Duration = Duration::from_secs(10);

/// After so many asks in a row that nobody said yes to, none is shown for `QUIET`.
const UNANSWERED: u32 = 3;
const QUIET: Duration = Duration::from_secs(10 * 60);

/// One ask, as the card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub id: u64,
    /// What Tailscale calls the computer that asks.
    pub from: String,
    pub number: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Nothing,
    Yes,
    No,
}

struct Standing {
    asked: Asked,
    address: IpAddr,
    key_hash: String,
    since: Instant,
    fetched: Instant,
    said: Said,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Taken {
    /// Now, and never again.
    Setup,
    Waiting,
    No,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heard {
    Shown,
    Busy,
    Unreadable,
}

#[derive(Default)]
pub struct Desk {
    standing: Option<Standing>,
    last_id: u64,
    unanswered: u32,
    quiet_until: Option<Instant>,
}

impl Desk {
    fn ended(&mut self, now: Instant) {
        self.standing = None;
        self.unanswered += 1;
        if self.unanswered >= UNANSWERED {
            self.unanswered = 0;
            self.quiet_until = Some(now + QUIET);
        }
    }

    fn forget_late(&mut self, now: Instant) {
        let Some(s) = &self.standing else { return };
        let given_up = s.said == Said::Nothing && now.duration_since(s.fetched) >= GIVEN_UP;
        if given_up || now.duration_since(s.since) >= LASTS {
            let ended = if given_up { s.fetched + GIVEN_UP } else { s.since + LASTS };
            match s.said {
                Said::Nothing => self.ended(ended),
                Said::Yes | Said::No => self.standing = None,
            }
        }
    }

    fn of(&self, from: IpAddr, key: &str) -> Option<&Standing> {
        let key_hash = crate::remote::hash(key);
        self.standing.as_ref().filter(|s| s.address == from && s.key_hash == key_hash)
    }

    pub(super) fn ask(
        &mut self,
        now: Instant,
        address: IpAddr,
        from: &str,
        key_hash: &str,
        number: &str,
    ) -> Heard {
        self.forget_late(now);
        if !is_number(number) || key_hash.len() != 64 {
            return Heard::Unreadable;
        }
        if let Some(s) = &self.standing {
            // The same ask again, whose answer was lost.
            let again = s.address == address && s.key_hash == key_hash && s.asked.number == number;
            if again {
                return Heard::Shown;
            }
            if s.said != Said::No {
                return Heard::Busy;
            }
        }
        if self.quiet_until.is_some_and(|until| now < until) {
            return Heard::Busy;
        }
        self.last_id += 1;
        let asked = Asked { id: self.last_id, from: from.into(), number: number.into() };
        let key_hash = key_hash.into();
        self.standing =
            Some(Standing { asked, address, key_hash, since: now, fetched: now, said: Said::Nothing });
        Heard::Shown
    }

    pub(super) fn take(&mut self, now: Instant, from: IpAddr, key: &str) -> Taken {
        self.forget_late(now);
        match self.of(from, key).map(|s| s.said) {
            None => Taken::Unknown,
            Some(Said::Nothing) => {
                if let Some(s) = &mut self.standing {
                    s.fetched = now;
                }
                Taken::Waiting
            }
            Some(Said::No) => {
                self.standing = None;
                Taken::No
            }
            Some(Said::Yes) => {
                self.standing = None;
                self.unanswered = 0;
                Taken::Setup
            }
        }
    }

    pub(super) fn done(&mut self, now: Instant, from: IpAddr, key: &str) {
        self.forget_late(now);
        match self.of(from, key).map(|s| s.said) {
            Some(Said::Nothing) => self.ended(now),
            Some(_) => self.standing = None,
            None => {}
        }
    }

    /// The ask that waits for a yes or a no.
    pub fn asked(&mut self, now: Instant) -> Option<Asked> {
        self.forget_late(now);
        self.standing.as_ref().filter(|s| s.said == Said::Nothing).map(|s| s.asked.clone())
    }

    /// Whether an ask stands, or one has not heard yet what was said to it.
    pub(super) fn waits(&mut self, now: Instant) -> bool {
        self.forget_late(now);
        self.standing.is_some()
    }

    /// Whether the ask still stood.
    pub fn say(&mut self, now: Instant, id: u64, yes: bool) -> bool {
        if self.asked(now).is_none_or(|a| a.id != id) {
            return false;
        }
        if !yes {
            let said_no = self.standing.take();
            self.ended(now);
            self.standing = said_no;
        }
        if let Some(s) = &mut self.standing {
            s.said = if yes { Said::Yes } else { Said::No };
        }
        true
    }
}
