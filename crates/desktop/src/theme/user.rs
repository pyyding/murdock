use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use gpui::{Hsla, Rgba, hsla};
use serde::Deserialize;

use super::{GITHUB_DARK, Named, PAPER, Syntax, THEMES, Theme, motion};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub name: Option<String>,
    pub about: Option<String>,
    pub appearance: String,
    pub canvas: String,
    pub accent: String,
    pub motion_ms: Option<u32>,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    pub code: Option<Surface>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub appearance: Option<String>,
    pub canvas: String,
    pub accent: Option<String>,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
}

pub struct Entry {
    pub id: String,
    pub path: PathBuf,
    pub theme: Result<&'static Named, String>,
}

type Stamp = Vec<(PathBuf, Option<SystemTime>, u64)>;

struct Store {
    stamp: Option<Stamp>,
    entries: Vec<Entry>,
}

static STORE: Mutex<Store> = Mutex::new(Store { stamp: None, entries: vec![] });

pub fn dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("MURDOCK_THEMES") {
        return Some(PathBuf::from(d));
    }
    murdock_core::brand::config_dir().map(|d| d.join("themes"))
}

pub fn loaded() -> Vec<&'static Named> {
    let store = STORE.lock().unwrap();
    store.entries.iter().filter_map(|e| e.theme.as_ref().ok().copied()).collect()
}

pub fn reload() -> bool {
    let Some(dir) = dir() else { return false };
    let stamp = stamp(&dir);
    {
        let store = STORE.lock().unwrap();
        if store.stamp.as_ref() == Some(&stamp) {
            return false;
        }
    }
    let entries = stamp.iter().map(|(path, ..)| read(path)).collect::<Vec<_>>();
    for e in &entries {
        if let Err(why) = &e.theme {
            tracing::warn!(target: "murdock::ui", "theme file {}: {why}", e.path.display());
        }
    }
    tracing::info!(target: "murdock::ui", themes = entries.len(), "theme files read");
    *STORE.lock().unwrap() = Store { stamp: Some(stamp), entries };
    true
}

pub fn with_entries<R>(f: impl FnOnce(&[Entry]) -> R) -> R {
    reload();
    f(&STORE.lock().unwrap().entries)
}

fn stamp(dir: &Path) -> Stamp {
    let Ok(read) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Stamp = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let meta = std::fs::metadata(&p).ok();
            let mtime = meta.as_ref().and_then(|m| m.modified().ok());
            (p, mtime, meta.map(|m| m.len()).unwrap_or(0))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn read(path: &Path) -> Entry {
    let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
    let theme = parse_path(&id, path).map_err(|e| format!("{e:#}"));
    Entry { id, path: path.to_path_buf(), theme }
}

/// A file of one of these names is never read as a theme.
pub fn may_be_named(id: &str) -> Result<()> {
    if THEMES.iter().any(|t| t.id == id) {
        bail!("`{id}` is a built-in theme's id; name the file something else");
    }
    if matches!(id, "system" | "light" | "dark") {
        bail!("no theme can be called `{id}`; name the file something else");
    }
    Ok(())
}

fn parse_path(id: &str, path: &Path) -> Result<&'static Named> {
    may_be_named(id)?;
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(Box::leak(Box::new(named(id, &text, Some(path), theirs)?)))
}

/// The theme a file leaves the rest of its colours to, when it is a dark one or a light one.
type Base = fn(dark: bool) -> &'static Theme;

fn theirs(dark: bool) -> &'static Theme {
    if dark { &GITHUB_DARK } else { &PAPER }
}

/// One of the app's own: it says every colour, so there is nothing to fill in from.
pub(super) fn built_in(id: &str, json: &str) -> Result<Named> {
    named(id, json, None, |_| &BLANK)
}

fn named(id: &str, json: &str, path: Option<&Path>, base: Base) -> Result<Named> {
    let file: File = serde_json::from_str(json).context("not a theme file")?;
    let palette = build(&file, base)?;
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    Ok(Named {
        id: leak(id.to_string()),
        name: leak(file.name.clone().unwrap_or_else(|| id.to_string())),
        about: leak(file.about.clone().unwrap_or_else(|| format!("theme file {id}.json"))),
        dark: appearance(&file.appearance)?,
        palette: Box::leak(Box::new(palette)),
        motion_ms: file.motion_ms.unwrap_or(motion::DEFAULT_MS).min(2000),
        file: path.map(|p| leak(p.display().to_string())),
    })
}

fn build(file: &File, base: Base) -> Result<Theme> {
    let dark = appearance(&file.appearance)?;
    let mut theme = derive(base(dark), dark, hex(&file.canvas)?, hex(&file.accent)?);
    overrides(&mut theme, &file.colors)?;
    if let Some(code) = &file.code {
        let dark = code.appearance.as_deref().map(appearance).transpose()?.unwrap_or(dark);
        let accent = code.accent.as_deref().map(hex).transpose()?.unwrap_or(theme.accent);
        let mut surface = derive(base(dark), dark, hex(&code.canvas)?, accent);
        overrides(&mut surface, &code.colors)?;
        theme.code = Some(Box::leak(Box::new(surface)));
    }
    Ok(theme)
}

static BLANK: Theme = {
    macro_rules! blank {
        ([$($f:ident),*], [$($s:ident),*]) => {
            Theme { $($f: gpui::black(),)* syntax: Syntax { $($s: gpui::black(),)* }, code: None }
        };
    }
    roles!(blank)
};

fn appearance(s: &str) -> Result<bool> {
    match s {
        "dark" => Ok(true),
        "light" => Ok(false),
        other => bail!("appearance is `light` or `dark`, not {other:?}"),
    }
}

pub fn hex(s: &str) -> Result<Hsla> {
    let h = s.trim().trim_start_matches('#');
    let full = match h.len() {
        3 => h.chars().flat_map(|c| [c, c]).collect::<String>() + "ff",
        6 => format!("{h}ff"),
        8 => h.to_string(),
        _ => bail!("{s:?} is not a #rrggbb colour"),
    };
    let v = u32::from_str_radix(&full, 16).with_context(|| format!("{s:?} is not a #rrggbb colour"))?;
    Ok(gpui::rgba(v).into())
}

fn shade(base: Hsla, dl: f32) -> Hsla {
    Hsla { l: (base.l + dl).clamp(0., 1.), ..base }
}

fn alpha(c: Hsla, a: f32) -> Hsla {
    Hsla { a, ..c }
}

fn derive(base: &Theme, dark: bool, canvas: Hsla, accent: Hsla) -> Theme {
    let s = if dark { 1. } else { -1. };
    let ink = |l: f32| hsla(canvas.h, (canvas.s * 0.25).min(0.2), l, 1.);
    let on_accent =
        if Rgba::from(accent).r * 0.299 + Rgba::from(accent).g * 0.587 + Rgba::from(accent).b * 0.114 > 0.6 {
            ink(0.1)
        } else {
            hsla(0., 0., 1., 1.)
        };
    Theme {
        background: shade(canvas, -0.025 * s),
        surface: shade(canvas, 0.03 * s),
        elevated: shade(canvas, if dark { 0.05 } else { 0.02 }),
        editor: canvas,
        tab_bar: shade(canvas, -0.025 * s),
        tab_active: canvas,
        border: shade(canvas, 0.11 * s),
        border_variant: shade(canvas, 0.06 * s),
        border_focused: accent,
        text: ink(if dark { 0.9 } else { 0.14 }),
        text_muted: ink(if dark { 0.68 } else { 0.4 }),
        text_placeholder: ink(if dark { 0.52 } else { 0.58 }),
        text_accent: accent,
        text_disabled: ink(if dark { 0.48 } else { 0.62 }),
        text_on_accent: on_accent,
        element_hover: shade(canvas, 0.06 * s),
        ghost_hover: shade(canvas, 0.05 * s),
        ghost_selected: shade(canvas, 0.09 * s),
        accent,
        selection: alpha(accent, 0.25),
        info: accent,
        info_bg: alpha(accent, 0.12),
        hint_bg: alpha(base.hint, 0.1),
        line_number: ink(if dark { 0.4 } else { 0.7 }),
        code: None,
        ..*base
    }
}

fn overrides(theme: &mut Theme, colors: &BTreeMap<String, String>) -> Result<()> {
    for (name, value) in colors {
        let colour = hex(value).with_context(|| format!("colors.{name}"))?;
        if !set(theme, &snake(name), colour) {
            bail!("colors.{name}: no such role (try `text_muted`, `diff_added_bg`, `syntax.string`)");
        }
    }
    Ok(())
}

fn snake(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    match out.as_str() {
        "syntax.type" | "type" => "syntax.type_".into(),
        _ => out,
    }
}

fn set(theme: &mut Theme, name: &str, colour: Hsla) -> bool {
    macro_rules! assign {
        ([$($f:ident),*], [$($s:ident),*]) => {{
            match name {
                $(stringify!($f) => theme.$f = colour,)*
                $(n if n.strip_prefix("syntax.") == Some(stringify!($s)) => theme.syntax.$s = colour,)*
                _ => return false,
            }
            true
        }};
    }
    roles!(assign)
}

pub fn role_names() -> Vec<String> {
    macro_rules! names {
        ([$($f:ident),*], [$($s:ident),*]) => {
            vec![$(stringify!($f).to_string(),)* $(format!("syntax.{}", stringify!($s).trim_end_matches('_')),)*]
        };
    }
    roles!(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(json: &str) -> Result<Theme> {
        build(&serde_json::from_str(json).unwrap(), theirs)
    }

    #[test]
    fn a_code_theme_has_none_of_its_own() {
        let json =
            r##"{"appearance":"dark","canvas":"#1a1b26","accent":"#7aa2f7","code":{"canvas":"#000000"}}"##;
        let t: Theme = theme(json).unwrap();
        let code = t.code.expect("a code theme");
        assert!(code.code.is_none());
        murdock_core::work::on_smallest_stack(|| {
            assert!(format!("{:?}", &t as &Theme).contains("code: Some"))
        });
    }

    #[test]
    fn three_facts_make_a_whole_palette() {
        let t = theme(r##"{"appearance":"dark","canvas":"#1a1b26","accent":"#7aa2f7"}"##).unwrap();
        assert_eq!(t.editor, hex("#1a1b26").unwrap());
        assert_eq!(t.accent, hex("#7aa2f7").unwrap());
        assert!(t.text.l > 0.8, "text is light on a dark canvas");
        assert!(t.surface.l > t.editor.l, "a dark theme's panels sit above its canvas");
        let l = theme(r##"{"appearance":"light","canvas":"#fafafa","accent":"#5c78e2"}"##).unwrap();
        assert!(l.text.l < 0.3);
    }

    #[test]
    fn a_name_that_no_file_may_have_says_why() {
        assert!(may_be_named("mine").is_ok());
        let why = |id: &str| may_be_named(id).unwrap_err().to_string();
        assert!(why("paper").contains("a built-in theme's id"));
        for id in ["system", "light", "dark"] {
            assert!(!why(id).contains("built-in"), "{}", why(id));
        }
    }

    #[test]
    fn colours_override_by_role_name() {
        let t = theme(r##"{"appearance":"dark","canvas":"#000","accent":"#fff","colors":{"textMuted":"#ff0000","syntax.type":"#00ff00","diff_added_bg":"#00ff0033"},"code":{"canvas":"#111111"}}"##)
        .unwrap();
        assert_eq!(t.text_muted, hex("#ff0000").unwrap());
        assert_eq!(t.syntax.type_, hex("#00ff00").unwrap());
        assert!((t.diff_added_bg.a - 0.2).abs() < 0.01);
        assert_eq!(t.code().editor, hex("#111111").unwrap());
        let bad =
            theme(r##"{"appearance":"dark","canvas":"#000","accent":"#fff","colors":{"nope":"#000"}}"##);
        assert!(bad.is_err());
        assert!(role_names().contains(&"syntax.type".to_string()));
    }

    #[test]
    fn a_directory_of_files_is_listed_and_watched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nightfall.json");
        std::fs::write(
            &path,
            r##"{"name":"Nightfall","appearance":"dark","canvas":"#1a1b26","accent":"#7aa2f7"}"##,
        )
        .unwrap();
        std::fs::write(dir.path().join("paper.json"), "{}").unwrap();
        let one = read(&path);
        assert_eq!(one.theme.unwrap().name, "Nightfall");
        assert!(read(&dir.path().join("paper.json")).theme.is_err(), "a built-in's id is refused");
        let before = stamp(dir.path());
        std::fs::write(
            &path,
            r##"{"appearance":"light","canvas":"#ffffff","accent":"#7aa2f7","motion_ms":0}"##,
        )
        .unwrap();
        assert_ne!(before, stamp(dir.path()), "a rewrite is seen");
    }
}
