use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::intel::deps::plain;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Review,
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Contrast {
    #[default]
    Adjust,
    Warn,
    Off,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<Contrast>,
}

impl Layer {
    pub fn is_empty(&self) -> bool {
        *self == Layer::default()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settings {
    pub order: Order,
    pub contrast: Contrast,
}

pub fn path(root: &Path) -> PathBuf {
    crate::brand::shared(root, "review.toml")
}

pub fn repository(root: &Path) -> Layer {
    repository_read(root).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::review", "{}: {e}", path(root).display());
        Layer::default()
    })
}

/// The repository's layer, or why its file does not parse: a key an earlier build wrote, say.
/// No file is an empty layer.
pub fn repository_read(root: &Path) -> Result<Layer, String> {
    match plain::source(&path(root)) {
        Some(text) => toml::from_str(&text).map_err(|e| e.message().to_string()),
        None => Ok(Layer::default()),
    }
}

pub fn resolve(root: Option<&Path>, mine: &Layer) -> Settings {
    let repo = root.map(repository).unwrap_or_default();
    Settings {
        order: mine.order.or(repo.order).unwrap_or_default(),
        contrast: mine.contrast.or(repo.contrast).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_writes_and_drops_one_field_of_the_readers_layer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "# mine\n[ui]\ntheme = \"paper\"\n").unwrap();
        crate::config::write_review_to(&path, "order", Some("path".into())).unwrap();
        crate::config::write_review_to(&path, "contrast", Some("off".into())).unwrap();
        let cfg: crate::config::Config = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(cfg.review.order, Some(Order::Path));
        assert_eq!(cfg.review.contrast, Some(Contrast::Off));
        crate::config::write_review_to(&path, "order", None).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# mine") && !text.contains("order"), "{text}");
    }

    #[test]
    fn the_readers_layer_wins_over_the_repositorys_field_by_field() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".murdock")).unwrap();
        std::fs::write(path(root), "order = \"path\"\ncontrast = \"off\"\n").unwrap();
        let mine = Layer { contrast: Some(Contrast::Warn), ..Layer::default() };
        let s = resolve(Some(root), &mine);
        assert_eq!(s.order, Order::Path, "the repository's, nothing over it");
        assert_eq!(s.contrast, Contrast::Warn, "the reader's over the repository's");
        assert_eq!(resolve(None, &Layer::default()), Settings::default());
    }
}
