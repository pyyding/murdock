use std::path::PathBuf;

use murdock_core::brand;
use serde::{Serialize, de::DeserializeOwned};

pub const ENV: &str = murdock_core::env_var!("INSTANCE");

pub fn name() -> Option<String> {
    let raw = match std::env::var(ENV) {
        Ok(v) => v,
        Err(_) => worktree_of_exe()?,
    };
    let clean: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let clean = clean.trim_matches('-').to_string();
    (!clean.is_empty()).then_some(clean)
}

fn worktree_of_exe() -> Option<String> {
    let exe = brand::program()?;
    let checkout = exe.parent()?.parent()?.parent()?;
    if exe.parent()?.parent()?.file_name()? != "target" || !checkout.join(".git").is_file() {
        return None;
    }
    Some(checkout.file_name()?.to_string_lossy().into_owned())
}

pub fn file(stem: &str, ext: &str) -> String {
    match name() {
        Some(n) => format!("{stem}-{n}.{ext}"),
        None => format!("{stem}.{ext}"),
    }
}

fn kept(stem: &str) -> Option<PathBuf> {
    Some(brand::data_dir()?.join(file(stem, "json")))
}

/// What `save` left under that name. None too where the file does not parse.
pub fn load<T: DeserializeOwned>(stem: &str) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(kept(stem)?).ok()?).ok()
}

/// Written beside the file and moved over it, so a stop in the middle leaves the one before.
pub fn save(stem: &str, value: &impl Serialize) {
    let Some(p) = kept(stem) else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(value) {
        let part = p.with_extension("json.tmp");
        let _ = std::fs::write(&part, json).and_then(|()| std::fs::rename(&part, &p));
    }
}

pub fn app_id() -> String {
    match name() {
        Some(n) => format!("{}-{n}", brand::ID),
        None => brand::ID.into(),
    }
}

pub fn title() -> String {
    match name() {
        Some(n) => format!("{} · {n}", brand::NAME),
        None => brand::NAME.into(),
    }
}
