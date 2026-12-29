use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};

use super::api::{self, MachineInfo, PairRequest, PairResponse, PushRequest, PushResponse};
use super::contract;
use super::grants::{Grant, Grants, Scope};
use super::http::{self, Bad, Request, Response};
use super::machine::Machine;
use super::phone::Phone;
use crate::forge::Forge;
use crate::forge::kept::Away;
use crate::git::Git;
use crate::git::journal::{self, By, Recording};
use crate::now;
use crate::session::Session;
use crate::stack::{self, Store};

const MAX_WORKERS: usize = 32;

pub const DEFAULT_PORT: u16 = 7457;

#[derive(Clone)]
pub struct Owned {
    pub id: String,
    pub git: Git,
    pub forge: Arc<dyn Forge>,
    /// What the person calls the account it is read with.
    pub account: Option<String>,
}

pub trait Owner: Send + Sync {
    fn repositories(&self) -> Vec<Owned>;
    fn sessions(&self, _fresh: bool) -> Vec<Arc<Session>> {
        Vec::new()
    }
    fn reopen(&self) -> bool {
        false
    }
    fn unopened(&self) -> Option<String> {
        None
    }
    fn changed(&self, _what: &str) {}
}

impl Owner for Vec<Owned> {
    fn repositories(&self) -> Vec<Owned> {
        self.clone()
    }
}

pub struct Daemon {
    dir: PathBuf,
    owner: Box<dyn Owner>,
    phone: Phone,
}

fn in_tailscale_v4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (b & 0xc0) == 64
}

fn in_tailscale_v6(ip: std::net::Ipv6Addr) -> bool {
    ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0]
}

pub fn check_bind(ip: IpAddr) -> Result<()> {
    let ok = match ip {
        IpAddr::V4(v4) => v4.is_loopback() || in_tailscale_v4(v4),
        IpAddr::V6(v6) => v6.is_loopback() || in_tailscale_v6(v6),
    };
    if !ok {
        bail!("refusing to listen on {ip}: only loopback or a Tailscale address (--tailscale)");
    }
    Ok(())
}

pub fn tailscale_ip() -> Result<IpAddr> {
    let out = std::process::Command::new("tailscale")
        .args(["ip", "-4"])
        .output()
        .context("run `tailscale ip -4`")?;
    anyhow::ensure!(
        out.status.success(),
        "`tailscale ip -4`: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next().unwrap_or_default().trim();
    first.parse().with_context(|| format!("`tailscale ip -4` said `{first}`"))
}

impl Daemon {
    pub fn new(dir: PathBuf, owner: Box<dyn Owner>) -> Self {
        let phone = Phone::kept_in(&dir);
        Daemon { dir, owner, phone }
    }

    fn machine(&self) -> Result<MachineInfo> {
        let m = Machine::load_or_create(&self.dir, None)?;
        Ok(MachineInfo { id: m.id, name: m.name, api: api::VERSION })
    }

    pub fn handle(&self, r: &Request) -> Response {
        let path = r.path.split('?').next().unwrap_or_default();
        if let Some(who) = contract::behind(path, &contract::routes()) {
            let name = self.machine().map(|m| m.name).unwrap_or_else(|_| "This computer".into());
            tracing::warn!(target: "murdock::remote", "{} {path}: {who:?} is too old", r.method);
            return Response::error(426, &who.says(&name));
        }
        let out = match (r.method.as_str(), path) {
            ("GET", "/v1/machine") => self.machine().map(|m| Response::json(200, &m)),
            ("POST", "/v1/pair") => self.pair(r),
            ("GET", "/v1/repos") => self.authorized(r, path, Scope::Read, |_| self.repos()),
            ("GET", "/v1/usage") => self.authorized(r, path, Scope::Read, |_| self.usage()),
            ("POST", "/v1/push") => self.authorized(r, path, Scope::Act, |_| self.push(r)),
            (m, p) if Phone::serves(m, p) => self.authorized(r, p, Scope::Read, |g| {
                Ok(self.phone.answer(self.owner.as_ref(), &self.machine()?.name, g, r, p))
            }),
            _ => self.machine().map(|m| Response::error(404, &contract::mismatch(&m.name))),
        };
        let out = out.unwrap_or_else(|e| {
            tracing::warn!(target: "murdock::remote", "{} {path}: {e:#}", r.method);
            Response::error(500, &format!("{e:#}"))
        });
        debug_assert!(
            out.status != 200 || out.file.is_some() || contract::keeps(path, &out.body),
            "{path} answers something else than its table says: {}",
            out.body
        );
        out
    }

    fn authorized(
        &self,
        r: &Request,
        path: &str,
        need: Scope,
        then: impl FnOnce(&Grant) -> Result<Response>,
    ) -> Result<Response> {
        match Grants::at(&self.dir).check(r.bearer.as_deref(), need, now()) {
            Ok(g) => {
                let began = std::time::Instant::now();
                let out = then(&g);
                tracing::info!(target: "murdock::remote", "{} {path} by {} ({}) ms={}", r.method, g.client_name, g.id, began.elapsed().as_millis());
                out
            }
            Err(refusal) => {
                tracing::warn!(target: "murdock::remote", "{} {path} refused: {}", r.method, refusal.logged());
                Ok(Response::error(refusal.status(), &refusal.to_string()))
            }
        }
    }

    fn pair(&self, r: &Request) -> Result<Response> {
        let Ok(p) = serde_json::from_slice::<PairRequest>(&r.body) else {
            return Ok(Response::error(400, "expected {code, client: {id, name}}"));
        };
        match Grants::at(&self.dir).redeem(&p.code, &p.client.name, now()) {
            Ok((token, g)) => {
                tracing::info!(target: "murdock::remote", "paired {} as {} ({:?})", p.client.name, g.id, g.scope);
                Ok(Response::json(200, &PairResponse { machine: self.machine()?, token, scope: g.scope }))
            }
            Err(e) => Ok(Response::error(401, &format!("{e:#}"))),
        }
    }

    fn repos(&self) -> Result<Response> {
        let read = |o: &Owned| {
            o.forge.invalidate_cache();
            read_repo(o)
        };
        let repos = self.owner.repositories().iter().map(read).collect();
        Ok(Response::json(200, &api::Repos { machine: self.machine()?, repos }))
    }

    fn usage(&self) -> Result<Response> {
        let repos = self
            .owner
            .repositories()
            .iter()
            .map(|o| api::RepoUsage {
                repo: o.id.clone(),
                stats: crate::usage::Stats::gather([o.git.git_common_dir()]),
            })
            .collect();
        Ok(Response::json(200, &api::UsageReport { machine: self.machine()?, repos }))
    }

    fn owned(&self, asked: &str) -> Result<Owned, (u16, String)> {
        super::the_one(self.owner.repositories(), asked, |o| (o.account.clone(), o.id.clone()))
    }

    fn push(&self, r: &Request) -> Result<Response> {
        let Ok(p) = serde_json::from_slice::<PushRequest>(&r.body) else {
            return Ok(Response::error(400, "expected {repo, branch}"));
        };
        let o = match self.owned(&p.repo) {
            Ok(o) => o,
            Err((status, why)) => return Ok(Response::error(status, &why)),
        };
        if p.branch.starts_with('-') || !o.git.branch_exists(&p.branch) {
            return Ok(Response::error(404, &format!("{}: no branch {} in this checkout", p.repo, p.branch)));
        }
        let push = |git: &Recording| {
            stack::push_branch_with(git, Some(o.forge.as_ref()), &p.branch, &stack::Yes::default())
        };
        let what = format!("push {}", p.branch);
        match journal::recorded(&o.git, By::Computer, what, push).and_then(|(out, _)| out) {
            Ok(said) => Ok(Response::json(
                200,
                &PushResponse {
                    machine: self.machine()?,
                    repo: o.id.clone(),
                    checkout: o.git.root().display().to_string(),
                    said,
                },
            )),
            Err(e) => Ok(Response::error(409, &format!("{e:#}"))),
        }
    }

    pub fn spawn(self, addr: SocketAddr) -> Result<Running> {
        let daemon = Arc::new(self);
        let d = daemon.clone();
        // A request reads what the app reads (a change, its Reach), on a stack as big.
        let running = listen(addr, MAX_WORKERS, move |stream| d.answer(stream))?;
        if Grants::at(&daemon.dir).list().is_ok_and(|all| !all.is_empty()) {
            crate::work::spawn("server", move || daemon.phone.warm(daemon.owner.as_ref()));
        }
        Ok(running)
    }

    fn answer(&self, stream: TcpStream) {
        if stream.set_write_timeout(Some(http::READ_TIMEOUT)).is_err() {
            return;
        }
        let most = |path: &str, bearer: Option<&str>| match path {
            "/v1/artifact/add" if Grants::at(&self.dir).check(bearer, Scope::Act, now()).is_ok() => {
                http::MAX_PICTURE
            }
            _ => http::MAX_REQUEST,
        };
        let (response, gzip) = match http::read_request(&stream, most) {
            Ok(r) => (self.handle(&r), r.gzip),
            Err(Bad::Status(status, why)) => (Response::error(status, why), false),
            Err(Bad::Gone) => return,
        };
        let _ = http::write_response(&stream, &response, gzip);
    }
}

/// Answers each connection on a thread of its own, `most` at a time. One more is closed unread.
pub(super) fn listen(
    addr: SocketAddr,
    most: usize,
    answer: impl Fn(TcpStream) + Send + Sync + 'static,
) -> Result<Running> {
    check_bind(addr.ip())?;
    let listener = TcpListener::bind(addr).with_context(|| format!("listen on {addr}"))?;
    // A caller that is gone again before it is taken does not hold the loop.
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let answer = Arc::new(answer);
    let thread = crate::work::spawn("server", move || {
        let workers = Arc::new(());
        while !flag.load(Ordering::SeqCst) {
            if !somebody_calls(&listener) {
                continue;
            }
            let Ok((stream, _)) = listener.accept() else { continue };
            if flag.load(Ordering::SeqCst) || stream.set_nonblocking(false).is_err() {
                continue;
            }
            if Arc::strong_count(&workers) > most {
                continue;
            }
            let slot = workers.clone();
            let answer = answer.clone();
            if let Err(e) = crate::work::try_spawn("connection", move || {
                let _slot = slot;
                answer(stream);
            }) {
                tracing::warn!("could not start a connection worker: {e}");
            }
        }
    });
    Ok(Running { addr, stop, thread: Some(thread) })
}

pub struct Running {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    pub fn wait(mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Waits for a caller, and looks up now and then: an address that is gone, as a tailnet's when it is turned off,
/// can not be called to end the wait.
#[cfg(unix)]
fn somebody_calls(listener: &TcpListener) -> bool {
    let fd = std::os::fd::AsRawFd::as_raw_fd(listener);
    let mut calls = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: one pollfd that lives through the call, of a socket that `listener` holds open.
    unsafe { libc::poll(&mut calls, 1, LOOKS_UP) > 0 }
}

#[cfg(not(unix))]
fn somebody_calls(_: &TcpListener) -> bool {
    std::thread::sleep(std::time::Duration::from_millis(50));
    true
}

/// In milliseconds.
#[cfg(unix)]
const LOOKS_UP: libc::c_int = 2000;

fn wake_accept_loop(addr: SocketAddr) {
    let _ = TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(200));
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        wake_accept_loop(self.addr);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn read_repo(o: &Owned) -> api::Repo {
    let read = |forge: &dyn Forge| -> Result<(Vec<api::Row>, Vec<api::LocalRow>)> {
        let store = Store::load(&o.git)?;
        let rows = stack::branch_states(&o.git, forge, &store, &[])?;
        let local = stack::local_prs(&o.git, forge, &store)?;
        Ok((rows.iter().map(Into::into).collect(), local.iter().map(Into::into).collect()))
    };
    let (rows, host_down, error) = match read(o.forge.as_ref()) {
        Ok(rows) => (Some(rows), None, None),
        Err(e) => match read(&Away::of(o.forge.as_ref())) {
            Ok(rows) => (Some(rows), Some(format!("{e:#}")), None),
            Err(_) => (None, None, Some(format!("{e:#}"))),
        },
    };
    let (in_flight, local_prs) = rows.unwrap_or_default();
    api::Repo {
        id: o.id.clone(),
        checkout: o.git.root().display().to_string(),
        in_flight,
        local_prs,
        host_down,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_connections_cannot_start_unbounded_workers() {
        use std::io::Read as _;
        let dir = tempfile::tempdir().unwrap();
        let daemon = Daemon::new(dir.path().into(), Box::new(Vec::<Owned>::new()))
            .spawn("127.0.0.1:0".parse().unwrap())
            .unwrap();
        let connect = || TcpStream::connect(daemon.addr).unwrap();
        let _busy: Vec<_> = (0..MAX_WORKERS).map(|_| connect()).collect();
        let mut extra = connect();
        extra.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        assert_eq!(extra.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn only_loopback_and_tailnet_addresses_are_bound() {
        for ok in ["127.0.0.1", "::1", "100.64.0.1", "100.127.255.254", "fd7a:115c:a1e0::1"] {
            assert!(check_bind(ok.parse().unwrap()).is_ok(), "{ok}");
        }
        for no in ["0.0.0.0", "::", "192.168.1.10", "10.0.0.1", "100.128.0.1", "8.8.8.8"] {
            assert!(check_bind(no.parse().unwrap()).is_err(), "{no}");
        }
    }
}
