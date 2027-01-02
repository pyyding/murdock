use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::attachments::{FileKind, StaysHere, Store, kept_in};
use super::typed;
use crate::forge::Forge;
use crate::git::Git;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptFile {
    pub file: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    pub added: String,
    pub describe: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uploaded: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
}

impl KeptFile {
    pub fn queued(&self) -> bool {
        self.describe && self.pr.is_none()
    }
}

/// The folder has an older name, and stays: the lists that are in it are read where they are.
fn lists_dir(git: &Git) -> Result<PathBuf> {
    Ok(crate::brand::repo_dir(git.git_common_dir()).join("assets"))
}

fn as_file_name(branch: &str) -> String {
    murdock_http::urlencode(branch).replace('~', "%7E")
}

/// Where `branch`'s list is kept, which a rename of the branch carries (`stack::rename`).
pub fn list_file(git: &Git, branch: &str) -> Result<PathBuf> {
    Ok(lists_dir(git)?.join(format!("{}.json", as_file_name(branch))))
}

pub fn list(git: &Git, branch: &str) -> Result<Vec<KeptFile>> {
    let path = list_file(git, branch)?;
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn save(git: &Git, branch: &str, artifacts: &[KeptFile]) -> Result<()> {
    crate::disk::write_whole(&list_file(git, branch)?, &serde_json::to_vec_pretty(artifacts)?)
}

fn edit<T>(git: &Git, branch: &str, edit: impl FnOnce(&mut Vec<KeptFile>) -> Result<T>) -> Result<T> {
    let path = list_file(git, branch)?;
    let _lock = crate::disk::lock_beside(&path)?;
    let mut all = list(git, branch)?;
    let out = edit(&mut all)?;
    save(git, branch, &all)?;
    Ok(out)
}

fn queued<'a>(
    all: &'a mut [KeptFile],
    artifact: &KeptFile,
    uploaded: Option<&str>,
) -> Option<&'a mut KeptFile> {
    all.iter_mut().find(|a| {
        (&a.file, &a.added, &a.name) == (&artifact.file, &artifact.added, &artifact.name)
            && a.queued()
            && a.uploaded.as_deref() == uploaded
    })
}

pub fn path(git: &Git, artifact: &KeptFile) -> Result<PathBuf> {
    Store::new(git.git_common_dir())
        .path(&artifact.file)
        .context("the artifact's file is gone from the store")
}

pub fn add(git: &Git, branch: &str, src: &Path, caption: Option<&str>, describe: bool) -> Result<KeptFile> {
    if describe {
        only_pictures(src)?;
    }
    let store = Store::new(git.git_common_dir());
    let from_store = src.starts_with(store.dir());
    let artifact = KeptFile {
        file: store.ingest(src)?,
        name: src.file_name().and_then(|n| n.to_str()).unwrap_or("picture").to_string(),
        caption: caption.map(str::to_owned).filter(|c| !c.is_empty()),
        added: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        describe,
        uploaded: None,
        pr: None,
        head: git.rev_parse(branch).ok(),
    };
    edit(git, branch, |all| {
        if from_store && let Some(kept) = all.iter_mut().find(|a| a.file == artifact.file) {
            if describe {
                kept.describe = true;
                kept.uploaded = None;
                kept.pr = None;
            }
            if kept.caption.is_none() {
                kept.caption = artifact.caption;
            }
            return Ok(kept.clone());
        }
        all.push(artifact.clone());
        Ok(artifact)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    Current,
    Commits(usize),
    Rewritten,
    Unknown,
}

impl Since {
    pub fn warning(self) -> Option<String> {
        match self {
            Since::Current | Since::Unknown => None,
            Since::Commits(1) => Some("possibly out of date · 1 commit since".into()),
            Since::Commits(n) => Some(format!("possibly out of date · {n} commits since")),
            Since::Rewritten => Some("possibly out of date · the branch was rewritten since".into()),
        }
    }
}

pub fn since(git: &Git, branch: &str, artifact: &KeptFile) -> Since {
    let Some(head) = artifact.head.as_deref() else { return Since::Unknown };
    if !git.is_ancestor(head, branch) {
        return Since::Rewritten;
    }
    match git.commits_between(head, branch) {
        Ok(c) if c.is_empty() => Since::Current,
        Ok(c) => Since::Commits(c.len()),
        Err(_) => Since::Unknown,
    }
}

#[derive(Debug, Default)]
pub struct Published {
    pub sent: Vec<String>,
    pub waiting: Option<String>,
    /// They are in the description that goes out with the push (`words`).
    pub held: bool,
}

pub fn publish(git: &Git, forge: &dyn Forge, branch: &str, pr: u64) -> Result<Published> {
    let mut all = list(git, branch)?;
    let mut out = Published::default();
    let wait: Vec<KeptFile> = all.iter().filter(|a| a.queued()).cloned().collect();
    if wait.is_empty() {
        return Ok(out);
    }
    // One whose stored file is gone holds up no other.
    let mut told = Vec::new();
    let lines = || {
        for artifact in &wait {
            match local_line(git, artifact) {
                Ok(line) => told.push((artifact, line)),
                Err(e) => match &artifact.uploaded {
                    Some(href) => told.push((artifact, sent_line(git, forge, artifact, href))),
                    None => out.waiting = Some(format!("{e:#}")),
                },
            }
        }
        told.iter().map(|(_, line)| line.clone()).collect()
    };
    if super::words::add_lines(git, forge, pr, lines)? {
        // Sent and noted as the description's own once that goes.
        edit(git, branch, |now| {
            for (artifact, _) in &told {
                if let Some(a) = queued(now, artifact, artifact.uploaded.as_deref()) {
                    a.describe = false;
                }
            }
            Ok(())
        })?;
        out.held = !told.is_empty();
        return Ok(out);
    }
    if let Err(e) = super::words::allowed(forge, &forge.get_pr(pr)?, "description") {
        out.waiting = Some(format!("{e:#}"));
        return Ok(out);
    }
    for artifact in &mut all {
        if !artifact.queued() || artifact.uploaded.is_some() {
            continue;
        }
        match sent_once(git, &artifact.file, || {
            upload_named(forge, &path(git, artifact)?, &artifact.name, "artifact")
        }) {
            Ok((href, _)) => {
                artifact.uploaded = Some(href.clone());
                edit(git, branch, |now| {
                    if let Some(a) = queued(now, artifact, None) {
                        a.uploaded = Some(href);
                    }
                    Ok(())
                })?;
            }
            Err(e) => {
                out.waiting = Some(format!("{e:#}"));
                break;
            }
        }
    }
    let ready: Vec<usize> =
        (0..all.len()).filter(|&i| all[i].queued() && all[i].uploaded.is_some()).collect();
    if ready.is_empty() {
        return Ok(out);
    }
    let current = forge.get_pr(pr)?;
    let text = current.description_raw.as_deref().unwrap_or(&current.description).trim_end().to_string();
    let mut lines = Vec::new();
    for &i in &ready {
        let href = all[i].uploaded.clone().unwrap_or_default();
        if !text.contains(&href) {
            lines.push(sent_line(git, forge, &all[i], &href));
            out.sent.push(href);
        }
    }
    if !lines.is_empty() {
        let added = lines.join("\n\n");
        let text = if text.is_empty() { added } else { format!("{text}\n\n{added}") };
        forge.update_pr_text(pr, None, Some(&text))?;
    }
    edit(git, branch, |now| {
        for &i in &ready {
            if let Some(a) = queued(now, &all[i], all[i].uploaded.as_deref()) {
                a.pr = Some(pr);
            }
        }
        Ok(())
    })?;
    Ok(out)
}

pub fn local_href(git: &Git, artifact: &KeptFile) -> Result<String> {
    Ok(format!("file://{}", path(git, artifact)?.display()))
}

pub fn attach_local(
    git: &Git,
    branch: &str,
    src: &Path,
    caption: Option<&str>,
) -> Result<(KeptFile, String)> {
    description_media(src)?;
    let artifact = add(git, branch, src, caption, false)?;
    let line = local_line(git, &artifact)?;
    Ok((artifact, line))
}

/// What shows it in a description, from where it was sent to.
fn sent_line(git: &Git, forge: &dyn Forge, artifact: &KeptFile, href: &str) -> String {
    // The kind is the name's; a stored file gone only loses the picture's width.
    let file = path(git, artifact).unwrap_or_else(|_| PathBuf::from(&artifact.name));
    let caption = artifact.caption.as_deref().unwrap_or("");
    crate::artifact_files::description_line(forge.kind(), &file, href, caption, caption)
}

/// What shows it in a description that is still here.
fn local_line(git: &Git, artifact: &KeptFile) -> Result<String> {
    let (href, file) = (local_href(git, artifact)?, path(git, artifact)?);
    let caption = artifact.caption.as_deref().unwrap_or("");
    let kind = crate::forge::ProviderKind::Local;
    Ok(crate::artifact_files::description_line(kind, &file, &href, caption, caption))
}

/// A description takes pictures and recordings, by what the file holds and not by its name
/// alone; a comment, pictures alone (`only_pictures`).
pub fn description_media(src: &Path) -> Result<()> {
    let named = FileKind::of(&src.to_string_lossy());
    let held = FileKind::sniffed(src);
    match (named, held) {
        (Some(FileKind::Image), Some(FileKind::Image)) | (Some(FileKind::Video), Some(FileKind::Video)) => {
            Ok(())
        }
        (Some(m @ (FileKind::Image | FileKind::Video)), _) => {
            anyhow::bail!("{} is named a {} and holds none", src.display(), m.label())
        }
        (other, _) => anyhow::bail!(
            "only a picture or a recording can be shown in a text; {} is a {}",
            src.display(),
            other.unwrap_or(FileKind::File).label()
        ),
    }
}

pub fn attach_to_local(
    git: &crate::git::journal::Recording,
    branch: &str,
    parent: &str,
    lines: &[String],
) -> Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let store = crate::stack::Store::load(git)?;
    let text = match store.branches.get(branch).and_then(|t| t.description.clone()) {
        Some(d) => d,
        None => crate::stack::pr_text(git, &store, branch, Some(parent))?.0.body,
    };
    let added = lines.join("\n\n");
    let text = match text.trim_end() {
        "" => added,
        t => format!("{t}\n\n{added}"),
    };
    crate::stack::set_pr_text(git, branch, parent, crate::stack::PrField::Description, &text)?;
    Ok(())
}

/// What a description may name media by, and against what.
#[derive(Debug, Clone, Copy)]
pub struct Takes<'a> {
    /// Where a relative path is read from.
    pub cwd: &'a Path,
    /// The description as it stands: an address already in it is left as it is.
    pub before: Option<&'a str>,
}

/// One address a description gives, found new and to be taken in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    Kept(usize),
    File(String),
    Stored(String),
}

/// The addresses of `text` to take in, by the range of each: an artifact number, a file, or a
/// `file://` address. A web address, a page anchor, GitLab's `/uploads/…`, a quote's path of no file
/// here and any address `before` already holds are left alone.
pub fn named(text: &str, before: Option<&str>, cwd: &Path) -> Vec<(std::ops::Range<usize>, String, Named)> {
    use crate::artifact_files::scan::{scan, written};
    let kept: std::collections::HashSet<&str> =
        before.map(|b| written(b).into_iter().map(|at| &b[at]).collect()).unwrap_or_default();
    let mut out = Vec::new();
    for s in scan(text) {
        let target = s.target(text);
        if kept.contains(target) {
            continue;
        }
        let named = if let Some(n) = target.strip_prefix("artifact:") {
            Named::Kept(n.parse().unwrap_or(0))
        } else if let Some(path) = target.strip_prefix("file://") {
            Named::Stored(path.to_string())
        } else if target.contains("://")
            || target.starts_with(['#', '?'])
            || target.starts_with("data:")
            || target.starts_with("mailto:")
            || target.starts_with("/uploads/")
            || typed::elsewhere(text, s.href.start, typed::file_of(target, Some(cwd)).as_deref())
        {
            continue;
        } else {
            Named::File(target.to_string())
        };
        out.push((s.href.clone(), s.alt(text).to_string(), named));
    }
    // What no host draws as it is written, and would show with the path.
    for t in typed::typed(text, Some(cwd)) {
        let stays = kept.contains(t.written) || typed::elsewhere(text, t.href.start, t.file.as_deref());
        if !stays && !out.iter().any(|(at, ..)| *at == t.href) {
            let path = t.written.strip_prefix("file://").unwrap_or(t.written);
            out.push((t.href, String::new(), Named::File(path.to_string())));
        }
    }
    out.sort_by_key(|(at, ..)| at.start);
    out
}

/// Files every picture and recording `text` names by path or `artifact:N` as an artifact of `branch`
/// and points its address at the stored file, where it stands; every other byte stays. All are
/// found and checked before any is filed: a name that is no picture or recording, a path outside
/// the checkout, the temporary folder and `/tmp`, a temporary file another user owns, or a private
/// review's picture refuses the whole text. The stored files go up to the host with the rest
/// (`send_local`), now or at push.
pub fn take_in(git: &Git, branch: &str, text: &str, takes: &Takes) -> Result<String> {
    let names = named(text, takes.before, takes.cwd);
    if names.is_empty() {
        return Ok(text.to_string());
    }
    let store = Store::new(git.git_common_dir());
    let snapshot = list(git, branch)?;
    enum Found {
        Have(KeptFile),
        File(PathBuf),
    }
    let here = store.shown(text);
    let mut found = Vec::new();
    for (at, _, name) in &names {
        found.push(match name {
            Named::Kept(n) => {
                let a = n.checked_sub(1).and_then(|i| snapshot.get(i)).with_context(|| {
                    format!(
                        "the description names artifact:{}, and {branch} has artifacts 1 to {} (`artifact list`)",
                        if *n == 0 { "?".to_string() } else { n.to_string() },
                        snapshot.len()
                    )
                })?;
                description_media(&path(git, a)?)?;
                Found::Have(a.clone())
            }
            Named::Stored(p) => {
                let file = here.iter().find(|(r, _)| r == at).map_or(Path::new(p), |(_, file)| file);
                anyhow::ensure!(
                    store.holds_top(file),
                    "the description names file://{p}, which is no branch's artifact in the store; \
                     name the file by its path instead"
                );
                Found::File(file.to_path_buf())
            }
            Named::File(f) => {
                let cwd = Some(takes.cwd);
                let path = typed::file_of(f, cwd).or_else(|| typed::full(f, cwd));
                let path = path.context("there is no home folder")?;
                let real = path.canonicalize().with_context(|| {
                    format!("the description names {f} as a picture or recording, and there is no such file")
                })?;
                anyhow::ensure!(real.is_file(), "the description names {f}, which is no file");
                if let Some(why) = typed::stays_for(&real, Some(git.root())) {
                    anyhow::bail!("the description names {f}, which {why}");
                }
                description_media(&real)?;
                Found::File(real)
            }
        });
    }
    let mut known = snapshot;
    let mut hrefs = Vec::new();
    for ((_, alt, _), f) in names.iter().zip(found) {
        let artifact = match f {
            Found::Have(a) => a,
            Found::File(p) => {
                let stored = store.ingest(&p)?;
                match known.iter().find(|a| a.file == stored) {
                    Some(a) => a.clone(),
                    None => {
                        let caption = Some(alt.as_str()).filter(|a| !a.trim().is_empty());
                        let a = add(git, branch, &p, caption, false)?;
                        known.push(a.clone());
                        a
                    }
                }
            }
        };
        let caption = artifact.caption.clone().filter(|_| matches!(names[hrefs.len()].2, Named::Kept(_)));
        hrefs.push((local_href(git, &artifact)?, caption));
    }
    let mut out = text.to_string();
    for ((range, _, _), (href, caption)) in names.iter().zip(hrefs).rev() {
        crate::artifact_files::scan::put_href(&mut out, range.clone(), &href);
        // `artifact:N` written with no caption takes the artifact's own, in a local PR's form; it moves
        // to the host's on the way up.
        let Some(caption) = caption else { continue };
        let shown = crate::artifact_files::scan::scan(&out).into_iter().find(|s| s.href.start == range.start);
        if let Some(s) = shown.filter(|s| crate::artifact_files::caption::find(&out, s).is_none()) {
            out = crate::artifact_files::caption::set(
                &out,
                &s,
                crate::artifact_files::caption::Style::Attr,
                &crate::artifact_files::caption::words(&caption),
            );
        }
    }
    Ok(out)
}

/// Each stored file `text` shows that is an artifact of `branch`, with the range of its address.
pub fn local_media(git: &Git, branch: &str, text: &str) -> Result<Vec<(std::ops::Range<usize>, PathBuf)>> {
    let mine: std::collections::HashSet<String> = list(git, branch)?.into_iter().map(|a| a.file).collect();
    Ok(Store::new(git.git_common_dir())
        .shown_top(text)
        .into_iter()
        .filter(|(_, p)| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| mine.contains(n)))
        .collect())
}

/// The first address of `text` that leads into the store and is no artifact of `branch`: another
/// branch's file, or a private review's picture. Such a text is not sent.
pub fn foreign_media(git: &Git, branch: &str, text: &str) -> Result<Option<PathBuf>> {
    let store = Store::new(git.git_common_dir());
    let mine: Vec<PathBuf> = local_media(git, branch, text)?.into_iter().map(|(_, p)| p).collect();
    Ok(store.addressed(text).into_iter().find(|p| !mine.contains(p)))
}

/// The path it was written by, where it was, and why.
#[derive(Debug)]
pub struct PictureStayed(Option<String>, anyhow::Error);

impl PictureStayed {
    pub fn written(path: &str, why: anyhow::Error) -> Self {
        Self(Some(path.to_string()), why)
    }
}

/// What to say of a text that was not sent for a picture on this computer, where that is why and its path is known.
pub fn stayed_for(e: &anyhow::Error) -> Option<String> {
    let path = e.downcast_ref::<PictureStayed>().and_then(|p| p.0.as_ref());
    let said = path.map(|path| format!("{path} could not be uploaded. The text was not sent"));
    let said = said.or_else(|| e.downcast_ref::<StaysHere>().map(ToString::to_string))?;
    Some(format!("{}.", crate::notice::capitalised(&said)))
}

impl std::fmt::Display for PictureStayed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(path) => write!(f, "{path} could not be uploaded, so the text was not sent"),
            None => f.write_str("the picture could not be uploaded"),
        }
    }
}

impl std::error::Error for PictureStayed {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.1.as_ref())
    }
}

/// One stored file a text sent up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFile {
    /// Its name in the store.
    pub stored: String,
    /// The name it was added under.
    pub name: String,
    pub url: String,
    /// Uploaded by this call, rather than found sent before.
    pub new: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub text: String,
    pub files: Vec<SentFile>,
}

/// What stopped `send_local` part way: what it sent before is on the host for good.
#[derive(Debug)]
pub struct SentPart {
    pub sent: Vec<SentFile>,
}

impl std::fmt::Display for SentPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.sent.iter().filter(|s| s.new).map(|s| s.name.as_str()).collect();
        match names.as_slice() {
            [] => f.write_str("nothing was sent"),
            n => write!(f, "sent before it stopped, and on the host now: {}", n.join(", ")),
        }
    }
}

impl std::error::Error for SentPart {}

/// `text` with every artifact of `branch` it shows sent up through the connection's artifact storage and its
/// address swapped for the host's, each where it stands; `on_sent` hears of each as it goes, as an
/// upload cannot be taken back. A file sent before is not sent again. An address into the store
/// that is no artifact of `branch` refuses the text before anything is sent; a file that fails stops
/// the rest, the text is not returned, and the error says what went up before it.
pub fn send_local(
    git: &Git,
    forge: &dyn Forge,
    branch: &str,
    text: &str,
    on_sent: &mut dyn FnMut(&SentFile),
) -> Result<Sent> {
    if let Some(p) = foreign_media(git, branch, text)? {
        anyhow::bail!(
            "the description shows {}, which is no artifact of {branch}; nothing was sent",
            p.display()
        );
    }
    let shown = local_media(git, branch, text)?;
    let mut files: Vec<SentFile> = Vec::new();
    for (_, file) in &shown {
        let stored = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        if files.iter().any(|f| f.stored == stored) {
            continue;
        }
        let name = list_all_names(git, &stored).unwrap_or_else(|| stored.clone());
        let upload = || Ok(upload_named(forge, file, &name, "picture").map_err(|e| PictureStayed(None, e))?);
        let (url, new) = match sent_once(git, &stored, upload) {
            Err(e) if e.is::<PictureStayed>() => return Err(e.context(SentPart { sent: files })),
            sent => sent?,
        };
        let file = SentFile { stored, name, url, new };
        on_sent(&file);
        files.push(file);
    }
    let mut out = text.to_string();
    for (range, file) in shown.iter().rev() {
        let stored = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if let Some(f) = files.iter().find(|f| f.stored == stored) {
            crate::artifact_files::scan::put_href(&mut out, range.clone(), &f.url);
        }
    }
    Ok(Sent { text: out, files })
}

/// A review comment's pictures, pasted into it and kept in the store or a private review's folder,
/// sent up and their addresses swapped for the host's; one that is not here any more stops it ([`StaysHere`]). A
/// description takes `send_local`. `written`: the path of each that was written by one, by its name in the store.
pub fn send_comment_pictures(
    git: &Git,
    forge: &dyn Forge,
    text: &str,
    written: &std::collections::HashMap<String, String>,
) -> Result<String> {
    let store = Store::new(git.git_common_dir());
    if let Some(gone) = kept_in(text).iter().find(|k| store.here(k).is_none()) {
        return Err(StaysHere::of(gone).into());
    }
    let shown = store.shown(text);
    let mut urls: Vec<(String, String)> = Vec::new();
    for (_, file) in &shown {
        let stored = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        if urls.iter().any(|(s, _)| *s == stored) {
            continue;
        }
        let path = written.get(&stored);
        let own = || Path::new(path?).file_name().and_then(|n| n.to_str()).map(str::to_owned);
        let name = own().or_else(|| list_all_names(git, &stored)).unwrap_or_else(|| stored.clone());
        let stayed = |e| PictureStayed(path.cloned(), e);
        let upload = || Ok(upload_named(forge, file, &name, "picture").map_err(stayed)?);
        let (url, new) = sent_once(git, &stored, upload)?;
        if !new && crate::artifact_files::cached(&url).is_none() {
            crate::artifact_files::keep(&url, file);
        }
        urls.push((stored, url));
    }
    let mut out = text.to_string();
    for (range, file) in shown.iter().rev() {
        let stored = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if let Some((_, url)) = urls.iter().find(|(s, _)| s == stored) {
            crate::artifact_files::scan::put_href(&mut out, range.clone(), url);
        }
    }
    Ok(out)
}

/// Notes on `branch`'s artifacts that what `sent` holds is in the description of `pr`, so it is
/// neither sent again nor called unused.
pub fn record_sent(git: &Git, branch: &str, pr: u64, sent: &[SentFile]) -> Result<()> {
    if sent.is_empty() {
        return Ok(());
    }
    edit(git, branch, |all| {
        for a in all.iter_mut() {
            if let Some(f) = sent.iter().find(|f| f.stored == a.file) {
                a.uploaded = Some(f.url.clone());
                a.pr = Some(pr);
            }
        }
        Ok(())
    })
}

/// Why a description cannot go to this host, before anything is sent: it shows a stored file that
/// is no artifact of `branch` or is not here any more, or files the host takes none of from here.
pub fn media_refused(git: &Git, forge: &dyn Forge, branch: &str, text: &str) -> Result<Option<String>> {
    if let Some(p) = foreign_media(git, branch, text)? {
        return Ok(Some(format!("the description shows {}, which is no artifact of {branch}", p.display())));
    }
    let store = Store::new(git.git_common_dir());
    if let Some(gone) = kept_in(text).iter().find(|k| store.here(k).is_none()) {
        return Ok(Some(StaysHere::of(gone).to_string()));
    }
    let shown = local_media(git, branch, text)?;
    if !shown.is_empty() {
        forge.ask_where_files_go();
    }
    let goes = forge.files_go();
    let why = goes.why_not().filter(|_| !shown.is_empty());
    let name = |p: &PathBuf| {
        let stored = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        list_all_names(git, &stored).unwrap_or(stored)
    };
    let names: std::collections::BTreeSet<String> = shown.iter().map(|(_, p)| name(p)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok(why.map(|why| {
        format!(
            "the description shows {}, which cannot go up. {why} (Settings, under Artifacts, sets a place up)",
            crate::text::and(&names)
        )
    }))
}

/// The one way a description reaches a host pull request: the media it names taken in
/// (`take_in`), all checked, then sent (`send_local`, `on_sent` hearing of each), then `write`
/// given the text, and only once it is written are the files noted as in `pr`'s description.
#[allow(clippy::too_many_arguments)]
pub fn put_description(
    git: &Git,
    forge: &dyn Forge,
    branch: &str,
    pr: u64,
    takes: &Takes,
    text: &str,
    on_sent: &mut dyn FnMut(&SentFile),
    write: impl FnOnce(&str) -> Result<()>,
) -> Result<Sent> {
    let taken = take_in(git, branch, text, takes)?;
    let taken = crate::artifact_files::caption::restyle(
        &taken,
        crate::artifact_files::caption::Style::of(forge.kind()),
    );
    if let Some(why) = media_refused(git, forge, branch, &taken)? {
        anyhow::bail!("{why}; nothing was written");
    }
    let sent = send_local(git, forge, branch, &taken, on_sent)?;
    write(&sent.text)?;
    record_sent(git, branch, pr, &sent.files)?;
    Ok(sent)
}

fn upload_named(forge: &dyn Forge, file: &Path, name: &str, what: &str) -> Result<String> {
    let dir = crate::private_dir::PrivateDir::make(what)?;
    let named = dir.join(name);
    std::fs::copy(file, &named).with_context(|| format!("reading {}", file.display()))?;
    let sent = forge.upload_picture(&named)?;
    crate::artifact_files::keep(&sent, &named);
    Ok(sent)
}

/// Where the stored file went before, or where `upload` puts it now, which is remembered. And whether it went now.
fn sent_once(git: &Git, stored: &str, upload: impl FnOnce() -> Result<String>) -> Result<(String, bool)> {
    if let Some(url) = sent_pictures(git)?.remove(stored) {
        return Ok((url, false));
    }
    let url = upload()?;
    keep_sent(git, stored.to_string(), &url)?;
    Ok((url, true))
}

type SentPictures = std::collections::BTreeMap<String, String>;

fn sent_file(git: &Git) -> Result<PathBuf> {
    Ok(Store::new(git.git_common_dir()).dir().join("sent.json"))
}

fn sent_pictures(git: &Git) -> Result<SentPictures> {
    Ok(crate::disk::read_kept(&sent_file(git)?))
}

/// Remembers where a file went, so it is sent once. An address with a `?` may be signed and stop
/// working, so that file is sent again.
fn keep_sent(git: &Git, stored: String, at: &str) -> Result<()> {
    if at.contains('?') {
        return Ok(());
    }
    let path = sent_file(git)?;
    let _lock = crate::disk::lock_beside(&path)?;
    let mut all = sent_pictures(git)?;
    all.insert(stored, at.into());
    crate::disk::write_whole(&path, &serde_json::to_vec_pretty(&all)?)
}

pub fn stage_picture(store: &Store, src: &Path) -> Result<String> {
    only_pictures(src)?;
    stage(store, src)
}

/// A picture or a recording, kept in `store`. Its address.
pub fn stage(store: &Store, src: &Path) -> Result<String> {
    let stored = store.ingest(src)?;
    Ok(format!("file://{}", store.dir().join(stored).display()))
}

fn list_all_names(git: &Git, stored: &str) -> Option<String> {
    let dir = lists_dir(git).ok()?;
    for path in std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let read = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Vec<KeptFile>>(&b).ok());
        let Some(all) = read else { continue };
        if let Some(a) = all.iter().find(|a| a.file == stored) {
            return Some(a.name.clone());
        }
    }
    None
}

fn only_pictures(src: &Path) -> Result<()> {
    match FileKind::of(&src.to_string_lossy()) {
        Some(FileKind::Image) => Ok(()),
        other => anyhow::bail!(
            "only a picture can go in a description or a comment; {} is a {}",
            src.display(),
            other.unwrap_or(FileKind::File).label()
        ),
    }
}

pub fn remove(git: &Git, branch: &str, which: &str) -> Result<KeptFile> {
    edit(git, branch, |all| {
        let at = match which.parse::<usize>() {
            Ok(n) if (1..=all.len()).contains(&n) => n - 1,
            Ok(n) => anyhow::bail!(
                "{branch} has {} artifact{}; there is no {n}",
                all.len(),
                crate::text::plural(all.len())
            ),
            Err(_) => {
                let hits: Vec<usize> =
                    (0..all.len()).filter(|&i| all[i].file == which || all[i].name == which).collect();
                match hits.as_slice() {
                    [i] => *i,
                    [] => anyhow::bail!("{branch} has no artifact `{which}`"),
                    _ => {
                        anyhow::bail!("`{which}` names {} artifacts of {branch}; give its number", hits.len())
                    }
                }
            }
        };
        Ok(all.remove(at))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Use {
    Description(u64),
    LocalDescription,
    Queued,
}

impl Use {
    pub fn says(&self) -> String {
        match self {
            Use::Description(n) => format!("in #{n}'s description"),
            Use::LocalDescription => "in the description".into(),
            Use::Queued => "queued for the description".into(),
        }
    }
}

pub fn uses(git: &Git, artifact: &KeptFile, description: Option<&str>) -> Vec<Use> {
    let mut out = vec![];
    match artifact.pr {
        Some(n) => out.push(Use::Description(n)),
        None if artifact.describe => out.push(Use::Queued),
        None => {}
    }
    if let (Some(text), Ok(href)) = (description, local_href(git, artifact))
        && text.contains(&href)
    {
        out.push(Use::LocalDescription);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Named, named};

    #[test]
    fn only_new_names_are_taken_in() {
        let text = "Intro ![a](shot.png) and ![b](https://x.io/b.png).\n\n![run](<out/a run.mp4> \"Run\")\n\n![c](artifact:2)\n\n`![d](code.png)`\n\n```\n![e](fenced.png)\n```\n\n![f](notes.txt)\n![g](file:///s/h.png)\n![h](/uploads/abc/x.png)\n![i](docs/kept.png)";
        let before = "Old.\n\n![i](docs/kept.png)";
        let names: Vec<(&str, Named)> = named(text, Some(before), std::path::Path::new("/none"))
            .into_iter()
            .map(|(r, _, n)| (&text[r], n))
            .collect();
        assert_eq!(
            names,
            [
                ("shot.png", Named::File("shot.png".into())),
                ("out/a run.mp4", Named::File("out/a run.mp4".into())),
                ("artifact:2", Named::Kept(2)),
                ("notes.txt", Named::File("notes.txt".into())),
                ("file:///s/h.png", Named::Stored("/s/h.png".into())),
            ]
        );
    }
}
