//! What Tailscale says of the person's own computers, and of who calls this one.

use std::io::Read as _;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::brand;

/// The program a made-up run asks. Without it such a run knows of no Tailscale: never of the person's own.
pub const PROGRAM_ENV: &str = crate::env_var!("TAILSCALE");

/// The App Store's Tailscale puts no command on `PATH`.
const IN_THE_APP: &str = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";

const ANSWERS_WITHIN: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
pub struct Tailnet {
    program: PathBuf,
}

/// A computer signed in to Tailscale as the same person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    /// What Tailscale calls it.
    pub name: String,
    pub system: String,
    pub address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computers {
    pub here: Computer,
    pub others: Vec<Computer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Off {
    NotInstalled,
    /// Not running, signed out, or no answer.
    Silent,
    /// Every tagged machine of a network is one user to Tailscale, so none tells who a person is.
    Tagged,
}

impl std::fmt::Display for Off {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Off::NotInstalled => "Tailscale is not installed on this computer",
            Off::Silent => "Tailscale is off on this computer",
            Off::Tagged => "this computer has a tag on Tailscale, so it is nobody's own there",
        })
    }
}

impl std::error::Error for Off {}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    #[serde(default)]
    backend_state: String,
    #[serde(rename = "Self")]
    me: Option<Node>,
    peer: Option<std::collections::BTreeMap<String, Node>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Node {
    #[serde(rename = "UserID")]
    user: Option<u64>,
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "OS", default)]
    system: String,
    #[serde(rename = "TailscaleIPs")]
    addresses: Option<Vec<IpAddr>>,
    #[serde(default)]
    online: bool,
    tags: Option<Vec<String>>,
    /// Somebody else's, shared into this network.
    #[serde(default)]
    sharee_node: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WhoIs {
    node: Caller,
    user_profile: Profile,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Caller {
    user: u64,
    name: String,
    tags: Option<Vec<String>>,
    sharer: Option<u64>,
}

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "ID")]
    id: u64,
}

#[cfg(test)]
impl Me {
    /// A test calls from the address it listens on.
    pub(super) fn forget_addresses(&mut self) {
        self.all.clear();
    }
}

impl WhoIs {
    fn is(&self, user: u64) -> bool {
        let shared = self.node.sharer.is_some_and(|s| s != 0);
        self.node.user == user && self.user_profile.id == user && !some(&self.node.tags) && !shared
    }
}

/// This computer on Tailscale, and whose it is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    pub address: IpAddr,
    user: u64,
    all: Vec<IpAddr>,
}

fn some(tags: &Option<Vec<String>>) -> bool {
    tags.as_ref().is_some_and(|t| !t.is_empty())
}

/// `astrid-macbook.tail1a2b.ts.net.` as a person knows it.
fn short(dns_name: &str) -> Option<String> {
    let name = dns_name.split('.').next().unwrap_or_default();
    let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    plain.then(|| name.to_string())
}

/// A phone or a television has none of a person's setup.
fn runs_the_app(system: &str) -> bool {
    ["linux", "macos"].iter().any(|s| system.eq_ignore_ascii_case(s))
}

impl Node {
    fn computer(&self) -> Option<Computer> {
        let addresses = self.addresses.as_deref().unwrap_or_default();
        let address = addresses.iter().find(|a| a.is_ipv4()).or(addresses.first())?;
        Some(Computer { name: short(&self.dns_name)?, system: self.system.clone(), address: *address })
    }
}

impl Tailnet {
    pub fn asks(program: impl Into<PathBuf>) -> Self {
        Self { program: program.into() }
    }

    pub fn here() -> Option<Self> {
        if brand::whose() != brand::Whose::Theirs || brand::rehearsed() {
            return std::env::var_os(PROGRAM_ENV).filter(|p| !p.is_empty()).map(Self::asks);
        }
        let on_path = std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path).map(|d| d.join("tailscale")).find(|p| p.is_absolute() && p.is_file())
        });
        let in_the_app =
            || Some(PathBuf::from(IN_THE_APP)).filter(|p| cfg!(target_os = "macos") && p.is_file());
        on_path.or_else(in_the_app).map(Self::asks)
    }

    fn says<T: serde::de::DeserializeOwned>(&self, args: &[&str]) -> Option<T> {
        let mut child = Command::new(&self.program)
            .args(args)
            .env("TAILSCALE_BE_CLI", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = child.stdout.take()?;
        let read = crate::work::spawn("tailscale", move || {
            let mut said = Vec::new();
            out.read_to_end(&mut said).ok().map(|_| said)
        });
        let since = Instant::now();
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if since.elapsed() < ANSWERS_WITHIN => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        let said = read.join().ok()??;
        ended.then(|| serde_json::from_slice(&said).ok()).flatten()
    }

    fn status(&self, peers: bool) -> Result<Status, Off> {
        let args = ["status", "--json", if peers { "--peers=true" } else { "--peers=false" }];
        let status: Status = self.says(&args).ok_or(Off::Silent)?;
        match (&status.me, status.backend_state.as_str()) {
            (Some(me), "Running") if some(&me.tags) => Err(Off::Tagged),
            (Some(_), "Running") => Ok(status),
            _ => Err(Off::Silent),
        }
    }

    /// The person's computers that are on, by name.
    pub fn computers(&self) -> Result<Computers, Off> {
        let status = self.status(true)?;
        let me = status.me.ok_or(Off::Silent)?;
        let user = me.user.ok_or(Off::Silent)?;
        let theirs = |n: &&Node| {
            n.user == Some(user) && !some(&n.tags) && !n.sharee_node && n.online && runs_the_app(&n.system)
        };
        let mut others: Vec<Computer> = status
            .peer
            .iter()
            .flat_map(|all| all.values())
            .filter(theirs)
            .filter_map(Node::computer)
            .collect();
        others.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Computers { here: me.computer().ok_or(Off::Silent)?, others })
    }

    /// This computer, once Tailscale also says who a caller is.
    pub fn me(&self) -> Result<Me, Off> {
        let me = self.status(false)?.me.ok_or(Off::Silent)?;
        let address = me.computer().ok_or(Off::Silent)?.address;
        let me = Me { user: me.user.ok_or(Off::Silent)?, address, all: me.addresses.unwrap_or_default() };
        let said = self.whois(SocketAddr::new(address, 1)).ok_or(Off::Silent)?;
        if said.is(me.user) { Ok(me) } else { Err(Off::Silent) }
    }

    fn whois(&self, from: SocketAddr) -> Option<WhoIs> {
        self.says(&["whois", "--json", &from.to_string()])
    }

    /// What Tailscale calls the computer at `from`, only where it is another one of the same person's as `me`.
    pub fn own_computer(&self, me: &Me, from: SocketAddr) -> Option<String> {
        let from = SocketAddr::new(from.ip().to_canonical(), from.port());
        if me.all.contains(&from.ip()) {
            return None;
        }
        let said = self.whois(from)?;
        said.is(me.user).then(|| short(&said.node.name)).flatten()
    }
}
