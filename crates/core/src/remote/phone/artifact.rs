use std::time::Duration;

use anyhow::Result;

use super::each::{Said, each};
use super::read::Reading;
use super::wire::{ArtifactRow, ArtifactView, PageView};
use super::{no, text, trouble};
use crate::forge::artifacts::page::{self, Allowed};
use crate::forge::artifacts::{Artifact, Kind, reading, short};
use crate::session::Session;

/// A change's artifacts, or why the host did not say them.
pub(super) type Heard = Result<Vec<Artifact>, String>;

/// How long a change waits for them: it is read to be answered, and they come beside it.
const SOON: Duration = Duration::from_secs(5);

/// Pull request `pr`'s artifacts on a host that keeps them itself. Elsewhere they are among the comments.
pub(super) fn heard(s: &Session, pr: u64) -> Option<Heard> {
    let forge = s.forge.native_artifacts().then(|| s.forge.clone())?;
    let said = each(vec![move || forge.artifacts(pr)], SOON).pop()?;
    Some(match said {
        Said::This(all) => all.map_err(|e| trouble(&e)),
        Said::Late => Err("The host did not answer in time".into()),
        Said::Broke => Err("They could not be read".into()),
    })
}

fn all(r: &Reading) -> &[Artifact] {
    r.artifacts.as_deref().unwrap_or_default()
}

/// The texts in them that may show pictures and are in no comment.
pub(super) fn texts(r: &Reading) -> impl Iterator<Item = &str> {
    let own = all(r).iter().filter(|a| a.kind == Kind::Markdown && a.comment.is_none());
    own.map(|a| a.body.as_str())
}

/// `text` is a page's, for where the page does not show. As the page, it loads nothing: a picture in it is a link.
fn no_pictures(text: &str) -> String {
    text.replace("![", "[")
}

/// `a` as it is now. Written anew it is another one, so what was allowed for a page goes no further.
fn key_of(a: &Artifact) -> String {
    let who = a.author_id.as_deref().unwrap_or(&a.author);
    let said = serde_json::json!([a.name, who, a.mine, a.commit, a.page, a.body]);
    crate::remote::hash(&said.to_string())[..24].to_string()
}

pub(super) fn rows(r: &Reading) -> Vec<ArtifactRow> {
    let head = r.pr.as_ref().and_then(|p| p.source_commit.as_deref());
    all(r)
        .iter()
        .map(|a| ArtifactRow {
            key: key_of(a),
            name: a.name.clone(),
            kind: a.kind.label().into(),
            author: if a.mine { "you".into() } else { a.author.clone() },
            at: a.commit.as_deref().map(short),
            updated: a.updated.clone(),
            stale: a.behind(head),
        })
        .collect()
}

pub(super) fn read(s: &Session, r: &Reading, key: &str, to: Allowed) -> Result<ArtifactView> {
    if let Err(why) = &r.artifacts {
        return Err(no(500, format!("The change's artifacts could not be read: {why}")));
    }
    let a = all(r).iter().find(|a| key_of(a) == key).ok_or_else(|| {
        no(404, "the artifact was changed or removed; go back to see the change's artifacts as they are now")
    })?;
    if !page::runs(a) {
        return Ok(ArtifactView { markdown: text::block(&a.reading()), page: None, note: None });
    }
    let from = r.pr.as_ref().map(|p| (s.forge.as_ref(), p.id));
    let conn = s.config.connection_of(&s.repo).ok();
    Ok(match page::html(a, from, conn.as_ref()) {
        Ok(html) => ArtifactView {
            markdown: text::block(&no_pictures(&reading(&html))),
            page: Some(PageView {
                scripts: page::has_scripts(&html),
                self_contained: !page::from_other_sites(&html, to.scripts),
                html: page::for_a_plain_view(&html, to),
            }),
            note: None,
        },
        Err(e) => {
            let why = match page::not_allowed(&e) {
                Some(says) => {
                    format!("{says} Open it in {} on the computer and allow it there.", crate::brand::NAME)
                }
                None => format!("The page could not be read: {}.", trouble(&e).trim_end_matches('.')),
            };
            let place = page::whereabouts(a).map(|w| format!(" {w}")).unwrap_or_default();
            ArtifactView {
                markdown: text::block(&no_pictures(&a.reading())),
                page: None,
                note: Some(why + &place),
            }
        }
    })
}
