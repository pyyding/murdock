use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub id: String,
    pub name: String,
}

const FILE: &str = "machine.json";

impl Machine {
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        super::read_json(&dir.join(FILE))
    }

    pub fn load_or_create(dir: &Path, name: Option<&str>) -> Result<Self> {
        if let Some(m) = Self::load(dir)? {
            return Ok(m);
        }
        let m = Machine {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.map(str::to_string).unwrap_or_else(hostname),
        };
        m.save(dir)?;
        Ok(m)
    }

    pub fn rename(dir: &Path, name: &str) -> Result<Self> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "a machine's name cannot be empty");
        let mut m = Self::load_or_create(dir, None)?;
        m.name = name.to_string();
        m.save(dir)?;
        Ok(m)
    }

    fn save(&self, dir: &Path) -> Result<()> {
        super::write_private(&dir.join(FILE), &serde_json::to_string_pretty(self)?)
    }
}

pub(crate) fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let out = std::process::Command::new("hostname").arg("-s").output().ok()?;
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "this machine".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_made_once_and_survives_a_rename() {
        let dir = tempfile::tempdir().unwrap();
        let a = Machine::load_or_create(dir.path(), Some("studio")).unwrap();
        assert_eq!(a.name, "studio");
        let b = Machine::load_or_create(dir.path(), Some("other")).unwrap();
        assert_eq!(a, b, "a second load reads the stored machine");
        let c = Machine::rename(dir.path(), "  desk  ").unwrap();
        assert_eq!((c.id.as_str(), c.name.as_str()), (a.id.as_str(), "desk"));
        assert!(Machine::rename(dir.path(), " ").is_err());
    }
}
