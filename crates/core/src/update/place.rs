use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Off {
    Dev,
    NoChannel,
    Packaged(String),
    NotInstalled,
    ReadOnly(PathBuf),
}

impl std::fmt::Display for Off {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Off::Dev => write!(f, "this is a build from a checkout, which `just update` updates"),
            Off::NoChannel => write!(f, "this build does not know where releases are"),
            Off::Packaged(by) => write!(f, "{by} installed this copy, so {by} updates it"),
            Off::NotInstalled if cfg!(target_os = "macos") => {
                write!(f, "drag Murdock to Applications and open it there to get updates")
            }
            Off::NotInstalled => write!(f, "this copy was not installed, so it does not update itself"),
            Off::ReadOnly(p) => write!(f, "no permission to change {}", p.display()),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Release {
    pub version: semver::Version,
    #[serde(default)]
    pub packaged_by: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Bundle,
    Folder,
}

impl Shape {
    pub fn here() -> Shape {
        if cfg!(target_os = "macos") { Shape::Bundle } else { Shape::Folder }
    }

    pub fn program(self, unit: &Path) -> PathBuf {
        match self {
            Shape::Bundle => unit.join("Contents/MacOS").join(crate::brand::NAME),
            Shape::Folder => unit.join("bin").join(crate::brand::CLI),
        }
    }

    fn note(self, unit: &Path) -> PathBuf {
        match self {
            Shape::Bundle => unit.join("Contents/Resources/release.json"),
            Shape::Folder => unit.join("release.json"),
        }
    }

    /// The licences of what the copy carries, written by `scripts/licences.py`.
    fn notices(self, unit: &Path) -> PathBuf {
        const NAME: &str = "THIRD-PARTY-NOTICES.txt";
        match self {
            Shape::Bundle => unit.join("Contents/Resources").join(NAME),
            Shape::Folder => unit.join(NAME),
        }
    }

    pub(super) fn notices_beside(self, program: &Path) -> Option<PathBuf> {
        Some(self.notices(&self.unit_of(program)?)).filter(|f| f.is_file())
    }

    fn unit_of(self, program: &Path) -> Option<PathBuf> {
        let up = match self {
            Shape::Bundle => 3,
            Shape::Folder => 2,
        };
        let unit = program.ancestors().nth(up)?;
        (self.program(unit) == program).then(|| unit.to_path_buf())
    }

    pub(super) fn release(self, unit: &Path) -> Option<Release> {
        let note = fs::read(self.note(unit)).ok()?;
        self.program(unit).is_file().then(|| serde_json::from_slice(&note).ok())?
    }
}

pub(super) fn unit(program: &Path, shape: Shape) -> Result<PathBuf, Off> {
    let path = program.to_string_lossy();
    let in_slot = path.contains(&format!("/.{}-update/", crate::brand::ID));
    if in_slot || path.contains("/AppTranslocation/") || path.starts_with("/Volumes/") {
        return Err(Off::NotInstalled);
    }
    let unit = shape.unit_of(program).ok_or(Off::NotInstalled)?;
    let release = shape.release(&unit).ok_or(Off::NotInstalled)?;
    if let Some(by) = release.packaged_by {
        return Err(Off::Packaged(by));
    }
    if cfg!(target_os = "macos")
        && ["/opt/homebrew", "/usr/local"]
            .iter()
            .any(|p| Path::new(p).join("Caskroom").join(crate::brand::ID).is_dir())
    {
        return Err(Off::Packaged("Homebrew".into()));
    }
    let parent = unit.parent().ok_or(Off::NotInstalled)?;
    if !writable(parent) || !writable(&unit) {
        return Err(Off::ReadOnly(unit));
    }
    Ok(unit)
}

fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notices_are_where_the_release_puts_them() {
        let scripts = [
            (Shape::Bundle, include_str!("../../../../scripts/release-macos.sh"), "$APP/"),
            (Shape::Folder, include_str!("../../../../scripts/release-linux.sh"), "$UNIT/"),
        ];
        for (shape, script, unit) in scripts {
            let file = shape.notices(Path::new(""));
            assert!(script.contains(&format!("licences.py write \"{unit}{}\"", file.display())), "{shape:?}");
        }
    }

    #[test]
    fn a_copy_without_notices_offers_none() {
        let made = tempfile::tempdir().unwrap();
        let unit = made.path();
        let program = Shape::Folder.program(unit);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        assert_eq!(Shape::Folder.notices_beside(&program), None);
        fs::write(Shape::Folder.notices(unit), "MIT").unwrap();
        assert_eq!(Shape::Folder.notices_beside(&program), Some(Shape::Folder.notices(unit)));
    }
}
