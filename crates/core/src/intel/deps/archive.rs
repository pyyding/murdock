//! Reading one file out of a zip — a `-sources.jar`, the JDK's `src.zip` — without a zip
//! crate: the central directory at the end of the archive lists every entry with where its
//! bytes start, and an entry is either stored or deflated. Zip64 and encryption are refused
//! rather than half-read; no source jar a build tool writes needs either.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result, bail};

/// The end-of-central-directory record is at most this far from the end: 22 bytes and a
/// comment of up to 64 KiB.
const TAIL: u64 = 22 + 65_535;

/// An entry larger than this is not a source file anybody peeks at.
pub const MAX_ENTRY: u64 = 4 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    method: u16,
    packed: u64,
    pub size: u64,
    offset: u64,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Every file entry of the archive, read from its central directory alone.
pub fn entries(path: &Path) -> Result<Vec<Entry>> {
    let mut file = File::open(path).with_context(|| path.display().to_string())?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let Some(eocd) = (0..tail.len().saturating_sub(21)).rev().find(|&i| u32_at(&tail, i) == 0x0605_4b50)
    else {
        bail!("{} is not a zip archive", path.display());
    };
    let count = u16_at(&tail, eocd + 10) as usize;
    let size = u32_at(&tail, eocd + 12) as u64;
    let offset = u32_at(&tail, eocd + 16) as u64;
    if count == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
        bail!("{} is a zip64 archive", path.display());
    }
    if offset + size > len {
        bail!("{}: the central directory runs past the end", path.display());
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut dir = vec![0u8; size as usize];
    file.read_exact(&mut dir)?;
    let mut out = Vec::with_capacity(count);
    let mut at = 0usize;
    while at + 46 <= dir.len() && u32_at(&dir, at) == 0x0201_4b50 {
        let method = u16_at(&dir, at + 10);
        let packed = u32_at(&dir, at + 20) as u64;
        let unpacked = u32_at(&dir, at + 24) as u64;
        let name_len = u16_at(&dir, at + 28) as usize;
        let extra = u16_at(&dir, at + 30) as usize;
        let comment = u16_at(&dir, at + 32) as usize;
        let local = u32_at(&dir, at + 42) as u64;
        let Some(name) = dir.get(at + 46..at + 46 + name_len) else { break };
        let name = String::from_utf8_lossy(name).into_owned();
        if !name.ends_with('/') {
            out.push(Entry { name, method, packed, size: unpacked, offset: local });
        }
        at += 46 + name_len + extra + comment;
    }
    Ok(out)
}

/// One entry's bytes.
pub fn read(path: &Path, entry: &Entry) -> Result<Vec<u8>> {
    // Both sizes are the archive's word for it: a damaged one must not make this allocate
    // whatever its header claims.
    if entry.size > MAX_ENTRY || entry.packed > MAX_ENTRY {
        bail!("{} is {} bytes ({} packed)", entry.name, entry.size, entry.packed);
    }
    let mut file = File::open(path)?;
    if entry.offset + entry.packed > file.metadata()?.len() {
        bail!("{}: {} runs past the end", path.display(), entry.name);
    }
    file.seek(SeekFrom::Start(entry.offset))?;
    let mut head = [0u8; 30];
    file.read_exact(&mut head)?;
    if u32_at(&head, 0) != 0x0403_4b50 {
        bail!("{}: no local header for {}", path.display(), entry.name);
    }
    let skip = u16_at(&head, 26) as i64 + u16_at(&head, 28) as i64;
    file.seek(SeekFrom::Current(skip))?;
    let mut packed = vec![0u8; entry.packed as usize];
    file.read_exact(&mut packed)?;
    match entry.method {
        0 => Ok(packed),
        8 => {
            let mut out = Vec::with_capacity(entry.size as usize);
            flate2::read::DeflateDecoder::new(&packed[..])
                .take(MAX_ENTRY)
                .read_to_end(&mut out)
                .with_context(|| format!("inflating {}", entry.name))?;
            Ok(out)
        }
        m => bail!("{}: compression method {m}", entry.name),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A zip of `files`, the first stored and the rest deflated, as a build tool writes one.
    pub(crate) fn write_zip(path: &Path, files: &[(&str, &str)]) {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (i, (name, text)) in files.iter().enumerate() {
            let (method, body) = if i == 0 {
                (0u16, text.as_bytes().to_vec())
            } else {
                let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                z.write_all(text.as_bytes()).unwrap();
                (8u16, z.finish().unwrap())
            };
            let offset = out.len() as u32;
            out.extend(0x0403_4b50u32.to_le_bytes());
            out.extend([20, 0, 0, 0]);
            out.extend(method.to_le_bytes());
            out.extend([0; 8]); // time, date, crc (not checked here)
            out.extend((body.len() as u32).to_le_bytes());
            out.extend((text.len() as u32).to_le_bytes());
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(0u16.to_le_bytes());
            out.extend(name.as_bytes());
            out.extend(&body);
            central.extend(0x0201_4b50u32.to_le_bytes());
            central.extend([20, 0, 20, 0, 0, 0]);
            central.extend(method.to_le_bytes());
            central.extend([0; 8]);
            central.extend((body.len() as u32).to_le_bytes());
            central.extend((text.len() as u32).to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend([0; 12]);
            central.extend(offset.to_le_bytes());
            central.extend(name.as_bytes());
        }
        let at = out.len() as u32;
        out.extend(&central);
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend([0; 4]);
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((central.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0; 2]);
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn a_stored_and_a_deflated_entry_both_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("a-sources.jar");
        write_zip(&jar, &[("META-INF/MANIFEST.MF", "x"), ("com/a/B.java", "class B {}\n")]);
        let all = entries(&jar).unwrap();
        assert_eq!(
            all.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["META-INF/MANIFEST.MF", "com/a/B.java"]
        );
        assert_eq!(read(&jar, &all[0]).unwrap(), b"x");
        assert_eq!(read(&jar, &all[1]).unwrap(), b"class B {}\n");
        assert!(entries(&dir.path().join("missing.jar")).is_err());
        // A header claiming more than the archive holds is refused, not allocated.
        let lying = Entry { packed: 3 << 30, ..all[1].clone() };
        assert!(read(&jar, &lying).is_err());
        let past = Entry { offset: 1 << 20, packed: 10, ..all[1].clone() };
        assert!(read(&jar, &past).is_err());
    }
}
