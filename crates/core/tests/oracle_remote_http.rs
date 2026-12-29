//! Law: one framed request survives every split or is refused. A file answers the bytes named.
//! Source: docs/multi-machine.md, Transport and the daemon's limits, and http::Request::range.
//! Domain: one HTTP/1.1 request per connection, fixed lengths and single inclusive byte ranges.
//! Reference: the sender's fields and a filter over numbered bytes, independent of wire arithmetic.
//! Production path: Daemon::answer calls read_request and write_response.
//! Prove it rejects: a missing byte or a false length fails the same comparison.

mod oracle;

use murdock_core::remote::http::{Bad, MAX_REQUEST, Request, Response, read_request, write_response};
use proptest::prelude::*;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};

fn pair() -> (TcpStream, TcpStream) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    (client, l.accept().unwrap().0)
}

fn send(raw: &[u8], split: usize, cap: usize) -> Result<Request, Bad> {
    let (mut client, server) = pair();
    let (a, b) = raw.split_at(split % (raw.len() + 1));
    client.write_all(a).unwrap();
    client.write_all(b).unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    read_request(&server, |_, _| cap)
}

fn endpoint() -> impl Strategy<Value = u64> {
    prop_oneof![0..12u64, Just(u64::MAX), Just(u64::MAX - 1)]
}

fn matches_answer(raw: &str, status: u16, range: &str, bytes: &str) -> bool {
    let Some((head, body)) = raw.split_once("\r\n\r\n") else { return false };
    head.starts_with(&format!("HTTP/1.1 {status} "))
        && body == bytes
        && head.lines().any(|l| l == format!("Content-Length: {}", bytes.len()))
        && head.lines().find_map(|l| l.strip_prefix("Content-Range: ")).unwrap_or("") == range
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn one_frame(body in prop::collection::vec(any::<u8>(), 0..128), split in 0..240usize,
        extra in 0..4usize, delta in -1isize..=1) {
        let head =
            format!("POST /x HTTP/1.1\r\nAuthorization: Bearer a\r\nContent-Length: {}\r\n\r\n", body.len());
        let mut raw = [head.as_bytes(), &body].concat();
        let cap = raw.len().saturating_add_signed(delta);
        raw.extend(std::iter::repeat_n(0xff, extra));
        let answer = send(&raw, split, cap);
        if delta < 0 {
            prop_assert!(matches!(answer, Err(Bad::Status(413, _))));
        } else {
            let r = answer.unwrap();
            prop_assert_eq!(
                (r.method, r.path, r.bearer, r.body),
                ("POST".into(), "/x".into(), Some("a".into()), body)
            );
        }
    }

    #[test]
    fn refuse_ambiguous_frames(i in 0..11usize, split in 0..80usize) {
        let fields: &[&[u8]] = &[
            b"Content-Length: 1\r\ncontent-length: 0",
            b"Content-Length: +0",
            b"Transfer-Encoding: chunked",
            b"Content-Length : 1",
            b" X: y",
            b"X: \xff",
            b"X: \0",
            b"Authorization: Bearer a\r\nAuthorization: Bearer b",
            b"Content-Length: 1",
            b"Range: bytes=0-\r\nRange: bytes=1-",
            b"X: a\nY: b",
        ];
        let raw = [b"POST / HTTP/1.1\r\n", fields[i], b"\r\n\r\n"].concat();
        prop_assert!(send(&raw, split, MAX_REQUEST).is_err());
    }

    #[test]
    fn refuse_bad_request_lines(i in 0..5usize, split in 0..32usize) {
        let lines = ["GET /", "GET / HTTP/1.1 extra", "G@T / HTTP/1.1", "GET /\0 HTTP/1.1", "GET / HTTP/1.1\n"];
        let raw = format!("{}\r\n\r\n", lines[i]);
        prop_assert!(send(raw.as_bytes(), split, MAX_REQUEST).is_err());
    }

    #[test]
    fn head_limit(delta in -1isize..=1, terminated in any::<bool>()) {
        let mut raw = b"GET / HTTP/1.1\r\nX: ".to_vec();
        raw.resize(MAX_REQUEST.saturating_add_signed(delta) - 4, b'x');
        if terminated {
            raw.extend(b"\r\n\r\n");
        }
        prop_assert_eq!(send(&raw, 17, MAX_REQUEST).is_ok(), terminated && delta <= 0);
    }

    #[test]
    fn named_bytes(n in 0..=10usize, first in endpoint(), last in prop::option::of(endpoint()),
                   signed in prop::bool::weighted(0.1)) {
        let data = &"0123456789"[..n];
        let sign = if signed { "+" } else { "" };
        let end = last.map(|v| v.to_string()).unwrap_or_default();
        let raw = format!("GET / HTTP/1.1\r\nRange: bytes={sign}{first}-{end}\r\n\r\n");
        let req = send(raw.as_bytes(), 20, MAX_REQUEST).unwrap();
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(data.as_bytes()).unwrap();
        let (mut client, server) = pair();
        let _ = write_response(&server, &Response::file(f.path().into(), "video/mp4", req.range), false);
        drop(server);
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        let selected: String = data
            .chars()
            .filter(|c| {
                let index = c.to_digit(10).unwrap() as u64;
                index >= first && last.is_none_or(|v| index <= v)
            })
            .collect();
        let ok = if signed || last.is_some_and(|v| v < first) {
            matches_answer(&answer, 200, "", data)
        } else if selected.is_empty() {
            matches_answer(&answer, 416, &format!("bytes */{n}"), "")
        } else {
            let end = selected.chars().next_back().unwrap();
            matches_answer(&answer, 206, &format!("bytes {first}-{end}/{n}"), &selected)
        };
        prop_assert!(ok, "{}", answer);
    }
}

#[test]
fn rejects_a_short_or_mislabelled_answer() {
    let raw = "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nContent-Range: bytes 0-0/2\r\n\r\n0";
    assert!(!matches_answer(raw, 206, "bytes 0-0/2", "01"));
    assert!(!matches_answer(&raw.replace("Length: 1", "Length: 2"), 206, "bytes 0-0/2", "0"));
}
