//! An in-process HTTP server for tests: routes are the paths a test expects the client to
//! hit, answers are what it should get, and everything it saw — method, path, auth header,
//! body — is kept for the test to assert on. One thread per connection, `Connection: close`.
//! Behind the `testing` feature so it stays out of the app.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// How long an answer is held for a question that does not come, so that the test fails and does not hang.
const NEVER_ASKED: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub auth: Option<String>,
    pub body: String,
}

pub struct Route {
    method: &'static str,
    path: String,
    /// What each hit answers, in order; the last one answers every hit after it.
    answers: Vec<(u16, String)>,
    /// A `Location` header on the answer, for a 202.
    location: Option<String>,
    /// The answer ends before the body it promised.
    cut_off: bool,
    /// The path that is asked before this answers.
    after: Option<String>,
    hits: AtomicUsize,
}

pub fn route(method: &'static str, path: impl Into<String>, status: u16, body: impl Into<String>) -> Route {
    route_then(method, path, &[(status, &body.into())])
}

/// A route whose answer changes from one hit to the next: a host that fails, then recovers.
pub fn route_then(method: &'static str, path: impl Into<String>, answers: &[(u16, &str)]) -> Route {
    Route {
        method,
        path: path.into(),
        answers: answers.iter().map(|(s, b)| (*s, (*b).to_string())).collect(),
        location: None,
        cut_off: false,
        after: None,
        hits: AtomicUsize::new(0),
    }
}

impl Route {
    pub fn with_location(mut self, location: impl Into<String>) -> Self {
        self.location = Some(location.into());
        self
    }

    /// The status arrives and the body breaks off: the request was taken, its answer is not read.
    pub fn cut_off(mut self) -> Self {
        self.cut_off = true;
        self
    }

    /// The answer is held back until `path` was asked too: the test decides which comes first, not the computer.
    pub fn after(mut self, path: impl Into<String>) -> Self {
        self.after = Some(path.into());
        self
    }
}

pub struct Server {
    pub base: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    gone: Arc<AtomicBool>,
}

/// It stops listening with the test, so a campaign of thousands does not run out of files.
impl Drop for Server {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.base.trim_start_matches("http://"));
    }
}

impl Server {
    pub fn find(&self, method: &str, path: &str) -> Seen {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .find(|s| s.method == method && s.path == path)
            .cloned()
            .unwrap_or_else(|| panic!("{method} {path} not seen; got {seen:#?}"))
    }

    /// Every request to `path`, in order — for endpoints hit more than once.
    pub fn find_all(&self, method: &str, path: &str) -> Vec<Seen> {
        let seen = self.seen.lock().unwrap();
        seen.iter().filter(|s| s.method == method && s.path == path).cloned().collect()
    }

    /// The body of the one request to `path`, decoded.
    pub fn json(&self, method: &str, path: &str) -> serde_json::Value {
        serde_json::from_str(&self.find(method, path).body).expect("a JSON body")
    }
}

/// Routes are built after binding so bodies can carry the server's own URL (pagination
/// `next` links).
// A fake host for tests, in a crate with nothing of the app's (so no `murdock_core::work`): its
// threads answer one request each and walk nothing.
#[allow(clippy::disallowed_methods)]
pub fn serve(routes: impl FnOnce(&str) -> Vec<Route>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes = Arc::new(routes(&base));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_w = seen.clone();
    let came = Arc::new(Condvar::new());
    let gone = Arc::new(AtomicBool::new(false));
    let stop = gone.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let (routes, seen, came) = (routes.clone(), seen_w.clone(), came.clone());
            thread::spawn(move || handle(stream, &routes, &seen, &came));
        }
    });
    Server { base, seen, gone }
}

fn handle(mut stream: TcpStream, routes: &[Route], seen: &Mutex<Vec<Seen>>, came: &Condvar) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, content_length) = loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let len = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())
                })
                .unwrap_or(0usize);
            break (pos + 4, len);
        }
    };
    while buf.len() < head_end + content_length {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.lines();
    let mut parts = lines.next().unwrap_or("").split(' ');
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let auth = lines
        .find_map(|l| l.strip_prefix("Authorization: ").or_else(|| l.strip_prefix("authorization: ")))
        .map(str::to_string);
    let body =
        String::from_utf8_lossy(&buf[head_end..(head_end + content_length).min(buf.len())]).to_string();
    seen.lock().unwrap().push(Seen { method: method.clone(), path: path.clone(), auth, body });
    came.notify_all();

    let (status, body, location, cut_off) = match routes.iter().find(|r| r.method == method && r.path == path)
    {
        Some(r) => {
            if let Some(first) = &r.after {
                let not_yet = |seen: &mut Vec<Seen>| !seen.iter().any(|s| s.path == *first);
                drop(came.wait_timeout_while(seen.lock().unwrap(), NEVER_ASKED, not_yet).unwrap());
            }
            let hit = r.hits.fetch_add(1, Ordering::SeqCst);
            let (status, body) = r.answers[hit.min(r.answers.len() - 1)].clone();
            (status, body, r.location.clone(), r.cut_off)
        }
        None => (404, format!(r#"{{"error":{{"message":"no route for {method} {path}"}}}}"#), None, false),
    };
    let mut headers = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len() + if cut_off { 64 } else { 0 }
    );
    if let Some(l) = location {
        headers.push_str(&format!("Location: {l}\r\n"));
    }
    let _ = stream.write_all(format!("{headers}\r\n{body}").as_bytes());
    let _ = stream.flush();
}
