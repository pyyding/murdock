use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub struct PrivateDir(PathBuf);

impl PrivateDir {
    pub fn make(what: &str) -> Result<Self> {
        let name = format!("{}-{}", crate::brand::temp_name(what), uuid::Uuid::new_v4().simple());
        let dir = std::env::temp_dir().join(name);
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&dir).with_context(|| format!("making {}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl std::ops::Deref for PrivateDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_new_its_own_and_gone_when_dropped() {
        let (a, b) = (PrivateDir::make("t").unwrap(), PrivateDir::make("t").unwrap());
        assert_ne!(*a, *b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&*a).unwrap().permissions().mode() & 0o777, 0o700);
        }
        let at = a.to_path_buf();
        std::fs::write(at.join("x"), "y").unwrap();
        drop(a);
        assert!(!at.exists());
        assert!(b.exists());
    }
}
