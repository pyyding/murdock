//! A chart as a PNG with its text kept inside, for a host that draws no charts, and for the phone.

use std::fmt::Write as _;
use std::sync::OnceLock;

use resvg::usvg::{self, fontdb};

use super::paint::{Edge, Ink, Inks, Mark, Step};
use super::{Drawing, Face, MOST_TEXT, Measure, Rect, Refused, Rgb};

/// The width a chart is laid out for when it is sent to a host: about that of a description.
const ROOM: f32 = 840.;
const PAD: f32 = 20.;
const SHARP: f32 = 2.;
/// The most pixels along a side, and in all, so that no chart makes a picture too big to send.
const MOST_SIDE: f32 = 12_000.;
const MOST_AREA: f32 = 24e6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ground {
    Light,
    Dark,
}

struct Fonts {
    db: std::sync::Arc<fontdb::Database>,
    family: String,
    plain: fontdb::ID,
    strong: fontdb::ID,
}

/// The fonts of this computer, read once.
fn fonts() -> Option<&'static Fonts> {
    static FONTS: OnceLock<Option<Fonts>> = OnceLock::new();
    const SANS: [&str; 10] = [
        "Inter",
        "SF Pro Text",
        "Helvetica Neue",
        "Segoe UI",
        "Noto Sans",
        "Adwaita Sans",
        "Cantarell",
        "DejaVu Sans",
        "Liberation Sans",
        "Arial",
    ];
    let read = || {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let of = |family: &str, weight| {
            let families = [fontdb::Family::Name(family)];
            let id = db.query(&fontdb::Query { families: &families, weight, ..Default::default() })?;
            db.with_face_data(id, |data, n| ttf_parser::Face::parse(data, n).ok()?.glyph_index('a'))??;
            Some(id)
        };
        let any = || {
            let upright = |f: &&fontdb::FaceInfo| f.style == fontdb::Style::Normal && !f.monospaced;
            let mut all = db.faces().filter(upright).filter_map(|f| f.families.first());
            all.find(|(f, _)| of(f, fontdb::Weight::NORMAL).is_some()).map(|(f, _)| f.clone())
        };
        let named = SANS.iter().find(|f| of(f, fontdb::Weight::NORMAL).is_some());
        let family = named.map(|f| f.to_string()).or_else(any)?;
        let (plain, strong) = (of(&family, fontdb::Weight::NORMAL)?, of(&family, fontdb::Weight::MEDIUM)?);
        Some(Fonts { db: db.into(), family, plain, strong })
    };
    FONTS.get_or_init(read).as_ref()
}

/// Every character by its own advance in the font that will draw it, or a full square in one that lacks it.
struct Advances<'a> {
    plain: ttf_parser::Face<'a>,
    strong: ttf_parser::Face<'a>,
}

impl Measure for Advances<'_> {
    fn width(&self, text: &str, face: Face) -> f32 {
        let font = if face == Face::Title { &self.strong } else { &self.plain };
        let em = f32::from(font.units_per_em()).max(1.);
        let one = |c: char| match font.glyph_index(c).and_then(|g| font.glyph_hor_advance(g)) {
            Some(w) => f32::from(w) / em,
            None => 1.05,
        };
        text.chars().map(one).sum::<f32>() * face.size()
    }
}

fn no_font<T>() -> Result<T, Refused> {
    super::refused("this computer has no font to draw it with")
}

/// What a picture of a chart is made for.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub ground: Ground,
    pub room: f32,
    /// Nothing is drawn behind the chart: it stands on a surface of the app's own.
    pub clear: bool,
}

impl Look {
    /// For a reader whose page and width are not known.
    pub const ATTACHED: Look = Look { ground: Ground::Light, room: ROOM, clear: false };

    fn pad(self) -> f32 {
        if self.clear { 2. } else { PAD }
    }
}

/// `source` laid out for `room`, with the fonts of this computer.
pub fn laid(source: &str, room: f32) -> Result<Drawing, Refused> {
    let Some(fonts) = fonts() else { return no_font() };
    let drawing = fonts.db.with_face_data(fonts.plain, |plain, a| {
        fonts.db.with_face_data(fonts.strong, |strong, b| {
            let face = |data, n| ttf_parser::Face::parse(data, n).ok();
            let (Some(plain), Some(strong)) = (face(plain, a), face(strong, b)) else { return no_font() };
            super::draw(source, room, &Advances { plain, strong })
        })
    });
    drawing.flatten().unwrap_or_else(no_font)
}

/// `source` drawn as `look` says, as a PNG that holds `source` too.
pub fn png(source: &str, look: Look) -> Result<Vec<u8>, Refused> {
    painted(&laid(source, look.room)?, source, look)
}

/// `drawing` in the colours of `look`, as a PNG that holds `source`, the text it was drawn from.
pub fn painted(drawing: &Drawing, source: &str, look: Look) -> Result<Vec<u8>, Refused> {
    let Some(fonts) = fonts() else { return no_font() };
    let (w, h) = (drawing.w + 2. * look.pad(), drawing.h + 2. * look.pad());
    let k = SHARP.min(MOST_SIDE / w.max(h)).min((MOST_AREA / (w * h)).sqrt());
    let svg = svg(drawing, look, &fonts.family);
    let options = usvg::Options { fontdb: fonts.db.clone(), ..Default::default() };
    let broke = |_| Refused("its picture could not be made".into());
    let tree = usvg::Tree::from_str(&svg, &options).map_err(broke)?;
    let size = ((w * k).ceil().max(1.) as u32, (h * k).ceil().max(1.) as u32);
    let Some(mut pixels) = resvg::tiny_skia::Pixmap::new(size.0, size.1) else {
        return super::refused("it is too big to make a picture of");
    };
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(k, k), &mut pixels.as_mut());
    let png = pixels.encode_png().map_err(|_| Refused("its picture could not be made".into()))?;
    Ok(with_text(&png, source))
}

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const KEYWORD: &[u8] = b"Mermaid\0\0\0\0\0";

/// `png` with `text` in a chunk of its own after the first, which readers of pictures pass over.
fn with_text(png: &[u8], text: &str) -> Vec<u8> {
    // The signature and the header chunk, always 13 bytes long.
    let head = SIGNATURE.len() + 12 + 13;
    let mut kind = b"iTXt".to_vec();
    kind.extend(KEYWORD);
    kind.extend(text.as_bytes());
    let mut crc = flate2::Crc::new();
    crc.update(&kind);
    let mut out = png[..head].to_vec();
    out.extend((kind.len() as u32 - 4).to_be_bytes());
    out.extend(&kind);
    out.extend(crc.sum().to_be_bytes());
    out.extend(&png[head..]);
    out
}

/// The chart's text `with_text` put in `png`.
pub fn text_in(png: &[u8]) -> Option<String> {
    let mut rest = png.strip_prefix(SIGNATURE)?;
    loop {
        let (long, after) = rest.split_first_chunk::<4>()?;
        let long = u32::from_be_bytes(*long) as usize;
        let (kind, after) = after.split_first_chunk::<4>()?;
        let data = after.get(..long)?;
        if kind == b"iTXt"
            && let Some(text) = data.strip_prefix(KEYWORD)
        {
            return (text.len() <= MOST_TEXT).then(|| String::from_utf8(text.to_vec()).ok()).flatten();
        }
        rest = after.get(long + 4..)?;
    }
}

const fn grey(v: f32) -> Rgb {
    [v, v, v]
}

impl Look {
    fn inks(self) -> Inks {
        let (ground, plain, text, muted, edge) = match self.ground {
            Ground::Light => (1., 0.98, 0.12, 0.36, 0.76),
            Ground::Dark => (0.09, 0.14, 0.92, 0.68, 0.36),
        };
        // A shade of whatever it stands on.
        let shade = Ink { rgb: grey(1.), alpha: if self.ground == Ground::Light { 0.6 } else { 0.06 } };
        let plain = grey(plain);
        let sheet = if self.clear { shade } else { plain.into() };
        Inks { ground: grey(ground), plain, sheet, text: grey(text), muted: grey(muted), edge: grey(edge) }
    }
}

fn hex(c: Rgb) -> String {
    let one = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", one(c[0]), one(c[1]), one(c[2]))
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\r' | '\t' => out.push(' '),
            // What no XML may hold.
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

fn svg(drawing: &Drawing, look: Look, family: &str) -> String {
    let pad = look.pad();
    let (w, h) = (drawing.w + 2. * pad, drawing.h + 2. * pad);
    let inks = look.inks();
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="{w}" height="{h}" fill="{}"/><g transform="translate({pad} {pad})" font-family="{}">"#,
        if look.clear { "none".into() } else { hex(inks.ground) },
        escaped(family),
    );
    drawing.marks(inks, &mut |mark| written(&mut out, mark));
    out.push_str("</g></svg>");
    out
}

fn written(out: &mut String, mark: Mark) {
    let _ = match mark {
        Mark::Box { at: Rect { x, y, w, h }, corner, fill, edge } => write!(
            out,
            r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{corner}" {}/>"#,
            inked(fill, edge)
        ),
        Mark::Path { steps, closed, fill, edge } => {
            out.push_str("<path d=\"");
            for (n, step) in steps.iter().enumerate() {
                let _ = match step {
                    Step::To((x, y)) => write!(out, "{}{x} {y}", if n == 0 { 'M' } else { 'L' }),
                    Step::Round { by, to } => write!(out, "Q{} {} {} {}", by.0, by.1, to.0, to.1),
                    Step::Bow { by: [a, b], to } => {
                        write!(out, "C{} {} {} {} {} {}", a.0, a.1, b.0, b.1, to.0, to.1)
                    }
                };
            }
            write!(out, r#"{}" {}/>"#, if closed { "Z" } else { "" }, inked(fill, edge))
        }
        Mark::Text { at, text, face, ink, left } => {
            let (x, anchor) = if left { (at.x, "start") } else { (at.x + at.w / 2., "middle") };
            let weight = if face == Face::Title { 500 } else { 400 };
            let size = face.size();
            // A line's letters stand on its base, a little over two thirds down it.
            let y = at.y + at.h / 2. + size * 0.35;
            write!(
                out,
                r#"<text x="{x}" y="{y}" text-anchor="{anchor}" font-size="{size}" font-weight="{weight}" fill="{}" xml:space="preserve">{}</text>"#,
                hex(ink),
                escaped(text)
            )
        }
    };
}

fn inked(fill: Option<Ink>, edge: Option<Edge>) -> String {
    let mut out = match fill {
        Some(Ink { rgb, alpha }) => format!(r#"fill="{}" fill-opacity="{alpha}""#, hex(rgb)),
        None => r#"fill="none""#.into(),
    };
    if let Some(Edge { width, ink: Ink { rgb, alpha }, dash }) = edge {
        let _ = write!(out, r#" stroke="{}" stroke-opacity="{alpha}" stroke-width="{width}""#, hex(rgb));
        if let Some([on, off]) = dash {
            let _ = write!(out, r#" stroke-dasharray="{on} {off}""#);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_holds_the_text_it_was_drawn_from() {
        let source = "stateDiagram-v2\n  [*] --> Read: a <b> & \"c\"\n  Read --> Won: ż 名 🙂\n  classDef good fill:#dfd\n  class Won good";
        for ground in [Ground::Light, Ground::Dark] {
            let png = png(source, Look { ground, ..Look::ATTACHED }).unwrap();
            assert_eq!(text_in(&png).as_deref(), Some(source));
            let size = imagesize::blob_size(&png).unwrap();
            assert!(size.width > 100 && size.height > 100, "{size:?}");
        }
        assert!(png("pie\n  \"a\" : 1", Look::ATTACHED).is_err());
    }

    #[test]
    fn no_other_bytes_hold_a_text() {
        let png = png("flowchart TD\n  A --> B", Look::ATTACHED).unwrap();
        for cut in 0..png.len().min(120) {
            let _ = text_in(&png[..cut]);
        }
        assert_eq!(text_in(b"GIF89a"), None);
        assert_eq!(text_in(b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffiTXtMermaid"), None);
        let long = with_text(&png, &"a".repeat(MOST_TEXT + 1));
        assert_eq!(text_in(&long), None);
    }
}
