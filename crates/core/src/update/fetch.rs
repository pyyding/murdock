use super::{Manifest, allowed_url, manifest::File};
use anyhow::{Context as _, Result, bail};
use sha2::{Digest as _, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_MANIFEST: u64 = 1 << 20;
const MAX_OPENED: u64 = 4 << 30;

fn agent(url: &str, total: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_global(Some(total))
        .https_only(url.starts_with("https://"))
        .build()
        .new_agent()
}

fn get(url: &str, total: Duration) -> Result<ureq::Body> {
    if !allowed_url(url) {
        bail!("{url} is not https");
    }
    let start = Instant::now();
    let answer = agent(url, total).get(url).call();
    let status = answer.as_ref().ok().map(|r| r.status().as_u16());
    murdock_http::log(start, "GET", url, status);
    Ok(answer.with_context(|| format!("could not get {url}"))?.into_body())
}

fn small(url: &str) -> Result<Vec<u8>> {
    get(url, Duration::from_secs(60))?
        .into_with_config()
        .limit(MAX_MANIFEST)
        .read_to_vec()
        .with_context(|| format!("could not read {url}"))
}

pub(super) fn manifest(url: &str, key: &str) -> Result<Manifest> {
    let bytes = small(url)?;
    let signature = String::from_utf8(small(&format!("{url}.minisig"))?).context("the update's signature")?;
    Manifest::verified(&bytes, &signature, key)
}

pub(super) fn archive(file: &File, to: &Path, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let part = to.with_extension("part");
    let body = get(&file.url, Duration::from_secs(60 * 60))?;
    let mut from = body.into_reader().take(file.size + 1);
    let mut out = fs::File::create(&part).with_context(|| part.display().to_string())?;
    let (mut sum, mut got, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 16]);
    loop {
        let n = from.read(&mut buf).context("the download stopped")?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
        out.write_all(&buf[..n]).context("could not write the download")?;
        got += n as u64;
        progress(got.min(file.size));
    }
    out.sync_all()?;
    drop(out);
    let sum = crate::text::hex(&sum.finalize());
    if got != file.size || !sum.eq_ignore_ascii_case(&file.sha256) {
        let _ = fs::remove_file(&part);
        bail!(match got.cmp(&file.size) {
            std::cmp::Ordering::Less => "the download was cut short".to_string(),
            _ => "the download is not the file the release names, so it was thrown away".to_string(),
        });
    }
    fs::rename(&part, to)?;
    Ok(())
}

pub(super) fn unpack(archive: &Path, into: &Path) -> Result<PathBuf> {
    let gz = flate2::read::GzDecoder::new(fs::File::open(archive)?);
    let mut tar = tar::Archive::new(gz);
    let mut opened = 0u64;
    for entry in tar.entries().context("the archive does not open")? {
        let mut entry = entry.context("the archive does not open")?;
        let kind = entry.header().entry_type();
        if kind == tar::EntryType::XGlobalHeader {
            continue;
        }
        let path = entry.path()?.into_owned();
        let mut safe = PathBuf::new();
        for part in path.components() {
            match part {
                Component::Normal(p) => safe.push(p),
                Component::CurDir => {}
                _ => bail!("the archive has a path that leaves its folder: {}", path.display()),
            }
        }
        if safe.as_os_str().is_empty() {
            continue;
        }
        let to = into.join(&safe);
        if kind.is_dir() {
            fs::create_dir_all(&to)?;
            continue;
        }
        if !kind.is_file() {
            bail!("the archive has something that is neither a file nor a folder: {}", path.display());
        }
        opened += entry.size();
        if opened > MAX_OPENED {
            bail!("the archive opens into far more than a release");
        }
        fs::create_dir_all(to.parent().context("archive path")?)?;
        let mut open = fs::OpenOptions::new();
        open.write(true).create_new(true);
        std::os::unix::fs::OpenOptionsExt::mode(
            &mut open,
            if entry.header().mode()? & 0o100 != 0 { 0o755 } else { 0o644 },
        );
        let mut out = open.open(&to).with_context(|| path.display().to_string())?;
        std::io::copy(&mut entry, &mut out).context("the archive does not open")?;
        out.sync_all()?;
    }
    let roots: Vec<PathBuf> = fs::read_dir(into)?.map(|e| e.map(|e| e.path())).collect::<Result<_, _>>()?;
    match roots.as_slice() {
        [one] if one.is_dir() => Ok(one.clone()),
        _ => bail!("the archive is not one folder"),
    }
}
