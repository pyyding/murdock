//! One command at a time in a repository, whichever of its checkouts it runs in and whether it was typed or
//! came from the window or a phone: what it read is still so when it acts on it. The lock is held by the
//! process, so that of one that died is free.

use std::cell::RefCell;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::brand::ID;

const PATIENCE: Duration = Duration::from_secs(30);
/// For one that has changed something already: to give up would leave that halfway.
const ONCE_BEGUN: Duration = Duration::from_secs(30 * 60);
/// Shorter waits are nobody's to read of.
const UNSAID: Duration = Duration::from_millis(400);

/// Set for what git runs while the lock is held: a hook that calls this app would wait for its own caller.
const INSIDE: &str = crate::env_var!("INSIDE");

/// Where a wait is said, beside the steps of what waits.
pub static SAYS: OnceLock<fn(&str)> = OnceLock::new();

struct Held {
    common_dir: PathBuf,
    who: String,
    _file: File,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// The repository is this thread's until it goes.
pub struct Lock(());

impl Drop for Lock {
    fn drop(&mut self) {
        HELD.set(None);
    }
}

/// Whether this thread has it: one that has not only reads.
pub(super) fn held(common_dir: &Path) -> bool {
    HELD.with_borrow(|h| h.as_ref().is_some_and(|h| h.common_dir == common_dir))
}

/// Nothing where this thread has it already.
pub fn lock(common_dir: &Path, who: &str) -> Result<Option<Lock>> {
    if held(common_dir) {
        return Ok(None);
    }
    take(common_dir, who, PATIENCE)?;
    Ok(Some(Lock(())))
}

fn take(common_dir: &Path, who: &str, patience: Duration) -> Result<()> {
    let dir = common_dir.join(ID);
    let at = dir.join("lock");
    let open = || -> std::io::Result<File> {
        std::fs::create_dir_all(&dir)?;
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&at)
    };
    let nothing = || format!("{} cannot be written, so nothing was changed", at.display());
    let mut file = open().with_context(nothing)?;
    let start = Instant::now();
    let mut waits = None;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(e)) => return Err(e).with_context(nothing),
            Err(TryLockError::WouldBlock) => {}
        }
        if start.elapsed() > UNSAID && waits.is_none() {
            let holder = name_in(&mut file);
            if std::env::var_os(INSIDE).is_some_and(|it| Path::new(&it) == common_dir) {
                bail!("{holder} runs the hook this comes from, and nothing else may run here until it ends");
            }
            let said = format!("Wait for {holder} to end");
            if let Some(say) = SAYS.get() {
                say(&said);
            }
            waits = Some((crate::progress::step(said), holder));
        }
        if start.elapsed() > patience {
            let holder = waits.map_or_else(|| name_in(&mut file), |(_, holder)| holder);
            bail!(
                "{holder} is still running in this repository, so nothing was changed; try again once it ends"
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some((step, _)) = waits {
        step.done();
    }
    // Only for who waits: it is no matter where it cannot be written.
    let _ = file.set_len(0).and_then(|()| file.rewind());
    let _ = file.write_all(format!("`{who}` (process {})", std::process::id()).as_bytes());
    HELD.set(Some(Held { common_dir: common_dir.into(), who: who.into(), _file: file }));
    Ok(())
}

fn name_in(file: &mut File) -> String {
    let mut name = String::new();
    let read = file.rewind().and_then(|()| file.read_to_string(&mut name));
    match read {
        Ok(_) if !name.is_empty() => name,
        _ => "another command".into(),
    }
}

/// Lets others have the repository while this thread waits for something outside of it.
pub fn let_go<T>(wait: impl FnOnce() -> T) -> Result<T> {
    let held = HELD.take().map(|h| (h.common_dir.clone(), h.who.clone()));
    let out = wait();
    if let Some((common_dir, who)) = held {
        take(&common_dir, &who, ONCE_BEGUN)?;
    }
    Ok(out)
}

/// What the gits of this thread are told, so that a hook's call of this app knows whose it is.
pub(super) fn inside() -> Option<(&'static str, PathBuf)> {
    HELD.with_borrow(|h| h.as_ref().map(|h| (INSIDE, h.common_dir.clone())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time_and_free_once_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let first = lock(dir.path(), "first").unwrap().unwrap();
        assert!(lock(dir.path(), "first again").unwrap().is_none(), "a thread waits for itself");
        let other = |patience| {
            let at = dir.path().to_path_buf();
            crate::work::spawn("test", move || take(&at, "other", patience).map(|()| HELD.set(None)))
        };
        let refused = other(Duration::from_millis(1)).join().unwrap().unwrap_err().to_string();
        assert!(
            refused.starts_with("`first` (process ") && refused.contains("nothing was changed"),
            "{refused}"
        );
        let waits = other(PATIENCE);
        assert!(let_go(|| waits.join().unwrap()).unwrap().is_ok(), "held while it waited");
        assert!(other(Duration::from_millis(1)).join().unwrap().is_err(), "not taken again after the wait");
        drop(first);
        assert!(other(Duration::from_millis(1)).join().unwrap().is_ok());
    }
}
