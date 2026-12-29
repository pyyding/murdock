//! Where the computer in use listens, and for whom.

use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use anyhow::Result;

use super::desk::{Desk, Heard, Taken};
use super::{ASK, Ask, Asked, DONE, HELLO, Hello, PORT, Setup, TAKE, Take, VERSION};
use crate::config::Config;
use crate::remote::http::{self, Bad, Request, Response};
use crate::remote::server::{self, Running};
use crate::remote::tailnet::{Me, Off, Tailnet};

/// Whoever is on the network may knock, and each knock asks Tailscale who it is.
const AT_ONCE: usize = 4;

/// What the computer in use sends once a person said yes, and what is told of it.
pub trait Sender: Send + Sync + 'static {
    fn setup(&self) -> Result<Setup>;
    /// An ask came, or ended.
    fn changed(&self) {}
    /// The setup went to the computer of this name, or why it did not.
    fn sent(&self, _to: &str, _went: Result<()>) {}
}

/// Why nobody can ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shut {
    /// Turned off by the person.
    Off,
    NoAccount,
    Tailscale(Off),
    /// Another window or command listens already.
    Taken,
}

impl std::fmt::Display for Shut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Shut::Off => f.write_str("asking this computer for its setup is turned off"),
            Shut::NoAccount => {
                f.write_str("no account is set up on this computer, so there is nothing to send")
            }
            Shut::Tailscale(off) => write!(f, "{off}"),
            Shut::Taken => write!(f, "another {} listens on this computer already", crate::brand::NAME),
        }
    }
}

impl std::error::Error for Shut {}

struct Inside {
    desk: Mutex<Desk>,
    tailnet: Tailnet,
    me: Me,
    sender: Box<dyn Sender>,
}

/// Open while it is held.
pub struct Door {
    inside: Arc<Inside>,
    running: Running,
}

impl Inside {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Nothing is read, and nothing said, before Tailscale tells that the caller is the same person's.
    fn answer(&self, stream: TcpStream) {
        let Ok(from) = stream.peer_addr() else { return };
        let Some(name) = self.tailnet.own_computer(&self.me, from) else { return };
        if stream.set_write_timeout(Some(http::READ_TIMEOUT)).is_err() {
            return;
        }
        let response = match http::read_request(&stream, |_, _| http::MAX_REQUEST) {
            Ok(r) => self.handle(from.ip().to_canonical(), &name, &r),
            Err(Bad::Status(status, why)) => Answer::Says(Response::error(status, why)),
            Err(Bad::Gone) => return,
        };
        let (response, read) = match response {
            Answer::Says(response) => (response, None),
            Answer::Gives => match self.sender.setup() {
                // The system can ask a person before it gives the tokens, and by then nobody may wait for them.
                Ok(_) if http::hung_up(&stream) => return self.sender.sent(&name, Err(gone(&name))),
                Ok(setup) => (Response::json(200, &setup), Some(Ok(()))),
                Err(e) => (Response::error(500, "unreadable"), Some(Err(e))),
            },
        };
        let written = http::write_response(&stream, &response, false);
        // Only now: a command that ends once it is told would cut the answer off.
        if let Some(read) = read {
            self.sender.sent(&name, read.and(written.map_err(|_| gone(&name))));
        }
    }

    fn handle(&self, from: IpAddr, name: &str, r: &Request) -> Answer {
        let unread = || Answer::Says(Response::error(400, "that is not what this route reads"));
        let done = |status| Answer::Says(Response::json(status, &()));
        let error = |status, why| Answer::Says(Response::error(status, why));
        if r.from_page {
            return error(403, "no web page asks this");
        }
        let now = Instant::now();
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", HELLO) => Answer::Says(Response::json(200, &Hello { bring: VERSION })),
            ("POST", ASK) => {
                let Ok(ask) = serde_json::from_slice::<Ask>(&r.body) else { return unread() };
                if ask.bring != VERSION {
                    return error(426, "another version");
                }
                let heard = self.desk().ask(now, from, name, &ask.key_hash, &ask.number);
                match heard {
                    Heard::Shown => {
                        self.sender.changed();
                        done(202)
                    }
                    Heard::Busy => error(409, "busy"),
                    Heard::Unreadable => unread(),
                }
            }
            ("POST", TAKE) => {
                let Ok(Take { key }) = serde_json::from_slice::<Take>(&r.body) else { return unread() };
                let taken = self.desk().take(now, from, &key.0);
                match taken {
                    Taken::Waiting => done(202),
                    Taken::No => error(403, "no"),
                    Taken::Unknown => error(410, "over"),
                    Taken::Setup => Answer::Gives,
                }
            }
            ("POST", DONE) => {
                let Ok(Take { key }) = serde_json::from_slice::<Take>(&r.body) else { return unread() };
                self.desk().done(now, from, &key.0);
                self.sender.changed();
                done(200)
            }
            _ => error(404, "no such route"),
        }
    }
}

fn gone(name: &str) -> anyhow::Error {
    anyhow::anyhow!("{name} did not wait for it: ask again there")
}

enum Answer {
    Says(Response),
    /// The one with tokens in it.
    Gives,
}

impl Door {
    /// Opens only where there is something to send, where the person did not turn it off, and where Tailscale says
    /// who calls.
    pub fn open(cfg: &Config, sender: Box<dyn Sender>) -> Result<Door, Shut> {
        let (tailnet, me) = Self::place(cfg)?;
        Self::at(PORT, tailnet, me, sender)
    }

    /// Where it would listen now.
    pub fn place(cfg: &Config) -> Result<(Tailnet, Me), Shut> {
        if !cfg.sends_setup() {
            return Err(Shut::Off);
        }
        if cfg.connections.is_empty() {
            return Err(Shut::NoAccount);
        }
        let tailnet = Tailnet::here().ok_or(Shut::Tailscale(Off::NotInstalled))?;
        let me = tailnet.me().map_err(Shut::Tailscale)?;
        Ok((tailnet, me))
    }

    pub fn at(port: u16, tailnet: Tailnet, me: Me, sender: Box<dyn Sender>) -> Result<Door, Shut> {
        let addr = SocketAddr::new(me.address, port);
        let inside = Arc::new(Inside { desk: Mutex::default(), tailnet, me, sender });
        let answers = inside.clone();
        let running = server::listen(addr, AT_ONCE, move |stream| answers.answer(stream)).map_err(|e| {
            tracing::debug!(target: "murdock::remote", "{e:#}");
            Shut::Taken
        })?;
        Ok(Door { inside, running })
    }

    /// Whether it still listens where it would open now.
    pub fn stands(&self, me: &Me) -> bool {
        self.inside.me == *me
    }

    pub fn addr(&self) -> SocketAddr {
        self.running.addr
    }

    pub fn asked(&self) -> Option<Asked> {
        self.inside.desk().asked(Instant::now())
    }

    /// Whether an ask stands, or one has not heard yet what was said to it.
    pub fn waits(&self) -> bool {
        self.inside.desk().waits(Instant::now())
    }

    pub fn say(&self, id: u64, yes: bool) -> bool {
        self.inside.desk().say(Instant::now(), id, yes)
    }
}
