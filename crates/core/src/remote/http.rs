use std::io::{BufRead as _, BufReader, Read as _, Seek as _, Write as _};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use crate::text::decode;

pub const MAX_REQUEST: usize = 64 * 1024;
pub const MAX_PICTURE: usize = 15 * 1024 * 1024;
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);

const SLOW_NETWORK_BYTES_PER_SEC: u64 = 100_000;

const fn body_time(length: usize) -> Duration {
    Duration::from_secs(READ_TIMEOUT.as_secs() + length as u64 / SLOW_NETWORK_BYTES_PER_SEC)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub bearer: Option<String>,
    pub body: Vec<u8>,
    /// The bytes of a file that are asked for (`Range: bytes=FROM-TO`), both counted in. A player
    /// asks for a recording this way, and iOS plays none from a server that cannot.
    pub range: Option<(u64, Option<u64>)>,
    pub gzip: bool,
    /// A web page sent it, whichever name it reached this computer by.
    pub from_page: bool,
}

impl Request {
    pub fn param(&self, key: &str) -> Option<String> {
        let (_, query) = self.path.split_once('?')?;
        query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (decode(k) == key).then(|| decode(v))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: String,
    pub file: Option<Served>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub path: PathBuf,
    pub mime: &'static str,
    pub range: Option<(u64, Option<u64>)>,
}

impl Response {
    pub fn json(status: u16, value: &impl serde::Serialize) -> Self {
        let body = serde_json::to_string(value).unwrap_or_else(|_| "{}".into());
        Response { status, body, file: None }
    }

    pub fn file(path: PathBuf, mime: &'static str, range: Option<(u64, Option<u64>)>) -> Self {
        Response { status: 200, body: String::new(), file: Some(Served { path, mime, range }) }
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": message }))
    }

    pub fn unsure(message: &str) -> Self {
        Self::json(500, &serde_json::json!({ "error": message, "unsure": true }))
    }
}

#[derive(Debug)]
pub enum Bad {
    Status(u16, &'static str),
    Gone,
}

struct Incoming<'a> {
    stream: &'a TcpStream,
    deadline: std::time::Instant,
}

impl std::io::Read for Incoming<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

fn token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn decimal<T: std::str::FromStr>(s: &str) -> Option<T> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn read_request(
    stream: &TcpStream,
    most: impl FnOnce(&str, Option<&str>) -> usize,
) -> Result<Request, Bad> {
    let incoming = Incoming { stream, deadline: std::time::Instant::now() + READ_TIMEOUT };
    let mut r = BufReader::new(incoming.take(MAX_REQUEST as u64));
    let mut seen = 0;
    let mut line = String::new();
    let mut next = |line: &mut String| -> Result<(), Bad> {
        line.clear();
        let n = r.read_line(line).map_err(|_| Bad::Gone)?;
        seen += n;
        if seen == MAX_REQUEST && line != "\r\n" {
            return Err(Bad::Status(413, "request too large"));
        }
        if n == 0 {
            return Err(Bad::Gone);
        }
        if !line.ends_with("\r\n") {
            return Err(Bad::Status(400, "incomplete line"));
        }
        line.truncate(n - 2);
        Ok(())
    };
    next(&mut line)?;
    let mut parts = line.split(' ');
    let (Some(method), Some(path), Some("HTTP/1.1"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Bad::Status(400, "malformed request line"));
    };
    if !token(method) || !path.starts_with('/') || !path.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Bad::Status(400, "malformed request line"));
    }
    let (method, path) = (method.to_string(), path.to_string());
    let (mut length, mut authorization, mut range, mut gzip) = (None, None, None, false);
    let mut from_page = false;
    loop {
        next(&mut line)?;
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(Bad::Status(400, "malformed header"));
        };
        if !token(name) || value.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
            return Err(Bad::Status(400, "malformed header"));
        }
        let value = value.trim_matches([' ', '\t']);
        match name.to_ascii_lowercase().as_str() {
            "transfer-encoding" => return Err(Bad::Status(400, "unsupported transfer-encoding")),
            "content-length" if length.is_none() => {
                length = Some(decimal::<usize>(value).ok_or(Bad::Status(400, "bad content-length"))?);
            }
            "authorization" if authorization.is_none() => authorization = Some(value.to_owned()),
            "range" if range.is_none() => range = Some(range_of(value)),
            "content-length" | "authorization" | "range" => return Err(Bad::Status(400, "duplicate header")),
            "accept-encoding" => gzip |= value.split(',').any(|v| v.trim().eq_ignore_ascii_case("gzip")),
            "origin" | "sec-fetch-site" => from_page = true,
            _ => {}
        }
    }
    let bearer = authorization.as_deref().and_then(|v| v.strip_prefix("Bearer ")).map(str::to_owned);
    let length = length.unwrap_or(0);
    if seen.checked_add(length).is_none_or(|n| n > most(&path, bearer.as_deref())) {
        return Err(Bad::Status(413, "request too large"));
    }
    r.get_mut().get_mut().deadline = std::time::Instant::now() + body_time(length);
    let remaining = length.saturating_sub(r.buffer().len());
    r.get_mut().set_limit(remaining as u64);
    let mut body = vec![0; length];
    r.read_exact(&mut body).map_err(|_| Bad::Status(400, "body shorter than content-length"))?;
    Ok(Request { method, path, bearer, body, range: range.flatten(), gzip, from_page })
}

fn range_of(value: &str) -> Option<(u64, Option<u64>)> {
    let (from, to) = value.strip_prefix("bytes=")?.split_once('-')?;
    let from = decimal(from)?;
    match to {
        "" => Some((from, None)),
        to => decimal(to).filter(|t| *t >= from).map(|t| (from, Some(t))),
    }
}

fn send_file(mut stream: &TcpStream, f: &Served) -> std::io::Result<()> {
    let mut file = std::fs::File::open(&f.path)?;
    let all = file.metadata()?.len();
    let (status, from, to) = match f.range {
        Some((from, _)) if from >= all => {
            return write!(
                stream,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{all}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
        Some((from, to)) => ("206 Partial Content", from, to.map_or(all, |t| t.min(all - 1) + 1)),
        None => ("200 OK", 0, all),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n",
        f.mime,
        to - from
    )?;
    if f.range.is_some() {
        write!(stream, "Content-Range: bytes {from}-{}/{all}\r\n", to - 1)?;
    }
    write!(stream, "Cache-Control: private, max-age=604800\r\nConnection: close\r\n\r\n")?;
    file.seek(std::io::SeekFrom::Start(from))?;
    std::io::copy(&mut file.take(to - from), &mut stream)?;
    stream.flush()
}

const ONE_PACKET: usize = 1400;

fn compressed(body: &str) -> Option<Vec<u8>> {
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    out.write_all(body.as_bytes()).ok()?;
    out.finish().ok()
}

/// Whether the caller closed its end. Nobody sends more than its one request.
pub fn hung_up(stream: &TcpStream) -> bool {
    let _ = stream.set_nonblocking(true);
    let gone = match stream.peek(&mut [0]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = stream.set_nonblocking(false);
    gone
}

pub fn write_response(mut stream: &TcpStream, r: &Response, gzip: bool) -> std::io::Result<()> {
    if let Some(f) = &r.file {
        return send_file(stream, f).inspect_err(|e| {
            tracing::debug!(target: "murdock::remote", "sending {}: {e}", f.path.display());
        });
    }
    let reason = match r.status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        410 => "Gone",
        413 => "Payload Too Large",
        426 => "Upgrade Required",
        _ => "Error",
    };
    let small = (gzip && r.body.len() > ONE_PACKET).then(|| compressed(&r.body)).flatten();
    let body = small.as_deref().unwrap_or(r.body.as_bytes());
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",
        r.status,
        if small.is_some() { "Content-Encoding: gzip\r\n" } else { "" },
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn send(raw: Vec<u8>) -> Result<Request, Bad> {
        send_up_to(raw, MAX_REQUEST)
    }

    fn send_up_to(raw: Vec<u8>, most: usize) -> Result<Request, Bad> {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = crate::work::spawn("http", move || {
            let mut s = TcpStream::connect(addr).unwrap();
            let _ = s.write_all(&raw);
            let _ = s.shutdown(std::net::Shutdown::Write);
        });
        let (s, _) = l.accept().unwrap();
        let out = read_request(&s, |_, _| most);
        t.join().unwrap();
        out
    }

    #[test]
    fn a_photo_on_a_slow_network_has_time_to_arrive_and_the_phone_still_waits() {
        assert_eq!(body_time(0), READ_TIMEOUT);
        let most = body_time(MAX_PICTURE);
        let write_ts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/mobile/src/api/write.ts");
        let write_ts = std::fs::read_to_string(write_ts).unwrap();
        let ms = write_ts.split("'/v1/artifact/add': ").nth(1).and_then(|t| t.split([',', ' ', '}']).next());
        let phone_waits = Duration::from_millis(ms.unwrap().replace('_', "").parse().unwrap());
        assert!(most > Duration::from_secs(120) && most < phone_waits, "{most:?} against {phone_waits:?}");
    }

    #[test]
    fn a_large_body_is_read_whole_where_it_may_be_sent_and_refused_elsewhere() {
        for n in [MAX_REQUEST - 200, MAX_REQUEST, MAX_REQUEST + 1, 3 * MAX_REQUEST, 3 * MAX_REQUEST + 1] {
            let body: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
            let head = format!("POST /x HTTP/1.1\r\nContent-Length: {n}\r\n\r\n");
            let raw = [head.as_bytes(), &body].concat();
            assert_eq!(send(raw.clone()).is_ok(), raw.len() <= MAX_REQUEST, "{n}");
            let fits = raw.len() <= 3 * MAX_REQUEST;
            match send_up_to(raw, 3 * MAX_REQUEST) {
                Ok(r) => assert!(r.body == body && fits, "{n}"),
                Err(_) => assert!(!fits, "{n}"),
            }
        }
    }

    #[test]
    fn an_answer_reads_the_same_compressed_or_not() {
        for (n, gzip) in [(10, true), (ONE_PACKET + 1, true), (200_000, true), (200_000, false)] {
            let said = Response::json(200, &"é{\"a\":1}".chars().cycle().take(n).collect::<String>());
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut s = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            let sent = said.clone();
            let t = crate::work::spawn("http", move || write_response(&l.accept().unwrap().0, &sent, gzip));
            let mut raw = Vec::new();
            s.read_to_end(&mut raw).unwrap();
            t.join().unwrap().unwrap();
            let at = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            let (head, body) = (String::from_utf8_lossy(&raw[..at]).into_owned(), &raw[at + 4..]);
            assert!(head.contains(&format!("Content-Length: {}", body.len())), "{head}");
            let small = head.contains("Content-Encoding: gzip");
            assert_eq!(small, gzip && n > ONE_PACKET);
            let mut read = String::new();
            match small {
                true => flate2::read::GzDecoder::new(body).read_to_string(&mut read).unwrap(),
                false => (&body[..]).read_to_string(&mut read).unwrap(),
            };
            assert_eq!(read, said.body);
        }
    }

    #[test]
    fn an_oversized_request_is_refused() {
        let raw = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_REQUEST + 10).into_bytes();
        assert!(matches!(send(raw), Err(Bad::Status(413, _))));
        let mut raw = b"GET / HTTP/1.1\r\nX: ".to_vec();
        raw.extend(std::iter::repeat_n(b'a', MAX_REQUEST + 10));
        assert!(matches!(send(raw), Err(Bad::Status(413, _))));
    }
}
