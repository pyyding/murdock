mod elsewhere;
pub mod page;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::post::{Before, post};
use super::{Comment, Forge, NewComment};
use crate::artifact_files::{self, Refused, attached, scan};
use crate::review::attachments::{StaysHere, kept_in, kept_in_page};
use crate::review::kept_files::{PictureStayed, description_media};
use crate::review::typed;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Markdown,
    Html,
}

impl Kind {
    pub fn of(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("html" | "htm") => Kind::Html,
            _ => Kind::Markdown,
        }
    }
    /// What a file kept with a change is, where it is one of these.
    pub fn of_kept(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        matches!(ext.as_str(), "html" | "htm" | "md" | "markdown").then(|| Kind::of(path))
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Markdown => "MD",
            Kind::Html => "HTML",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub name: String,
    pub kind: Kind,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub author: String,
    /// The host's id for the author's account, where it gives one (`Comment::author_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_id: Option<String>,
    pub updated: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<u64>,
    pub mine: bool,
}

impl Artifact {
    pub fn reading(&self) -> String {
        match (self.kind, self.comment) {
            (Kind::Html, None) => reading(&self.body),
            _ => self.body.clone(),
        }
    }

    /// Whether `other` is by the same person: by account where the host gives one, else by name.
    pub fn same_author(&self, other: &Artifact) -> bool {
        self.mine == other.mine
            && match (&self.author_id, &other.author_id) {
                (Some(a), Some(b)) => a == b,
                _ => self.author == other.author,
            }
    }

    pub fn behind(&self, head: Option<&str>) -> bool {
        match (self.commit.as_deref(), head) {
            (Some(at), Some(head)) => !(head.starts_with(at) || at.starts_with(head)),
            _ => false,
        }
    }
}

pub fn short(commit: &str) -> String {
    commit.chars().take(7).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewArtifact {
    pub name: String,
    pub kind: Kind,
    pub body: String,
    pub commit: Option<String>,
}

pub fn valid_name(name: &str) -> bool {
    let ok = |c: char| c.is_alphanumeric() || is_mark(c);
    let mut chars = name.chars();
    let (Some(first), Some(last)) = (chars.next(), name.chars().last()) else { return false };
    name.chars().count() <= 231
        && (first.is_alphanumeric())
        && ok(last)
        && name.chars().all(|c| ok(c) || matches!(c, ' ' | '.' | '-' | '_'))
        && !name.chars().all(|c| c.is_ascii_digit())
}

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

pub fn named_well(name: &str) -> Result<()> {
    if !valid_name(name) {
        bail!(
            "`{name}` cannot name an artifact: letters, digits, spaces, `.`, `-` and `_`, starting with a letter or digit and not all digits"
        );
    }
    Ok(())
}

pub fn name_of(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("artifact");
    let kept: String = stem
        .chars()
        .map(|c| if c.is_alphanumeric() || is_mark(c) || matches!(c, '.' | '-' | '_') { c } else { ' ' })
        .collect();
    let kept = kept.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    if valid_name(&kept) { kept } else { "artifact".into() }
}

const INERT: [&str; 7] = ["script", "style", "noscript", "template", "iframe", "object", "title"];

pub fn reading(html: &str) -> String {
    super::markup::page_to_markdown(&without_inert(html)).trim().to_string()
}

pub fn without_inert(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while at < html.len() {
        let Some(open) = lower[at..].find('<').map(|i| at + i) else {
            out.push_str(&html[at..]);
            break;
        };
        out.push_str(&html[at..open]);
        if lower[open..].starts_with("<!--") {
            at = lower[open..].find("-->").map(|i| open + i + 3).unwrap_or(html.len());
            continue;
        }
        let name: String = lower[open + 1..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if INERT.contains(&name.as_str()) {
            at = end_of(&lower, open, &name);
            continue;
        }
        out.push('<');
        at = open + 1;
    }
    out
}

fn end_of(lower: &str, open: usize, name: &str) -> usize {
    let close = format!("</{name}");
    let mut from = open;
    while let Some(i) = lower[from..].find(&close).map(|i| from + i) {
        let after = lower[i + close.len()..].chars().next();
        if matches!(after, None | Some('>' | '/')) || after.is_some_and(char::is_whitespace) {
            return lower[i..].find('>').map(|j| i + j + 1).unwrap_or(lower.len());
        }
        from = i + close.len();
    }
    lower.len()
}

fn marker(a: &NewArtifact) -> String {
    let kind = match a.kind {
        Kind::Markdown => "artifact",
        Kind::Html => "HTML artifact",
    };
    match &a.commit {
        Some(c) => format!("_{} {kind} `{}` · {c}_", crate::brand::NAME, a.name),
        None => format!("_{} {kind} `{}`_", crate::brand::NAME, a.name),
    }
}

fn read_marker(line: &str) -> Option<(Kind, String, Option<String>)> {
    let line = line.trim().replace("\\_", "_").replace("\\`", "`");
    let inner = line.strip_prefix('_')?.strip_suffix('_')?;
    let rest = inner.strip_prefix(crate::brand::NAME)?.strip_prefix(' ')?;
    let (kind, rest) = match rest.strip_prefix("HTML artifact `") {
        Some(r) => (Kind::Html, r),
        None => (Kind::Markdown, rest.strip_prefix("artifact `")?),
    };
    let (name, rest) = rest.split_once('`')?;
    let commit = match rest {
        "" => None,
        r => {
            let c = r.strip_prefix(" · ")?;
            (!c.is_empty() && c.chars().all(|c| c.is_ascii_hexdigit())).then(|| c.to_string())?.into()
        }
    };
    valid_name(name).then(|| (kind, name.to_string(), commit))
}

/// The comment `a` is kept as. With its `page` up it says where that is and no more; the page's text
/// stands in it only where no file could go up.
pub fn comment_text(a: &NewArtifact, page: Option<&str>) -> String {
    let at = a.commit.as_deref().map(|c| format!(" · at `{}`", short(c))).unwrap_or_default();
    let head = format!("**Artifact · {}**{at}", a.name);
    let body = match a.kind {
        Kind::Markdown => a.body.trim().to_string(),
        Kind::Html => page.map_or_else(|| reading(&a.body), written_page),
    };
    match body.is_empty() {
        true => format!("{head}\n\n{}", marker(a)),
        false => format!("{head}\n\n{body}\n\n{}", marker(a)),
    }
}

/// What a comment that keeps an artifact says to a reader: all but its last line, which only names it.
pub fn without_marker(c: &Comment) -> Option<&str> {
    let (said, last) = c.body.trim_end().rsplit_once('\n')?;
    (from_comment(c).is_some() && read_marker(last).is_some()).then(|| said.trim_end())
}

/// The comments that `all`, which the change lists, are kept as.
pub fn kept_as<'a>(all: impl IntoIterator<Item = &'a Artifact>) -> HashSet<u64> {
    all.into_iter().filter_map(|a| a.comment).collect()
}

/// Whether a conversation is no more than the comment an artifact is kept as: nobody waits for an answer to
/// it, and the artifact is listed. Once somebody answers, it is a talk like any other.
pub fn announces(said: &[&Comment], kept: &HashSet<u64>) -> bool {
    let mut there = said.iter().filter(|c| !c.deleted);
    there.next().is_some_and(|one| kept.contains(&one.id)) && there.next().is_none()
}

/// `comments` without those that only keep an artifact.
pub fn talk<'a>(comments: &[&'a Comment], kept: &HashSet<u64>) -> Vec<&'a Comment> {
    let alone: Vec<u64> = super::conversations(comments)
        .iter()
        .filter(|(_, said)| announces(said, kept))
        .map(|(root, _)| *root)
        .collect();
    comments.iter().copied().filter(|c| !alone.contains(&c.id)).collect()
}

pub fn from_comment(c: &Comment) -> Option<Artifact> {
    if c.deleted || c.parent.is_some() || c.inline.is_some() || c.pending {
        return None;
    }
    let text = c.body_raw.as_deref().unwrap_or(&c.body).replace("\r\n", "\n");
    let text = text.trim_end();
    let (rest, last) = text.rsplit_once('\n')?;
    let (kind, name, commit) = read_marker(last)?;
    // The heading line, then the body.
    let body = rest.split_once('\n').map(|(_, b)| b).unwrap_or("").trim();
    let (page, body) = match kind {
        Kind::Html => match page_line(body) {
            Some((href, after)) => (Some(href), after.trim().to_string()),
            None => (None, body.to_string()),
        },
        Kind::Markdown => (None, body.to_string()),
    };
    Some(Artifact {
        name,
        kind,
        body,
        commit,
        author: c.author.clone(),
        author_id: c.author_id.clone(),
        updated: c.created_on.clone(),
        page,
        comment: Some(c.id),
        mine: c.author_is_me,
    })
}

/// The line of a comment that says where its page is. An attachment has no address to link, so it
/// is plain words, and Murdock finds the file by the name in them.
fn written_page(page: &str) -> String {
    match attached::named(page) {
        Some(name) => format!("Page: `{name}` (in Attachments)"),
        None => format!("[Open the page]({page})"),
    }
}

/// Whether `page` is an address of the web, and so not the way to a file of this computer.
pub fn on_the_web(page: &str) -> bool {
    page.starts_with("https://") || page.starts_with("http://")
}

fn page_line(body: &str) -> Option<(String, &str)> {
    let (line, after) = body.split_once('\n').unwrap_or((body, ""));
    // Bitbucket may hand the text back with its marks escaped; no name holds a backslash.
    let plain = line.trim_end().replace('\\', "");
    let name = plain.strip_prefix("Page: `").and_then(|l| l.strip_suffix("` (in Attachments)"));
    if let Some(name) = name.filter(|n| attached::is_name(n)) {
        return Some((attached::place(name), after));
    }
    let href = line.strip_prefix("[Open the page](")?.strip_suffix(')')?;
    (on_the_web(href) && !href.contains(char::is_whitespace)).then(|| (href.to_string(), after))
}

/// Those the host's comments keep. None: the host keeps artifacts itself.
pub fn in_comments(forge: &dyn Forge, comments: &[Comment]) -> Option<Vec<Artifact>> {
    (!forge.native_artifacts()).then(|| from_comments(comments))
}

pub fn from_comments(comments: &[Comment]) -> Vec<Artifact> {
    let mut out: Vec<Artifact> = Vec::new();
    for a in comments.iter().filter_map(from_comment) {
        match out.iter_mut().find(|o| o.name == a.name && o.same_author(&a)) {
            Some(o) if a.comment > o.comment => *o = a,
            Some(_) => {}
            None => out.push(a),
        }
    }
    out
}

pub fn mine_named(comments: &[Comment], name: &str) -> Vec<Artifact> {
    let mut out: Vec<Artifact> =
        comments.iter().filter_map(from_comment).filter(|a| a.mine && a.name == name).collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.comment));
    out
}

/// The artifact a publish of `name` would put a new version over, where that needs a person's yes:
/// a comment of mine, which keeps no earlier version, or on a host with artifacts of its own, one
/// that is not mine.
pub fn replaced(forge: &dyn Forge, pr: u64, name: &str) -> Result<Option<Artifact>> {
    if forge.native_artifacts() {
        return Ok(forge.artifacts(pr)?.into_iter().find(|a| a.name == name && !a.mine));
    }
    forge.invalidate_pr(pr);
    Ok(mine_named(&forge.comments(pr)?, name).into_iter().next())
}

pub fn list(forge: &dyn Forge, pr: u64, comments: Option<&[Comment]>) -> Result<Vec<Artifact>> {
    if forge.native_artifacts() {
        return forge.artifacts(pr);
    }
    Ok(match comments {
        Some(c) => from_comments(c),
        None => from_comments(&forge.comments(pr)?),
    })
}

#[derive(Debug)]
pub struct Published {
    pub artifact: Artifact,
    pub made: bool,
    pub page_refused: Option<String>,
    /// The files of earlier versions that were deleted.
    pub took_off: Vec<Kept>,
}

pub fn publish(
    forge: &dyn Forge,
    pr: u64,
    file: &Path,
    name: &str,
    commit: Option<&str>,
) -> Result<Published> {
    named_well(name)?;
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let dir = file.parent().unwrap_or(Path::new("."));
    let kind = Kind::of(file);
    pictures_are_here(&text, kind, dir)?;
    let body = match kind {
        Kind::Html => inline_pictures(&text, dir),
        Kind::Markdown => {
            let mut sent: Vec<String> = Vec::new();
            let mut went: HashMap<&str, String> = HashMap::new();
            let local = local_pictures(&text, dir);
            for (at, path) in &local {
                let written = &text[at.clone()];
                if went.contains_key(written) {
                    continue;
                }
                let href = forge.upload_picture(path).with_context(|| {
                    let before = match sent.is_empty() {
                        true => "nothing was sent".to_string(),
                        false => format!("on the host already: {}", sent.join(", ")),
                    };
                    format!("{written} did not go up, and there is no artifact; {before}. An HTML page carries its pictures inside")
                })?;
                sent.push(format!("{written} at {href}"));
                crate::artifact_files::keep(&href, path);
                went.insert(written, href);
            }
            let mut body = text.clone();
            for (at, _) in local.iter().rev() {
                scan::put_href(&mut body, at.clone(), &went[&text[at.clone()]]);
            }
            // A link to one that went up, as a thumbnail's to itself.
            for (written, href) in &went {
                body = body.replace(&format!("]({written})"), &format!("]({href})"));
            }
            body
        }
    };
    let new = NewArtifact { name: name.to_string(), kind, body, commit: commit.map(str::to_owned) };
    if forge.native_artifacts() {
        let made = !forge.artifacts(pr)?.iter().any(|a| a.name == name);
        let artifact = forge.put_artifact(pr, &new)?;
        return Ok(Published { artifact, made, page_refused: None, took_off: Vec::new() });
    }
    forge.invalidate_pr(pr);
    // Before the page goes up: one whose comments could not be read after would be left there.
    let before = forge.comments(pr)?;
    let held = mine_named(&before, name).into_iter().next();
    let (page, page_refused) = match kind {
        Kind::Markdown => (None, None),
        Kind::Html => match put_page(forge, pr, &new) {
            Ok(href) => (Some(href), None),
            Err(e) if crate::artifact_files::Refused::about_the_file(&e) => (None, Some(format!("{e:#}"))),
            Err(e) => {
                // It may be up all the same, where only the answer was lost.
                if matches!(
                    Refused::kind_of(&e),
                    artifact_files::Kind::Other | artifact_files::Kind::Unreachable
                ) {
                    let _ = take_off(forge, pr, name, &[], &[], None);
                }
                return Err(e.context("putting the page up"));
            }
        },
    };
    let text = comment_text(&new, page.as_deref());
    let reads = from_comment(&Comment { body_raw: Some(text.clone()), ..unsent(&text) })
        .is_some_and(|a| a.name == name && a.kind == kind && a.page == page);
    if !reads {
        bail!("the comment for `{name}` would not read back as that artifact; nothing was sent");
    }
    let made = held.is_none();
    let written = match held.as_ref().and_then(|a| a.comment) {
        Some(id) => forge.update_comment(pr, id, &text).or_else(|e| {
            let sure = super::ErrorKind::refused(&e);
            // With no answer the comment itself says whether it was edited.
            match (!sure).then(|| now_says(forge, pr, id, &text)).flatten() {
                Some(c) => Ok(c),
                None => Err((e, sure)),
            }
        }),
        None => post(forge, pr, &NewComment::general(text.clone()), Before::Read(&before)).map_err(|e| {
            let sure = !e.is::<super::post::Unsure>();
            (e, sure)
        }),
    };
    let comment = match written {
        Ok(c) => c,
        Err((e, not_written)) => {
            let Some(file) = page.as_deref().and_then(|p| unlinked(forge, &before, &[], p)) else {
                return Err(e);
            };
            // Only a write the host surely did not take loses its page: one it may have taken
            // names the file, and deleting it would leave a comment without its page.
            if not_written && take_off(forge, pr, name, &[], page.as_slice(), None).is_ok() {
                return Err(e);
            }
            return Err(e.context(format!(
                "the page stays in {file}; `{} artifact publish` again to settle it",
                crate::brand::CLI
            )));
        }
    };
    let old: Vec<String> = held.and_then(|h| h.page).into_iter().collect();
    let took_off = match kind == Kind::Html || !old.is_empty() {
        true => take_off(forge, pr, name, &[comment.id], &old, page.as_deref())
            .with_context(|| format!("`{name}` is on the pull request, but not all is settled"))?,
        false => Vec::new(),
    };
    let mut artifact = from_comment(&Comment { body_raw: Some(text), author_is_me: true, ..comment })
        .context("the comment written does not read back as an artifact")?;
    artifact.page = page;
    Ok(Published { artifact, made, page_refused, took_off })
}

/// Comment `id` of pull request `pr`, when it now reads as `text`.
fn now_says(forge: &dyn Forge, pr: u64, id: u64, text: &str) -> Option<Comment> {
    forge.invalidate_pr(pr);
    let wrote = NewComment::general(text);
    let all = forge.comments(pr).ok()?;
    all.into_iter().find(|c| c.id == id && crate::review::pending::is_posted(&wrote, c, forge.kind()))
}

/// A page's file that goes when its artifact does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    Attachment(String),
    Download(String),
}

impl std::fmt::Display for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Kept::Attachment(name) => write!(f, "the pull request's attachments: {name}"),
            Kept::Download(name) => write!(f, "the repository's Downloads: {name}"),
        }
    }
}

impl Kept {
    fn of(forge: &dyn Forge, page: &str) -> Option<Kept> {
        match attached::named(page) {
            Some(name) => Some(Kept::Attachment(name.to_string())),
            None => forge.download_of(page).map(Kept::Download),
        }
    }

    fn delete(&self, forge: &dyn Forge, pr: u64) -> Result<()> {
        match self {
            Kept::Attachment(name) => forge.detach_file(pr, name),
            Kept::Download(name) => forge.delete_download(name),
        }
    }
}

/// The file kept for `page`, when no artifact in `comments` other than those of comments `leaving`
/// has the same one.
fn unlinked(forge: &dyn Forge, comments: &[Comment], leaving: &[u64], page: &str) -> Option<Kept> {
    let file = Kept::of(forge, page)?;
    let shared = comments
        .iter()
        .filter(|c| !leaving.contains(&c.id))
        .filter_map(from_comment)
        // An attachment is each account's own: a teammate's of the same name is another file.
        .filter(|a| a.mine || matches!(file, Kept::Download(_)))
        .any(|a| a.page.as_deref().and_then(|p| Kept::of(forge, p)).as_ref() == Some(&file));
    (!shared).then_some(file)
}

/// The files of artifact `name` that nothing needs once the comments `leaving` are gone: those its `pages`
/// are kept in, and this account's attachments that an earlier version left, as its page was replaced or
/// its comment never came. One a comment of this account's names stays, and so does `now`, the page it has.
fn left(
    forge: &dyn Forge,
    pr: u64,
    name: &str,
    leaving: &[u64],
    pages: &[String],
    now: Option<&str>,
) -> Result<Vec<Kept>> {
    forge.invalidate_pr(pr);
    let comments = forge.comments(pr)?;
    let mut places: Vec<String> = pages.to_vec();
    let file = file_name(name);
    match forge.attached_files(pr) {
        Ok(there) => {
            if let Some(n) = now.and_then(attached::named)
                && !there.iter().any(|f| f.name.as_deref() == Some(n) && f.mine != Some(false))
            {
                bail!("its page {n} is not among this account's attachments; put it up again");
            }
            let mine = there.into_iter().filter(|f| f.mine == Some(true)).filter_map(|f| f.name);
            places.extend(mine.filter(|n| attached::is_of(n, &file)).map(|n| attached::place(&n)));
        }
        // Nothing here attaches files, so none was left.
        Err(e) if Refused::about_the_file(&e) => {}
        Err(e) => return Err(e.context("looking for its earlier pages among the attachments")),
    }
    let mut out: Vec<Kept> = Vec::new();
    for place in places.iter().filter(|p| Some(p.as_str()) != now) {
        if let Some(file) = unlinked(forge, &comments, leaving, place).filter(|f| !out.contains(f)) {
            out.push(file);
        }
    }
    Ok(out)
}

/// Deletes what `left` finds, and says what.
fn take_off(
    forge: &dyn Forge,
    pr: u64,
    name: &str,
    leaving: &[u64],
    pages: &[String],
    now: Option<&str>,
) -> Result<Vec<Kept>> {
    let files = left(forge, pr, name, leaving, pages, now)?;
    for file in &files {
        file.delete(forge, pr).with_context(|| format!("an earlier page stays in {file}"))?;
    }
    Ok(files)
}

/// The files a replace or removal of my artifacts `held`, all of one name, deletes: for the plan.
pub fn goes_with(forge: &dyn Forge, pr: u64, name: &str, held: &[Artifact]) -> Result<Vec<Kept>> {
    let leaving: Vec<u64> = held.iter().filter_map(|a| a.comment).collect();
    let pages: Vec<String> = held.iter().filter_map(|a| a.page.clone()).collect();
    if pages.is_empty() && held.iter().all(|a| a.kind == Kind::Markdown) {
        return Ok(Vec::new());
    }
    left(forge, pr, name, &leaving, &pages, None)
}

/// The file that taking `a` off deletes with it, if any.
pub fn page_kept(forge: &dyn Forge, a: &Artifact) -> Option<Kept> {
    a.page.as_deref().and_then(|p| Kept::of(forge, p))
}

fn unsent(text: &str) -> Comment {
    Comment { author_is_me: true, body: text.to_string(), ..Default::default() }
}

/// What artifact `name`'s page is called as a file.
fn file_name(name: &str) -> String {
    format!("{}.html", name.replace(' ', "-"))
}

fn put_page(forge: &dyn Forge, pr: u64, a: &NewArtifact) -> Result<String> {
    // A folder of this call's own: two publishes at once must not share, or delete, each other's.
    let dir = crate::private_dir::PrivateDir::make("artifact")?;
    let file = dir.join(file_name(&a.name));
    std::fs::write(&file, &a.body)?;
    let sent = forge.attach_file(pr, &file);
    if let Ok(href) = &sent {
        crate::artifact_files::keep(href, &file);
    }
    sent
}

/// The file of pull request `pr`'s page kept at `page`, on this machine: from the cache, else read from
/// the pull request's attachments or through its address, with the connection's artifact adapter, or
/// from the host's Downloads with the connection's token. `by` is the host's id of the account whose
/// artifact names it.
pub fn page_file(
    forge: &dyn Forge,
    conn: Option<&crate::config::Connection>,
    pr: u64,
    page: &str,
    by: Option<&str>,
) -> Result<PathBuf> {
    if !on_the_web(page) && attached::named(page).is_none() {
        bail!("its address is not one of the web's");
    }
    if let Some(file) = crate::artifact_files::cached(page) {
        return Ok(file);
    }
    let read = match attached::named(page) {
        Some(name) => {
            let scope = forge.file_scope().context("this host has no attachments to read")?;
            let scope = crate::artifact_files::Scope { pr: Some(pr), ..scope };
            let conn = conn.context("no connection to read the attachment through")?;
            Some(
                crate::artifact_files::attachment(conn, &scope, name, by)
                    .context("reading the page's attachment")?,
            )
        }
        None => {
            forge.read_download(page, super::downloads::A_PAGE).context("reading the page from Downloads")?
        }
    };
    if let Some(bytes) = read {
        let to = crate::artifact_files::cache_path(page).context("no cache folder")?;
        crate::disk::write_whole(&to, &bytes)?;
        return Ok(to);
    }
    if let Some(conn) = conn {
        crate::artifact_files::fetch_all(forge, conn, [page.to_string()]);
    }
    crate::artifact_files::cached(page)
        .context("the page did not come: the artifact adapter does not serve it, or is not set up")
}

/// What `a` says, where it is kept in a page its comment only names.
pub fn page_text(
    forge: &dyn Forge,
    conn: Option<&crate::config::Connection>,
    pr: u64,
    a: &Artifact,
) -> Result<String> {
    let page = a.page.as_deref().context("it has no page")?;
    let file = page_file(forge, conn, pr, page, a.author_id.as_deref())?;
    Ok(reading(&std::fs::read_to_string(file)?))
}

pub fn removed(forge: &dyn Forge, pr: u64, name: &str) -> Result<Vec<Artifact>> {
    if forge.native_artifacts() {
        return Ok(forge.artifacts(pr)?.into_iter().filter(|a| a.name == name).collect());
    }
    forge.invalidate_pr(pr);
    let comments = forge.comments(pr)?;
    let mine = mine_named(&comments, name);
    if mine.is_empty() {
        match from_comments(&comments).into_iter().find(|a| a.name == name) {
            Some(a) => bail!("`{name}` on #{pr} is {}'s: only its author can take it off", a.author),
            None => bail!("#{pr} has no artifact `{name}`"),
        }
    }
    Ok(mine)
}

pub fn remove(forge: &dyn Forge, pr: u64, name: &str) -> Result<usize> {
    if forge.native_artifacts() {
        return forge.delete_artifact(pr, name).map(|_| 1);
    }
    let mine = removed(forge, pr, name)?;
    let files = goes_with(forge, pr, name, &mine).with_context(|| format!("`{name}` is not removed"))?;
    let (attached, downloads): (Vec<Kept>, Vec<Kept>) =
        files.into_iter().partition(|f| matches!(f, Kept::Attachment(_)));
    // First, while the comment still names it: with the browser closed nothing is removed, and a
    // later try finds both.
    for file in attached {
        file.delete(forge, pr).with_context(|| format!("`{name}` is not removed: its page is in {file}"))?;
    }
    for a in &mine {
        forge.delete_comment(pr, a.comment.context("an artifact with no comment")?)?;
    }
    for file in downloads {
        file.delete(forge, pr)
            .with_context(|| format!("`{name}` is removed, but its page stays in {file}"))?;
    }
    Ok(mine.len())
}

fn is_local(src: &str) -> bool {
    !(src.is_empty()
        || src.starts_with('#')
        || src.starts_with("//")
        || src.contains("://")
        || src.starts_with("data:")
        || src.starts_with("mailto:"))
}

/// Refuses a text that would go up with the path of a picture on this computer, as the picture is not there.
pub fn pictures_are_here(text: &str, kind: Kind, dir: &Path) -> Result<()> {
    if kind == Kind::Html {
        return page_is_whole(&inline_pictures(text, dir));
    }
    let goes: HashSet<_> = local_pictures(text, dir).into_iter().map(|(at, _)| at).collect();
    let stay: Vec<_> = kept_in(text).into_iter().filter(|k| !goes.contains(&k.href)).collect();
    StaysHere::none(&stay)?;
    typed::typed(text, None).into_iter().filter(|t| !goes.contains(&t.href)).try_for_each(|t| {
        let quoted = typed::quoted(text, t.href.start);
        Err(match &t.file {
            None if quoted => return Ok(()),
            None => StaysHere::typed(&t).into(),
            Some(_) if quoted => StaysHere::quoted(&t).into(),
            Some(file) => {
                PictureStayed::written(t.written, takes_along(file).err().context("it stays here")?).into()
            }
        })
    })
}

/// Refuses a page that leads to a file of this computer, which is not inside it.
pub fn page_is_whole(html: &str) -> Result<()> {
    StaysHere::none(&kept_in_page(html))?;
    typed::in_page(html).first().map_or(Ok(()), |t| Err(StaysHere::in_page(t).into()))
}

/// The files that go up before a Markdown text does, as it names them.
pub fn goes_up_before(text: &str, kind: Kind, dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = match kind {
        Kind::Html => Vec::new(),
        Kind::Markdown => local_pictures(text, dir).into_iter().map(|(at, _)| text[at].to_string()).collect(),
    };
    let mut seen = HashSet::new();
    all.retain(|one| seen.insert(one.clone()));
    all
}

/// A text takes along no file but the person's own pictures and recordings, by what each holds.
fn takes_along(file: &Path) -> Result<()> {
    ensure!(typed::own(file), "{} is another user's file", file.display());
    description_media(file)
}

/// Where the text shows a picture of `dir` or leads to one that is kept here, and its file. One that it does not take
/// along stays as a missing one does.
fn local_pictures(md: &str, dir: &Path) -> Vec<(Range<usize>, PathBuf)> {
    let typed = typed::typed(md, Some(dir)).into_iter().filter(|t| !typed::quoted(md, t.href.start));
    let typed = typed.filter_map(|t| Some((t.href, t.file.filter(|f| takes_along(f).is_ok())?)));
    let kept = kept_in(md).into_iter().filter_map(|k| {
        let path = Path::new(md[k.href.clone()].trim_start_matches("file://")).to_path_buf();
        path.is_file().then_some((k.href, path))
    });
    let mut all: Vec<_> = typed.chain(kept).collect();
    all.sort_by_key(|(at, _)| at.start);
    all
}

const INLINE_MAX: u64 = 8 * 1024 * 1024;

pub fn inline_pictures(html: &str, dir: &Path) -> String {
    use base64::Engine as _;
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find("src=") {
        let (before, from) = rest.split_at(i + 4);
        out.push_str(before);
        let quote = from.chars().next().filter(|c| *c == '"' || *c == '\'');
        let Some(q) = quote else {
            rest = from;
            continue;
        };
        let Some(end) = from[1..].find(q) else {
            rest = from;
            continue;
        };
        let src = &from[1..1 + end];
        let path = typed::file_of(src, Some(dir)).unwrap_or_else(|| dir.join(src));
        let mime = crate::artifact_files::protocol::mime(src);
        let data = ((is_local(src) || src.starts_with("file://")) && mime.starts_with("image/"))
            .then(|| std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() <= INLINE_MAX))
            .flatten()
            .and_then(|_| std::fs::read(&path).ok());
        match data {
            Some(bytes) => out.push_str(&format!(
                "{q}data:{mime};base64,{}{q}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            )),
            None => out.push_str(&from[..end + 2]),
        }
        rest = &from[end + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: u64, text: &str) -> Comment {
        Comment {
            id,
            author: "me".into(),
            author_is_me: true,
            body: text.into(),
            body_raw: Some(text.into()),
            created_on: "2026-12-16T10:00:00Z".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_pages_title_is_not_read_into_its_text() {
        let got =
            reading("<html><head><title>Latency</title></head><body><h1>By endpoint</h1></body></html>");
        assert_eq!(got, "# By endpoint");
    }

    #[test]
    fn words_a_page_sets_apart_by_its_looks_are_read_apart() {
        let sums = "<div><span class=\"soft\">Slowest one in a hundred</span><b>212 ms</b><span>was 11.8 s</span></div>";
        assert_eq!(reading(sums), "Slowest one in a hundred **212 ms** was 11.8 s");
        let keys = "<div><span><i style=\"x\"></i>Raw events</span><span><i></i>Rollup</span></div>";
        assert_eq!(reading(keys), "Raw events Rollup");
        assert_eq!(reading("<p><b><i class=icon></i></b>Done</p>"), "Done");
        let blocks = "<section>One</section><section>Two</section><dl><dt>Plan</dt><dd>free</dd></dl>";
        assert_eq!(reading(blocks), "One\n\nTwo\n\nPlan\n\nfree");
        let together = "<p>x<sup>2</sup><sub>n</sub> and <code><span>fn</span><span>(</span></code></p>";
        assert_eq!(reading(together), "x2n and `fn(`");
        let pre = "<pre><span>a</span><span>b</span>\n</pre>";
        assert_eq!(reading(pre), "```\nab\n```");
        let dot = "<p>Now:<b><span class=dot></span><span>Done</span></b></p>";
        assert_eq!(reading(dot), "Now: **Done**");
        assert_eq!(reading("<p><b><i class=icon></i><span>Live</span></b></p>"), "**Live**");
    }

    #[test]
    fn a_list_item_of_blocks_keeps_its_bullet() {
        let folded = "<ul><li><details><summary>Timeout</summary>It waits</details></li><li>Two</li></ul>";
        assert_eq!(reading(folded), "- Timeout\nIt waits\n- Two");
        assert_eq!(reading("<ol><li><div></div><section><p>One</p>more</section></li></ol>"), "1. One\nmore");
    }

    #[test]
    fn a_pages_table_is_read_with_the_rows_it_has_and_not_without_any() {
        let empty = "<h2>Sizes</h2><table><tr><th>Events</th><th>Rows</th></tr></table><p>After</p>";
        assert_eq!(reading(empty), "## Sizes\n\nAfter");
        let body = "<table><thead><tr><th>Events</th></tr></thead><tbody id=rows></tbody></table>";
        assert_eq!(reading(body), "");
        // Both are HTML that leaves out end tags, as it may.
        let open = "<table><tr><th>Events<th>Rows<tr><td>1M<td>90<tr><td>41M<td>93</table>";
        assert_eq!(reading(open), "| Events | Rows |\n| --- | --- |\n| 1M | 90 |\n| 41M | 93 |");
        let one = "<table><tr><td>Plan<td>free</table>";
        assert_eq!(reading(one), "| Plan | free |\n| --- | --- |");
        let headings =
            "<table><tr><th>Requests</th><th>41M</th></tr><tr><th>Errors</th><th>12</th></tr></table>";
        assert_eq!(reading(headings), "| Requests | 41M |\n| --- | --- |\n| Errors | 12 |");
    }

    #[test]
    fn a_table_in_a_table_is_read_and_so_is_what_is_around_it() {
        let html = "<table><tr><td>Top</td></tr><tr><td>In the EU<table><tr><td>p99</td></tr></table>after</td>\
                    <td>beside</td></tr><tr><td>Last</td></tr></table>";
        assert_eq!(reading(html), "| Top |\n| --- |\n\nIn the EU\n\n| p99 |\n| --- |\n\nafter beside\nLast");
    }

    #[test]
    fn the_newest_comment_of_a_name_wins() {
        let one = |body: &str| NewArtifact {
            name: "a".into(),
            kind: Kind::Markdown,
            body: body.into(),
            commit: None,
        };
        let all = from_comments(&[
            said(3, &comment_text(&one("new"), None)),
            said(1, &comment_text(&one("old"), None)),
        ]);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].body, "new");
    }

    #[test]
    fn two_authors_keep_two_artifacts_of_one_name() {
        let one = NewArtifact { name: "a".into(), kind: Kind::Markdown, body: "x".into(), commit: None };
        let theirs =
            Comment { author: "carla".into(), author_is_me: false, ..said(2, &comment_text(&one, None)) };
        let comments = [said(1, &comment_text(&one, None)), theirs];
        assert_eq!(from_comments(&comments).len(), 2);
        let mine = mine_named(&comments, "a");
        assert_eq!(mine.iter().map(|a| a.comment).collect::<Vec<_>>(), [Some(1)]);
    }

    #[test]
    fn two_teammates_of_one_name_keep_two_artifacts() {
        let one = NewArtifact { name: "a".into(), kind: Kind::Markdown, body: "x".into(), commit: None };
        let by = |id: u64, account: &str| Comment {
            author: "Sam".into(),
            author_id: Some(account.into()),
            author_is_me: false,
            ..said(id, &comment_text(&one, None))
        };
        assert_eq!(from_comments(&[by(1, "{a}"), by(2, "{b}")]).len(), 2);
        assert_eq!(from_comments(&[by(1, "{a}"), by(2, "{a}")]).len(), 1);
    }

    #[test]
    fn a_page_link_is_only_a_web_address() {
        let a = NewArtifact { name: "p".into(), kind: Kind::Html, body: "<p>hi</p>".into(), commit: None };
        for bad in ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x"] {
            let got = from_comment(&said(1, &comment_text(&a, Some(bad)))).unwrap();
            assert_eq!(got.page, None, "{bad}");
        }
        let got = from_comment(&said(1, &comment_text(&a, Some("http://gitlab.local/p.html")))).unwrap();
        assert_eq!(got.page.as_deref(), Some("http://gitlab.local/p.html"));
    }

    #[test]
    fn a_short_commit_is_cut_at_a_character() {
        assert_eq!(short("é1234567890"), "é123456");
        assert_eq!(short("ab"), "ab");
    }

    #[test]
    fn names_follow_githubs_rule() {
        for ok in ["Perf report", "a", "v1.2-final_x", "Résumé"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", " a", "a ", "-a", "a-", "12", "a`b", "a/b", &"x".repeat(232)] {
            assert!(!valid_name(bad), "{bad}");
        }
        assert_eq!(name_of(Path::new("/x/perf report!.html")), "perf report");
        assert_eq!(name_of(Path::new("/x/123.md")), "artifact");
    }

    #[test]
    fn pictures_beside_a_page_go_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.png"), [137, 80, 78, 71]).unwrap();
        let html = r#"<img src="a.png"><img src="https://x.test/b.png"><img src='gone.png'>"#;
        let out = inline_pictures(html, dir.path());
        assert!(out.starts_with(r#"<img src="data:image/png;base64,iVBORw==">"#), "{out}");
        assert!(out.contains(r#"src="https://x.test/b.png""#) && out.contains("src='gone.png'"));
    }

    #[test]
    fn behind_compares_full_and_short_commits() {
        let a = Artifact {
            author_id: None,
            name: "a".into(),
            kind: Kind::Markdown,
            body: String::new(),
            commit: Some("abc1234".into()),
            author: "me".into(),
            updated: String::new(),
            page: None,
            comment: None,
            mine: true,
        };
        assert!(!a.behind(Some("abc1234ffff")));
        assert!(a.behind(Some("def")));
        assert!(!a.behind(None));
    }
}
