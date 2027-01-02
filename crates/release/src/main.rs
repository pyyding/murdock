//! The release's own tool (`docs/release.md`): makes the signing key, writes the manifest the
//! updater reads, signs it, and checks a finished one with the very code an installed copy will
//! check it with. `scripts/release.sh` runs it; it ships to nobody.

use anyhow::{Context as _, Result, bail};
use minisign::{KeyAlgorithm, KeyPair, SecretKey, SecretKeyBox};
use murdock_core::text::hex;
use murdock_core::update::{self, FORMAT, File, Manifest, News};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};

const USAGE: &str = "usage:
  murdock-release keygen DIR
      DIR/murdock.key (secret) and DIR/murdock.pub, from a password typed or in MURDOCK_SIGN_PASSWORD
  murdock-release manifest OUT --version V --commit SHA --date D --files-url URL --notes DIR PLATFORM=ARCHIVE…
      write OUT and OUT.minisig, with DIR/V.md and the notes before it, signed with the key in MURDOCK_SIGN_KEY (its text) or
      MURDOCK_SIGN_KEY_FILE (its path)
  murdock-release sums OUT FILE…
      write OUT, the SHA-256 of each file as `sha256sum -c` reads it, and OUT.minisig by the same key
  murdock-release verify MANIFEST KEY [DIR]
      check the signature, and the archives in DIR against it, as an installed copy would";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("keygen") if args.len() == 2 => keygen(Path::new(&args[1])),
        Some("manifest") if args.len() > 2 => manifest(Path::new(&args[1]), &args[2..]),
        Some("sums") if args.len() > 2 => sums(Path::new(&args[1]), &args[2..]),
        Some("verify") if (3..=4).contains(&args.len()) => {
            verify(Path::new(&args[1]), &args[2], args.get(3).map(Path::new))
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = done {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Ed25519: what `minisign` itself, in every version a person is likely to have, also reads.
fn keygen(dir: &Path) -> Result<()> {
    if std::process::Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(dir)
        .output()
        .is_ok_and(|o| o.status.success())
    {
        bail!("{} is inside a git repository; keep the key outside one", dir.display());
    }
    let (secret, public) = (dir.join("murdock.key"), dir.join("murdock.pub"));
    for path in [&secret, &public] {
        if path.exists() {
            bail!(
                "{} is already there. A new key cannot sign for copies built with the old one",
                path.display()
            );
        }
    }
    // With no password given the crate asks for it twice at the terminal.
    let pair = KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, env("MURDOCK_SIGN_PASSWORD"))?;
    write_secret(&secret, &pair.sk.to_box(Some("Murdock release key (secret)"))?.into_string())?;
    std::fs::write(&public, pair.pk.to_box()?.into_string())?;
    println!("secret key  {}", secret.display());
    println!("public key  {}", public.display());
    println!("\nIn release/release.toml:\n  public_key = \"{}\"", pair.pk.to_base64());
    println!("\nKeep a copy of the secret key and its password somewhere safe. Without them no");
    println!("installed copy can ever be updated again.");
    Ok(())
}

fn write_secret(path: &Path, text: &str) -> Result<()> {
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(path).with_context(|| path.display().to_string())?.write_all(text.as_bytes())?;
    Ok(())
}

fn secret_key() -> Result<SecretKey> {
    let text = match (env("MURDOCK_SIGN_KEY"), env("MURDOCK_SIGN_KEY_FILE")) {
        (Some(text), _) => text,
        (None, Some(path)) => std::fs::read_to_string(&path).with_context(|| path.clone())?,
        (None, None) => bail!("no signing key: set MURDOCK_SIGN_KEY_FILE to the path of murdock.key"),
    };
    let key = SecretKeyBox::from_string(text.trim()).context("the signing key does not read")?;
    key.into_secret_key(env("MURDOCK_SIGN_PASSWORD"))
        .context("the signing key did not open: check its password")
}

fn manifest(out: &Path, args: &[String]) -> Result<()> {
    let (mut given, mut archives) = (BTreeMap::new(), Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            given.insert(
                name.to_string(),
                it.next().with_context(|| format!("--{name} needs a value"))?.clone(),
            );
        } else {
            let (platform, path) =
                a.split_once('=').with_context(|| format!("{a}: want PLATFORM=ARCHIVE"))?;
            archives.push((platform.to_string(), PathBuf::from(path)));
        }
    }
    let want = |name: &str| given.get(name).cloned().with_context(|| format!("--{name} is missing"));
    if archives.is_empty() {
        bail!("no archives: a manifest with nothing in it updates nobody");
    }
    let version: String = want("version")?;
    let base = want("files-url")?.replace("{version}", &version);
    let mut files = BTreeMap::new();
    for (platform, path) in &archives {
        let bytes = std::fs::read(path).with_context(|| path.display().to_string())?;
        let name = path.file_name().context("archive name")?.to_string_lossy();
        files.insert(
            platform.clone(),
            File {
                url: format!("{}/{name}", base.trim_end_matches('/')),
                size: bytes.len() as u64,
                sha256: hex(&Sha256::digest(&bytes)),
            },
        );
    }
    let version_read = version.parse().with_context(|| format!("{version} is not a version"))?;
    let made = Manifest {
        format: FORMAT,
        news: news(Path::new(&want("notes")?), &version_read)?,
        version: version_read,
        commit: want("commit")?,
        date: want("date")?,
        files,
    };
    let text = serde_json::to_string_pretty(&made)? + "\n";
    let (signature, pk) = signed(&text, &format!("Murdock {version}"))?;
    // Read back the way an installed copy reads it, so a manifest it would refuse is never written.
    Manifest::verified(text.as_bytes(), &signature, &pk.to_base64())?;
    std::fs::write(out, &text)?;
    std::fs::write(signature_of(out), signature)?;
    println!("{} and its signature, by key {}", out.display(), pk.to_base64());
    Ok(())
}

fn signed(text: &str, comment: &str) -> Result<(String, minisign::PublicKey)> {
    let sk = secret_key()?;
    let pk = minisign::PublicKey::from_secret_key(&sk)?;
    let signature = minisign::sign(Some(&pk), &sk, Cursor::new(text.as_bytes()), Some(comment), None)?;
    Ok((signature.to_string(), pk))
}

fn sums(out: &Path, files: &[String]) -> Result<()> {
    let mut text = String::new();
    for path in files.iter().map(Path::new) {
        let bytes = std::fs::read(path).with_context(|| path.display().to_string())?;
        let name = path.file_name().context("file name")?.to_string_lossy();
        text += &format!("{}  {name}\n", hex(&Sha256::digest(&bytes)));
    }
    let (signature, pk) = signed(&text, "Murdock downloads")?;
    std::fs::write(out, &text)?;
    std::fs::write(signature_of(out), signature)?;
    println!("{} and its signature, by key {}", out.display(), pk.to_base64());
    Ok(())
}

fn signature_of(manifest: &Path) -> PathBuf {
    let mut name = manifest.as_os_str().to_owned();
    name.push(".minisig");
    name.into()
}

/// What is new in `version` and in those before it.
fn news(dir: &Path, version: &semver::Version) -> Result<Vec<News>> {
    let mut texts = Vec::new();
    for file in std::fs::read_dir(dir).with_context(|| dir.display().to_string())? {
        let path = file?.path();
        if path.extension().is_some_and(|e| e == "md") {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            texts.push((name, std::fs::read_to_string(&path)?));
        }
    }
    let mut all = update::collect(texts.iter().map(|(n, t)| (n.as_str(), t.as_str())));
    all.retain(|n| n.version <= *version);
    all.truncate(update::KEPT);
    if all.first().is_none_or(|n| n.version != *version || n.notes.is_empty()) {
        bail!("{} says nothing of {version}: {version}.md, a bullet each", dir.display());
    }
    Ok(all)
}

fn verify(manifest: &Path, key: &str, dir: Option<&Path>) -> Result<()> {
    let bytes = std::fs::read(manifest).with_context(|| manifest.display().to_string())?;
    let signature = std::fs::read_to_string(signature_of(manifest)).context("its .minisig")?;
    let read = Manifest::verified(&bytes, &signature, key)?;
    println!("{} {} ({}), signed by the key given", manifest.display(), read.version, read.date);
    for (platform, file) in &read.files {
        let Some(dir) = dir else {
            println!("  {platform}  {}", file.url);
            continue;
        };
        let name = file.url.rsplit('/').next().unwrap_or_default();
        let bytes = std::fs::read(dir.join(name)).with_context(|| name.to_string())?;
        if bytes.len() as u64 != file.size || hex(&Sha256::digest(&bytes)) != file.sha256 {
            bail!("{name} is not the file the manifest describes");
        }
        murdock_core::update::opens(&dir.join(name), platform, &read.version)
            .with_context(|| format!("{name} would not update anyone"))?;
        println!("  {platform}  {name} matches and opens");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_never_made_inside_a_repository() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(keygen(here).is_err());
        assert!(!here.join("murdock.key").exists());
    }
}
