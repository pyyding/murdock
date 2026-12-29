//! The new computer: it asks, shows the number and waits.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use super::desk::LASTS;
use super::{ASK, Ask, DONE, HELLO, Hello, Secret, Setup, TAKE, Take, VERSION, number};

/// The other computer reads its tokens before it answers, and its system may ask a person first.
const YES_AND_READ: Duration = Duration::from_secs(90);

const EACH: Duration = Duration::from_secs(1);

/// What a computer says when it is asked whether the app is open there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    Yes,
    OtherVersion,
    No,
}

/// How an ask ended without a setup. None of them repeats what came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    No,
    Nobody,
    Busy,
    OtherVersion,
    /// A yes, and then its tokens or settings could not be read there.
    Unreadable,
    /// Sent, and it did not arrive whole.
    Lost,
    Away,
    Stopped,
}

impl Ended {
    pub fn says(self, name: &str) -> String {
        let app = crate::brand::NAME;
        match self {
            Ended::No => format!("{name} said no"),
            Ended::Nobody => format!("Nobody answered on {name}"),
            Ended::Busy => {
                format!("{name} takes no ask now: another one waits there, or too many went unanswered")
            }
            Ended::OtherVersion => format!("{name} runs another version of {app}: update both"),
            Ended::Unreadable => format!("{name} could not read its own accounts, so it sent nothing"),
            Ended::Lost => format!("The connection to {name} broke off, and nothing was saved"),
            Ended::Away => format!("{name} does not answer: open {app} there"),
            Ended::Stopped => "Stopped".into(),
        }
    }
}

/// No proxy and no other address: what comes back goes from the one computer to the other only.
fn agent(within: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(within))
        .timeout_connect(Some(Duration::from_secs(3)))
        .http_status_as_error(false)
        .proxy(None)
        .max_redirects(0)
        .build()
        .into()
}

fn url(to: SocketAddr, path: &str) -> String {
    format!("http://{to}{path}")
}

pub fn answers(to: SocketAddr) -> Answers {
    let Ok(mut said) = agent(Duration::from_secs(6)).get(url(to, HELLO)).call() else { return Answers::No };
    match said.body_mut().read_json::<Hello>() {
        Ok(hello) if hello.bring == VERSION => Answers::Yes,
        Ok(_) => Answers::OtherVersion,
        Err(_) => Answers::No,
    }
}

pub struct Asking {
    to: SocketAddr,
    key: Secret,
    pub number: String,
}

impl Asking {
    pub fn of(to: SocketAddr) -> Self {
        Self { to, key: Secret(crate::remote::secret("")), number: number() }
    }

    fn post(&self, path: &str, body: &impl serde::Serialize, within: Duration) -> Option<Said> {
        let mut said = agent(within).post(url(self.to, path)).send_json(body).ok()?;
        let status = said.status().as_u16();
        Some(Said { status, body: said.body_mut().read_to_string().ok() })
    }

    /// Puts the card up there. Not answered at once, it is `Away`.
    pub fn knock(&self) -> Result<(), Ended> {
        let body =
            Ask { bring: VERSION, key_hash: crate::remote::hash(&self.key.0), number: self.number.clone() };
        match self.post(ASK, &body, Duration::from_secs(10)).ok_or(Ended::Away)?.status {
            202 => Ok(()),
            426 => Err(Ended::OtherVersion),
            409 => Err(Ended::Busy),
            _ => Err(Ended::Away),
        }
    }

    /// Waits for the yes, through a network that goes and comes back, until `stop`.
    pub fn wait(&self, stop: impl Fn() -> bool) -> Result<Setup, Ended> {
        self.wait_for(LASTS, stop)
    }

    pub(super) fn wait_for(&self, lasts: Duration, stop: impl Fn() -> bool) -> Result<Setup, Ended> {
        let since = Instant::now();
        let mut broke_off = false;
        loop {
            if stop() {
                self.end();
                return Err(Ended::Stopped);
            }
            if since.elapsed() >= lasts {
                self.end();
                return Err(Ended::Nobody);
            }
            let said = self.post(TAKE, &Take { key: self.key.clone() }, YES_AND_READ);
            match said.as_ref().map(|s| s.status) {
                None => broke_off = true,
                Some(202) => broke_off = false,
                Some(200) => {
                    let whole = said.and_then(|s| serde_json::from_str(&s.body?).ok());
                    self.end();
                    return whole.ok_or(Ended::Lost);
                }
                Some(403) => return Err(Ended::No),
                Some(410) if broke_off => return Err(Ended::Lost),
                Some(410) => return Err(Ended::Nobody),
                Some(500) => return Err(Ended::Unreadable),
                Some(_) => return Err(Ended::Lost),
            }
            let next = Instant::now() + EACH.min(lasts / 10);
            while Instant::now() < next && !stop() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    #[cfg(test)]
    pub(super) fn take_body(&self) -> String {
        serde_json::to_string(&Take { key: self.key.clone() }).unwrap()
    }

    fn end(&self) {
        let _ = self.post(DONE, &Take { key: self.key.clone() }, Duration::from_secs(3));
    }
}

struct Said {
    status: u16,
    body: Option<String>,
}
