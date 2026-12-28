use std::path::Path;

use anyhow::Result;
use toml_edit::DocumentMut;

use super::edits::Edits;
use super::mine::{Mine, name_of};
use super::plan::{Planned, set_layer};
use super::{Layer, lines};
use crate::brand::NAME;

pub fn clear(mine: &Mine) -> Result<Planned> {
    let mut edits = Edits::of(mine);
    let mut out = Planned::default();
    let mut doc: DocumentMut = mine.text.parse()?;
    set_layer(&mut doc, &Layer::default())?;
    if doc.to_string() != mine.text {
        edits.set(mine.config.clone(), Some(doc.to_string()), "remove your setup choices")?;
    }
    edits.0.sort_by_key(|w| w.path != mine.config);
    for file in mine.personal() {
        take(&mut edits, &mut out, &file, None)?;
    }
    finish(edits, out, None, "your setup")
}

pub(super) fn take(edits: &mut Edits, out: &mut Planned, file: &Path, root: Option<&Path>) -> Result<()> {
    let Some(text) = edits.text(file)? else { return Ok(()) };
    match lines::take(&text) {
        Ok(left) if left == text => Ok(()),
        Ok(left) => {
            let left = Some(left).filter(|t| !t.trim().is_empty());
            let what = match left {
                Some(_) => format!("remove only the {NAME} lines"),
                None => format!("contains only the {NAME} lines"),
            };
            edits.set(file.to_path_buf(), left, what)
        }
        Err(e) => {
            out.then.push(format!("{} is left as it is: {e}.", name_of(file, root)));
            Ok(())
        }
    }
}

pub(super) fn finish(edits: Edits, mut out: Planned, root: Option<&Path>, what: &str) -> Result<Planned> {
    let (writes, files) = edits.done(root);
    out.writes = writes;
    if !out.writes.is_empty() {
        out.says.push(format!("Remove {what}."));
        out.says.extend(files);
        out.says.append(&mut out.then);
    }
    Ok(out)
}
