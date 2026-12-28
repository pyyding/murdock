use anyhow::Result;

use super::{Comment, ErrorKind, Forge, Moved, NewComment};
use crate::review::pending;

#[derive(Debug)]
pub struct Posting(());

impl Posting {
    pub(in crate::forge) fn new() -> Self {
        Posting(())
    }

    #[cfg(feature = "raw-comments")]
    pub fn for_a_test() -> Self {
        Posting(())
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Before<'a> {
    Unread,
    Read(&'a [Comment]),
    Tried(&'a [u64]),
}

#[derive(Debug)]
pub struct Unsure {
    pub known: Vec<u64>,
    pub looked: bool,
    why: anyhow::Error,
}

impl std::fmt::Display for Unsure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the host did not say whether it took the comment")
    }
}

impl std::error::Error for Unsure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.why.as_ref())
    }
}

pub fn mine(all: &[Comment]) -> Vec<u64> {
    all.iter().filter(|c| c.author_is_me).map(|c| c.id).collect()
}

/// [`Unsure`]: the host may have taken it. Any other error: it did not.
pub fn post(forge: &dyn Forge, id: u64, c: &NewComment, before: Before) -> Result<Comment> {
    // A reply goes to its thread, whatever became of the line.
    if c.parent.is_none() && c.lost() {
        return Err(Moved::Commits.into());
    }
    let on = c.on()?;
    let there = |known: &[u64]| -> Result<Option<Comment>> {
        forge.invalidate_pr(id);
        let host = forge.comments(id)?;
        let c = pending::as_kept(c, forge.kind(), &host);
        let new =
            |h: &Comment| h.author_is_me && !known.contains(&h.id) && pending::is_posted(&c, h, forge.kind());
        Ok(host.into_iter().find(new))
    };
    let known = match before {
        Before::Unread => mine(&super::unsent(forge.comments(id))?),
        Before::Read(all) => mine(all),
        Before::Tried(known) => match there(known) {
            Ok(Some(posted)) => return Ok(posted),
            Ok(None) => known.to_vec(),
            Err(why) => return Err(Unsure { known: known.to_vec(), looked: false, why }.into()),
        },
    };
    let why = match forge.comment(Posting::new(), id, &c.body, &on) {
        Ok(posted) => return Ok(posted),
        Err(e) if ErrorKind::refused(&e) => return Err(e),
        Err(e) => e,
    };
    let looked = match there(&known) {
        Ok(Some(posted)) => return Ok(posted),
        Ok(None) => true,
        Err(_) => false,
    };
    Err(Unsure { known, looked, why }.into())
}
