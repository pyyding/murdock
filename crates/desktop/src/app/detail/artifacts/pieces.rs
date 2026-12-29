//! Every artifact of a page once, in the order it is shown: what the description shows, where it stands in
//! it, then the rest. Nothing here draws or reads a file.

use crate::app::Main;
use crate::app::media::{Kind, Shown, is_shown_by};
use crate::change::Change;
use crate::markdown::Block;
use gpui::SharedString;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum What {
    Picture {
        url: String,
    },
    Film {
        url: String,
        alt: SharedString,
    },
    /// One that is no part of the text, and its place in `Main::attachments`.
    Own(usize, Shown),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Piece {
    /// What it is told from the others by, whatever lands around it.
    pub(super) id: SharedString,
    pub(super) name: SharedString,
    /// Whose it is and of which commit, where its name does not say it.
    pub(super) from: Option<SharedString>,
    /// Kept on this computer only: the reviewers do not see it.
    pub(super) local: bool,
    /// The block of the description it stands for, which is one line there.
    pub(super) block: Option<usize>,
    pub(super) what: What,
}

/// On one line, whatever a caption, a table's field or a paragraph holds.
pub(super) fn in_a_line(says: &str) -> SharedString {
    let lines: Vec<&str> = says.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    lines.join(" ").into()
}

impl Piece {
    /// Why it may not be so any more.
    pub(super) fn stale(&self) -> Option<SharedString> {
        match &self.what {
            What::Own(_, a) => a.stale.clone().map(SharedString::from),
            _ => None,
        }
    }
}

/// `sent`: the change is a pull request, so its description is on the host.
fn pieces(blocks: &[Block], own: Vec<Shown>, sent: bool) -> Vec<Piece> {
    let in_text = blocks.iter().enumerate().filter_map(|(block, b)| {
        let Block::Picture { url, fallback, caption, .. } = b else { return None };
        let film = murdock_core::artifact_files::is_recording(&fallback.text, url);
        let says = caption.clone().map_or(fallback.text.clone(), SharedString::from);
        // What a picture without words is called in a text.
        let name = match says.trim().is_empty() || says == crate::markdown::unnamed(url) {
            true => if film { "Recording" } else { "Picture" }.into(),
            false => in_a_line(&says),
        };
        Some(Piece {
            id: url.clone().into(),
            name,
            from: None,
            // A picture that was not sent yet has the file's own address, pull request or not.
            local: !sent || url.starts_with("file://"),
            block: Some(block),
            what: match film {
                true => What::Film { url: url.clone(), alt: fallback.text.clone() },
                false => What::Picture { url: url.clone() },
            },
        })
    });
    let mut out: Vec<Piece> = in_text.collect();
    let shown: Vec<&Block> = out.iter().filter_map(|p| blocks.get(p.block?)).collect();
    let own = own.into_iter().enumerate().filter(|(_, a)| !shown.iter().any(|b| is_shown_by(a, b)));
    let own: Vec<Piece> = own
        .map(|(at, a)| {
            let from = a.from.clone().map(SharedString::from);
            let id = match &a.kind {
                Kind::Artifact(k) => format!("artifact {k} {}", a.title),
                _ => a.path.to_string_lossy().into_owned(),
            };
            let (id, name) = (id.into(), in_a_line(&a.title));
            Piece { id, name, from, local: a.local, block: None, what: What::Own(at, a) }
        })
        .collect();
    out.extend(own);
    // The same picture twice in a text is two pieces.
    let mut met = std::collections::HashSet::new();
    for p in &mut out {
        while !met.insert(p.id.clone()) {
            p.id = format!("{} again", p.id).into();
        }
    }
    out
}

impl Main {
    pub(super) fn pieces_of(&self, c: &Change) -> Vec<Piece> {
        // A README keeps its pictures where it shows them.
        if c.repo.is_some() {
            return Vec::new();
        }
        pieces(c.description.blocks(), self.attachments(c), c.pr.is_some())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::markdown::blocks;

    fn artifact(name: &str, local: bool) -> Shown {
        Shown {
            kind: Kind::Picture,
            path: format!("/store/{name}").into(),
            title: name.into(),
            from: Some("in the description".into()),
            remove: Some(("feat".into(), 1)),
            stale: None,
            local,
            url: None,
        }
    }

    fn of(text: &str, sent: bool, own: Vec<Shown>) -> Vec<Piece> {
        pieces(&blocks(text), own, sent)
    }

    fn names(all: &[Piece]) -> Vec<&str> {
        all.iter().map(|p| p.name.as_ref()).collect()
    }

    #[test]
    fn only_what_the_reviewers_can_open_says_it_is_on_the_pull_request() {
        let text = "![sent](https://host/a.png)\n\ntext\n\n![kept](file:///store/b.png)";
        let on_host = |sent: bool, own: Vec<Shown>| -> Vec<(String, bool)> {
            of(text, sent, own).iter().map(|p| (p.name.to_string(), !p.local)).collect()
        };
        assert_eq!(on_host(true, vec![]), [("sent".into(), true), ("kept".into(), false)]);
        assert_eq!(on_host(false, vec![]), [("sent".into(), false), ("kept".into(), false)]);
        let own = vec![artifact("up.png", false), artifact("used, not pushed.png", true)];
        assert_eq!(
            on_host(true, own)[2..],
            [("up.png".into(), true), ("used, not pushed.png".into(), false)],
            "used in the text is not yet sent"
        );
    }

    #[test]
    fn the_text_comes_first_in_its_own_order_and_a_diagram_stays_in_it() {
        let text = "## Before\n\n![](https://h/a.png)\n\n```mermaid\ngraph TD; a-->b\n```\n\n![](https://h/b.mp4)\n\n![after](https://h/c.png)";
        let all = of(text, true, vec![artifact("more.png", true)]);
        assert_eq!(names(&all), ["Picture", "Recording", "after", "more.png"]);
        assert_eq!(all.iter().map(|p| p.block).collect::<Vec<_>>(), [Some(1), Some(3), Some(4), None]);
    }

    #[test]
    fn every_piece_is_there_once_and_is_told_from_the_others() {
        let text = "![a](https://h/a.png)\n\nand a.png again, also b.png\n\n![film](https://h/a.mp4)\n\n![a](https://h/a.png)";
        let own = vec![artifact("a.png", true), artifact("b.png", true)];
        let all = of(text, true, own);
        assert_eq!(names(&all), ["a", "film", "a", "b.png"], "a file the text only names is still shown");
        let mut sent = artifact("c.png", false);
        sent.url = Some("https://h/a.png".into());
        assert_eq!(names(&of(text, true, vec![sent])), ["a", "film", "a"], "the host gave it another name");
        let ids: std::collections::HashSet<_> = all.iter().map(|p| p.id.clone()).collect();
        assert_eq!(ids.len(), all.len());
    }
}
