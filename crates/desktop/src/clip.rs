//! gpui writes an image to the macOS pasteboard itself, but on Linux it writes text only, so
//! there the clipboard tool of the session does it: `wl-copy` under Wayland, `xclip` under X.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail};
use gpui::{App, ClipboardItem, Image, ImageFormat};

pub const REVEAL: &str = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };

pub fn copy_image(path: &Path, cx: &mut App) -> Result<()> {
    take_image(path).map(|left| left.into_iter().for_each(|image| cx.write_to_clipboard(image)))
}

/// Does what needs no window, also off the drawing thread: all of it on Linux. On a Mac it gives what is
/// left to write to the clipboard.
pub fn take_image(path: &Path) -> Result<Option<ClipboardItem>> {
    let bytes = murdock_core::trace::read(path).with_context(|| format!("reading {}", path.display()))?;
    let (format, mime) = match picture_kind(path, &bytes) {
        Some("png") => (ImageFormat::Png, "image/png"),
        Some("jpg") => (ImageFormat::Jpeg, "image/jpeg"),
        Some("gif") => (ImageFormat::Gif, "image/gif"),
        Some("webp") => (ImageFormat::Webp, "image/webp"),
        _ => bail!("{} is not a picture the clipboard takes", path.display()),
    };
    if cfg!(target_os = "macos") {
        return Ok(Some(ClipboardItem::new_image(&Image::from_bytes(format, bytes))));
    }
    linux_copy(mime, &bytes).map(|()| None)
}

pub fn picture_kind(path: &Path, bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        return Some("png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("jpg");
    }
    if bytes.starts_with(b"GIF8") {
        return Some("gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png") => Some("png"),
        Some("jpg" | "jpeg") => Some("jpg"),
        Some("gif") => Some("gif"),
        Some("webp") => Some("webp"),
        _ => None,
    }
}

pub fn copy_file(path: &Path) -> Result<()> {
    let path = path.canonicalize().with_context(|| format!("{} is gone", path.display()))?;
    if cfg!(target_os = "macos") {
        let script = format!(
            "set the clipboard to (POSIX file \"{}\")",
            path.display().to_string().replace('"', "\\\"")
        );
        let status = Command::new("osascript").args(["-e", &script]).status().context("running osascript")?;
        if !status.success() {
            bail!("osascript could not put the file on the clipboard");
        }
        return Ok(());
    }
    linux_copy("text/uri-list", uri_list(&path).as_bytes())
}

fn uri_list(path: &Path) -> String {
    format!("{}\n", murdock_core::link::file_url(path))
}

fn linux_copy(mime: &str, bytes: &[u8]) -> Result<()> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let (tool, args): (&str, Vec<&str>) = if wayland {
        ("wl-copy", vec!["--type", mime])
    } else {
        ("xclip", vec!["-selection", "clipboard", "-t", mime, "-i"])
    };
    let mut child = Command::new(tool)
        .args(&args)
        .stdin(Stdio::piped())
        .spawn()
        .with_context(|| format!("{tool} is what copies a picture here, and it is not installed"))?;
    child.stdin.take().context("no stdin")?.write_all(bytes)?;
    if !child.wait()?.success() {
        bail!("{tool} failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_file_is_named_so_that_a_reader_of_addresses_finds_it() {
        assert_eq!(uri_list(Path::new("/a b/50%20off#1.csv")), "file:///a%20b/50%2520off%231.csv\n");
    }
}
