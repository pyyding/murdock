use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use crate::intel::deps::plain;

const CANDIDATES: &[&str] = &[
    "favicon.svg",
    "favicon.ico",
    "favicon.png",
    "public/favicon.svg",
    "public/favicon.ico",
    "public/favicon.png",
    "app/favicon.ico",
    "app/favicon.png",
    "app/icon.svg",
    "app/icon.png",
    "app/icon.ico",
    "src/favicon.ico",
    "src/favicon.svg",
    "src/app/favicon.ico",
    "src/app/icon.svg",
    "src/app/icon.png",
    "assets/icon.svg",
    "assets/icon.png",
    "assets/logo.svg",
    "assets/logo.png",
    ".idea/icon.svg",
    "Resources/AppIcon.icns",
    "AppIcon.icns",
];

const SOURCES: &[&str] = &[
    "index.html",
    "public/index.html",
    "app/routes/__root.tsx",
    "src/routes/__root.tsx",
    "app/root.tsx",
    "src/root.tsx",
    "src/index.html",
];

const MAX_SOURCE_BYTES: u64 = 512 * 1024;

pub fn find(root: &Path) -> Option<PathBuf> {
    let file = |rel: &str| Some(root.join(rel)).filter(|p| p.is_file());
    let usable = |p: PathBuf| if p.extension().is_some_and(|e| e == "icns") { icns_png(&p) } else { Some(p) };
    CANDIDATES.iter().find_map(|c| file(c).and_then(usable)).or_else(|| {
        SOURCES.iter().find_map(|s| {
            let path = root.join(s);
            if path.metadata().ok()?.len() > MAX_SOURCE_BYTES {
                return None;
            }
            let source = plain::source(&path)?;
            let clean = inside(icon_href(&source)?.trim_start_matches('/'))?;
            file(&format!("public/{clean}")).or_else(|| file(clean))
        })
    })
}

fn icns_png(icns: &Path) -> Option<PathBuf> {
    let dir = crate::brand::cache_dir()?.join("icons");
    let out = dir.join(format!("{:016x}.png", crate::text::fnv(&icns.to_string_lossy())));
    let modified = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    if out.is_file() && modified(&out) >= modified(icns) {
        return Some(out);
    }
    let png = largest_png(&std::fs::read(icns).ok()?)?.to_vec();
    crate::disk::write_whole(&out, &png).ok()?;
    Some(out)
}

fn largest_png(icns: &[u8]) -> Option<&[u8]> {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    const HEADER: usize = 8;
    let be = |b: &[u8]| u32::from_be_bytes(b.try_into().unwrap()) as usize;
    if icns.get(..4)? != b"icns" {
        return None;
    }
    let end = be(icns.get(4..HEADER)?).min(icns.len());
    let mut at = HEADER;
    let mut best: Option<&[u8]> = None;
    while at + HEADER <= end {
        let len = be(&icns[at + 4..at + HEADER]);
        if len < HEADER || at + len > end {
            break;
        }
        let data = &icns[at + HEADER..at + len];
        if data.starts_with(PNG) && best.is_none_or(|b| data.len() > b.len()) {
            best = Some(data);
        }
        at += len;
    }
    best
}

fn inside(href: &str) -> Option<&str> {
    let ok = !href.is_empty()
        && !href.contains("://")
        && Path::new(href).components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    ok.then_some(href)
}

fn icon_href(source: &str) -> Option<&str> {
    let lower = source.to_ascii_lowercase();
    let mut at = 0;
    while let Some(i) = lower[at..].find("<link") {
        let start = at + i;
        let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
        at = end;
        if let Some(href) = icon_in(source, &lower, start..end, '=') {
            return Some(href);
        }
    }
    let mut start = 0;
    for run in lower.split('}') {
        let span = start..start + run.len();
        start = span.end + 1;
        if let Some(href) = icon_in(source, &lower, span, ':') {
            return Some(href);
        }
    }
    None
}

fn icon_in<'a>(source: &'a str, lower: &str, span: Range<usize>, sep: char) -> Option<&'a str> {
    let text = &lower[span.clone()];
    let rel = value(text, "rel", sep)?;
    if !matches!(&text[rel], "icon" | "shortcut icon") {
        return None;
    }
    let href = value(text, "href", sep)?;
    source.get(span.start + href.start..span.start + href.end).filter(|v| !v.is_empty())
}

fn value(text: &str, name: &str, sep: char) -> Option<Range<usize>> {
    let mut at = 0;
    while let Some(i) = text[at..].find(name) {
        let begin = at + i;
        at = begin + name.len();
        let before = text[..begin].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            continue;
        }
        let rest = text[at..].trim_start();
        let Some(rest) = rest.strip_prefix(sep) else { continue };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let start = text.len() - rest.len() + quote.len_utf8();
        let end = text[start..].find([quote, '?']).map_or(text.len(), |e| start + e);
        return Some(start..end);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_html_link_names_the_icon() {
        let html = r#"<head><link rel="stylesheet" href="a.css"><LINK href="/Brand/Logo.svg?v=2" rel='icon'></head>"#;
        assert_eq!(icon_href(html), Some("/Brand/Logo.svg"));
        let shortcut = r#"<link rel="shortcut icon" href='/ICON.png'><link rel="icon" href="b.png">"#;
        assert_eq!(icon_href(shortcut), Some("/ICON.png"));
        assert_eq!(icon_href(r#"<link rel="icon" href="">"#), None);
    }

    #[test]
    fn route_metadata_names_the_icon() {
        let tsx =
            r#"links: [{ rel: "stylesheet", href: "/x.css" }, { rel: "icon", href: "/favicon-32.png" }]"#;
        assert_eq!(icon_href(tsx), Some("/favicon-32.png"));
        assert_eq!(
            icon_href(r#"{ preload: "icon", href: "/no.png" }"#),
            None,
            "a rel that is a word in another key"
        );
    }

    #[test]
    fn the_largest_png_is_read_out_of_an_icns() {
        let entry =
            |kind: &[u8], data: &[u8]| [kind, &((data.len() + 8) as u32).to_be_bytes(), data].concat();
        let small = [b"\x89PNG\r\n\x1a\n".as_slice(), b"s"].concat();
        let big = [b"\x89PNG\r\n\x1a\n".as_slice(), b"bigger"].concat();
        let body = [entry(b"is32", b"rawpixelsthatarelongest"), entry(b"ic07", &small), entry(b"ic10", &big)]
            .concat();
        let icns = [b"icns".as_slice(), &((body.len() + 8) as u32).to_be_bytes(), &body].concat();
        assert_eq!(largest_png(&icns), Some(big.as_slice()));
        assert_eq!(largest_png(b"nope"), None);
        assert_eq!(largest_png(&icns[..20]), None, "a cut-off file is not misread");
    }

    #[test]
    fn a_link_out_of_the_checkout_is_not_followed() {
        assert_eq!(inside("../secret.png"), None);
        assert_eq!(inside("https://cdn.example/x.png"), None);
        assert_eq!(inside("img/logo.png"), Some("img/logo.png"));
    }

    #[test]
    fn a_well_known_file_wins_over_a_page_and_a_page_is_read_when_none_is_there() {
        let made = tempfile::tempdir().unwrap();
        let dir = made.path();
        std::fs::create_dir_all(dir.join("public/img")).unwrap();
        assert_eq!(find(dir), None);
        std::fs::write(dir.join("index.html"), r#"<link rel="icon" href="/img/mark.svg">"#).unwrap();
        std::fs::write(dir.join("public/img/mark.svg"), "<svg/>").unwrap();
        assert_eq!(find(dir), Some(dir.join("public/img/mark.svg")));
        std::fs::write(dir.join("public/favicon.ico"), [0u8]).unwrap();
        assert_eq!(find(dir), Some(dir.join("public/favicon.ico")));
    }
}
