//! Fetching a library's code from a registry: it is sent on only to the registry's own hosts, nothing of the person's goes
//! with it, and each way it can go wrong is said in one line. One test, as it sets the process' environment.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use murdock_core::forge::registry::FORGE_ENV;
use murdock_core::intel::deps::library::{HOST_ENV, Shelf, fetch, in_lock};
use murdock_core::intel::deps::{Ctx, spec};
use sha2::{Digest, Sha256};

/// Answers each path as told, and keeps what it was asked.
fn registry(
    answers: BTreeMap<&'static str, (u16, &'static str, Vec<u8>)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", server.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let keep = asked.clone();
    murdock_core::work::spawn("registry", move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let (mut said, mut some) = (Vec::new(), [0; 1024]);
            while !said.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut some).unwrap_or(0);
                if read == 0 {
                    break;
                }
                said.extend(&some[..read]);
            }
            let said = String::from_utf8_lossy(&said).into_owned();
            let path = said.split(' ').nth(1).unwrap_or_default().to_string();
            keep.lock().unwrap().push(said);
            let (status, to, body) = answers.get(path.as_str()).cloned().unwrap_or((404, "", Vec::new()));
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nLocation: {to}\r\nSet-Cookie: a=b\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&[head.as_bytes(), &body].concat());
        }
    });
    (at, asked)
}

#[test]
fn a_library_comes_from_its_registry_and_from_nowhere_else() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Ctx {
        root: dir.path().join("repo"),
        from_dir: dir.path().join("repo"),
        home: Some(dir.path().join("home")),
        machine: dir.path().join("machine"),
        env: BTreeMap::from([("CARGO_HOME".into(), dir.path().join("home/.cargo").display().to_string())]),
        shell: Default::default(),
        cache: dir.path().join("cache"),
    };
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(9);
    header.set_cksum();
    tar.append_data(&mut header, "good-1.0.0/src/lib.rs", &b"fn f() {}"[..]).unwrap();
    let archive = tar.into_inner().unwrap().finish().unwrap();
    let crates = "/static.crates.io/crates";
    let path = |name: &str| -> &'static str { format!("{crates}/{name}/{name}-1.0.0.crate").leak() };
    let (at, asked) = registry(BTreeMap::from([
        (path("good"), (200, "", archive.clone())),
        (path("moved"), (302, "https://static.crates.io/crates/good/good-1.0.0.crate", vec![])),
        (path("beside"), (307, "/crates/good/good-1.0.0.crate", vec![])),
        (path("away"), (302, "https://evil.example/good", vec![])),
        (path("plain"), (301, "http://static.crates.io/crates/good/good-1.0.0.crate", vec![])),
        (path("alike"), (302, "https://static.crates.io.evil.example/good", vec![])),
        (path("signed"), (302, "https://static.crates.io@evil.example/good", vec![])),
        (path("round"), (302, "https://static.crates.io/crates/round/round-1.0.0.crate", vec![])),
        (path("broken"), (503, "", vec![])),
        (path("junk"), (200, "", b"<html>".to_vec())),
    ]));
    // SAFETY: the only test of this program, and no other thread reads the environment.
    unsafe {
        std::env::set_var(HOST_ENV, at);
        std::env::set_var(FORGE_ENV, "fake");
    }
    let rust = spec::load(None).0.into_iter().find(|s| s.file.name == "rust").unwrap();
    std::fs::create_dir_all(&ctx.root).unwrap();
    let get = |name: &str| {
        let bytes = if name == "junk" { &b"<html>"[..] } else { &archive };
        let sum: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        let text = format!(
            "[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{sum}\"\n"
        );
        std::fs::write(ctx.root.join("Cargo.lock"), text).unwrap();
        let want = in_lock(&ctx, &rust, name, None).unwrap().want.unwrap();
        let done = fetch(&want, &ctx);
        assert_eq!(done.is_ok(), Shelf::of(&ctx).code(&want).join("src/lib.rs").is_file(), "{name}");
        done.err().unwrap_or_default()
    };
    for good in ["good", "moved", "beside"] {
        assert_eq!(get(good), "", "{good}");
    }
    for away in ["away", "plain", "alike", "signed"] {
        assert_eq!(get(away), "it was sent on to a place that is not its registry", "{away}");
    }
    assert_eq!(get("round"), "it was sent on too often");
    assert_eq!(get("junk"), "its archive does not open");
    assert_eq!(get("gone"), "archive not found");
    let why = get("broken");
    assert!(!why.is_empty() && !why.contains('\n') && !why.ends_with('.'), "{why}");
    let asked = asked.lock().unwrap();
    assert!(asked.iter().all(|said| said.starts_with(&format!("GET {crates}/"))), "{asked:?}");
    let sent = asked.concat().to_lowercase();
    assert!(
        !sent.contains("cookie") && !sent.contains("authorization") && !sent.contains("referer"),
        "{sent}"
    );
}
