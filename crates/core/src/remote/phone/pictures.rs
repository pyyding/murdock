use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::read::{FILE_LINES, Reading};
use super::wire::{
    Done, KeptFileAnswer, KeptFileKind, KeptFileRequest, KeptFileRow, PictureRow, ShownView, Side,
};
use super::{artifact, no, text};
use crate::artifact_files;
use crate::diagram::kept;
use crate::diagram::picture::Ground;
use crate::forge::{PrState, charts};
use crate::git::journal::{self, By, Recording};
use crate::highlight;
use crate::review::attachments::{FileKind, Store};
use crate::review::drawn::{self, Drawn};
use crate::review::kept_files;
use crate::session::Session;

struct Shown {
    key: String,
    named: String,
    file: PathBuf,
    /// Of a chart: its key and its file for a dark screen.
    dark: Option<(String, PathBuf)>,
}

impl Shown {
    fn new(named: String, file: PathBuf) -> Self {
        Self { key: key_of(&named), named, file, dark: None }
    }

    fn chart(source: &str) -> Option<Self> {
        let address = kept::address(source);
        let on = |ground| kept::at(&address, kept::Place::Phone, ground);
        // The phone knows a chart by its text, as it stands in what it draws.
        let light = Self::new(format!("{MERMAID}{source}"), on(Ground::Light)?);
        let dark = on(Ground::Dark).map(|file| (key_of(&format!("dark {address}")), file));
        Some(Self { dark, ..light })
    }
}

const MERMAID: &str = "mermaid:";

fn key_of(named: &str) -> String {
    crate::remote::hash(named)[..24].to_string()
}

fn store(s: &Session) -> Option<Store> {
    Some(Store::new(s.git().ok()?.git_common_dir()))
}

pub(super) fn fetch(s: &Session, r: &Reading) {
    texts(r).for_each(|text| kept::make(text, kept::Place::Phone));
    let urls: Vec<String> = texts(r).skip(1).flat_map(artifact_files::picture_urls).collect();
    if !urls.is_empty()
        && let Ok(conn) = s.config.connection_of(&s.repo)
    {
        artifact_files::fetch_all(s.forge.as_ref(), &conn, urls);
    }
}

fn written(store: Option<&Store>, href: &str) -> Option<PathBuf> {
    match href.strip_prefix("file://") {
        Some(path) => store?.holds(Path::new(path)).then(|| PathBuf::from(path)),
        None => artifact_files::cached(href).filter(|_| href.starts_with("https://")),
    }
}

fn hrefs(text: &str) -> Vec<String> {
    let mut out = artifact_files::picture_urls(text);
    for (at, _) in text.match_indices("](file://") {
        let rest = &text[at + 2..];
        let href = rest[..rest.find(')').unwrap_or(rest.len())].split_whitespace().next().unwrap_or_default();
        if !out.iter().any(|h| h == href) {
            out.push(href.into());
        }
    }
    out
}

fn texts(r: &Reading) -> impl Iterator<Item = &str> {
    let comments = r.comments.iter().map(|c| c.body.as_str());
    std::iter::once(r.description()).chain(comments).chain(artifact::texts(r))
}

fn in_texts(s: &Session, r: &Reading) -> Vec<Shown> {
    let store = store(s);
    let mut out: Vec<Shown> = Vec::new();
    for href in texts(r).flat_map(hrefs) {
        if out.iter().all(|x| x.named != href)
            && let Some(file) = written(store.as_ref(), &href)
        {
            out.push(Shown::new(href, file));
        }
    }
    for chart in texts(r).flat_map(charts::found).filter_map(|c| Shown::chart(&c.source)) {
        if out.iter().all(|x| x.key != chart.key) {
            out.push(chart);
        }
    }
    out
}

fn kept(s: &Session, r: &Reading) -> Vec<Shown> {
    let Some(store) = store(s) else { return Vec::new() };
    let mine = s.git().ok().and_then(|g| kept_files::list(g, &r.branch).ok()).unwrap_or_default();
    let names = mine.into_iter().map(|a| a.file);
    let mut out: Vec<Shown> = Vec::new();
    for named in names {
        if out.iter().all(|x| x.named != named)
            && let Some(file) = store.path(&named)
        {
            out.push(Shown::new(named, file));
        }
    }
    out
}

pub(super) fn rows(s: &Session, r: &Reading) -> Vec<PictureRow> {
    in_texts(s, r)
        .into_iter()
        .filter_map(|x| {
            let (width, height) = artifact_files::picture_size(&x.file)?;
            // A chart's picture has two points for each of the screen's.
            let by = if x.named.starts_with(MERMAID) { 2 } else { 1 };
            let dark = x.dark.map(|(key, _)| key);
            Some(PictureRow { href: x.named, key: x.key, width: width / by, height: height / by, dark })
        })
        .collect()
}

pub(super) fn add(s: &Session, r: &Reading, q: KeptFileRequest) -> Result<KeptFileAnswer> {
    use base64::Engine as _;
    let pr = r.pr.as_ref();
    let open = pr.is_none_or(|p| p.state == PrState::Open);
    if q.describe && !(open && pr.is_none_or(|p| p.author_is_me)) {
        return Err(no(409, "only the description of your own open change can be written"));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(q.data.as_bytes())
        .map_err(|_| no(400, "the picture did not arrive whole; try again"))?;
    let name = picture_name(&q.name, &bytes).ok_or_else(|| no(409, "that is no picture"))?;
    let dir = crate::private_dir::PrivateDir::make("phone")?;
    let file = dir.join(name);
    std::fs::write(&file, &bytes)?;
    file_it(s, r, &q, &file)
}

fn file_it(s: &Session, r: &Reading, q: &KeptFileRequest, file: &Path) -> Result<KeptFileAnswer> {
    let (git, pr) = (s.git()?, r.pr.as_ref());
    let caption = q.caption.as_deref().map(str::trim).filter(|c| !c.is_empty());
    match (q.describe, pr) {
        (false, _) => {
            kept_files::add(git, &r.branch, file, caption, false)?;
            Ok(KeptFileAnswer { waits: None })
        }
        (true, None) => {
            let parent = r
                .destination()
                .ok_or_else(|| no(409, "pick where it lands on your computer first"))?
                .to_string();
            crate::stack::refuse_open(git, s.forge.as_ref(), &r.branch)?;
            let (_, line) = kept_files::attach_local(git, &r.branch, file, caption)?;
            let what = format!("add a picture to {}", r.branch);
            let write = |git: &Recording| kept_files::attach_to_local(git, &r.branch, &parent, &[line]);
            journal::recorded(git, By::Phone, what, write)?.0?;
            Ok(KeptFileAnswer { waits: None })
        }
        (true, Some(pr)) => {
            kept_files::add(git, &r.branch, file, caption, true)?;
            let waits = match kept_files::publish(git, s.forge.as_ref(), &r.branch, pr.id) {
                Ok(done) if done.held => Some("It goes out with the new description when you push".into()),
                Ok(done) => done.waiting,
                Err(e) => Some(format!("{e:#}")),
            };
            Ok(KeptFileAnswer { waits })
        }
    }
}

fn picture_name(given: &str, bytes: &[u8]) -> Option<String> {
    let ending = match imagesize::image_type(bytes).ok()? {
        imagesize::ImageType::Png => "png",
        imagesize::ImageType::Jpeg => "jpg",
        imagesize::ImageType::Gif => "gif",
        imagesize::ImageType::Webp => "webp",
        _ => return None,
    };
    imagesize::blob_size(bytes).ok()?;
    let stem = given.rsplit_once('.').map_or(given, |(stem, _)| stem);
    let safe: String =
        stem.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).take(60).collect();
    Some(format!("{}.{ending}", if safe.trim_matches('_').is_empty() { "photo" } else { &safe }))
}

pub(super) fn remove(s: &Session, r: &Reading, key: &str) -> Result<Done> {
    let git = s.git()?;
    let all = kept_files::list(git, &r.branch)?;
    let mut gone = 0;
    for (n, _) in all.iter().enumerate().rev().filter(|(_, a)| key_of(&a.file) == key) {
        kept_files::remove(git, &r.branch, &(n + 1).to_string())?;
        gone += 1;
    }
    match gone {
        0 => Err(no(404, "it is not kept with this change any more")),
        _ => Ok(Done { said: "Taken off".into() }),
    }
}

pub(super) fn kept_files(s: &Session, r: &Reading) -> Vec<KeptFileRow> {
    let (Some(store), Ok(git)) = (store(s), s.git()) else { return Vec::new() };
    let all = kept_files::list(git, &r.branch).unwrap_or_else(|e| {
        tracing::warn!(target: "murdock::remote", "artifacts not read: {e:#}");
        Vec::new()
    });
    let mut out: Vec<KeptFileRow> = Vec::new();
    for a in all {
        let key = key_of(&a.file);
        if out.iter().any(|x| x.key == key) {
            continue;
        }
        let Some(file) = store.path(&a.file) else { continue };
        let (kind, width, height) = measured(&file);
        out.push(KeptFileRow {
            key,
            title: a.caption.unwrap_or(a.name),
            kind,
            width,
            height,
            reads: reads(&file),
        });
    }
    out
}

fn reads(file: &Path) -> bool {
    matches!(Drawn::of(file), Drawn::Table | Drawn::Markdown | Drawn::Diff | Drawn::Text)
}

const TEXT: u64 = 512 * 1024;

pub(super) fn shown(s: &Session, r: &Reading, key: &str) -> Result<ShownView> {
    let (file, _) = find(s, r, key)?;
    let mut out = ShownView { rows: vec![], markdown: None, lines: vec![], note: None };
    if !reads(&file) {
        return Err(no(404, "that file is not text"));
    }
    if std::fs::metadata(&file)?.len() > TEXT {
        out.note = Some("It is too long to show here. Share it to open it in another app.".into());
        return Ok(out);
    }
    let kind = Drawn::of(&file);
    if kind == Drawn::Table {
        let cells = |row: Vec<String>| row.iter().map(|cell| text::block(cell)).collect();
        out.rows = drawn::table(&file, FILE_LINES).into_iter().map(cells).collect();
        return Ok(out);
    }
    let body = String::from_utf8_lossy(&std::fs::read(&file)?).into_owned();
    if kind == Drawn::Markdown {
        out.markdown = Some(text::block(&body));
        return Ok(out);
    }
    let total = body.lines().count();
    let colors = match kind {
        Drawn::Diff => highlight::Colours::default(),
        _ => highlight::Lang::of_path(&file.to_string_lossy())
            .map(|l| highlight::highlight(l, &body))
            .unwrap_or_default(),
    };
    let mut room = text::Room::of(FILE_LINES);
    out.lines = body
        .lines()
        .take_while(|line| room.takes(line))
        .enumerate()
        .map(|(i, l)| {
            let side = match (kind, l.as_bytes()) {
                (Drawn::Diff, [b'+', rest @ ..]) if !rest.starts_with(b"++") => Side::Added,
                (Drawn::Diff, [b'-', rest @ ..]) if !rest.starts_with(b"--") => Side::Removed,
                _ => Side::Same,
            };
            let n = Some(i as u32 + 1);
            text::line(side, (n, n), l, colors.get(i), &[])
        })
        .collect();
    if total > out.lines.len() {
        out.note = Some(format!("The first {} of {total} lines.", out.lines.len()));
    }
    Ok(out)
}

fn measured(file: &Path) -> (KeptFileKind, u32, u32) {
    match FileKind::of(&file.to_string_lossy()) {
        Some(FileKind::Image) => match artifact_files::picture_size(file) {
            Some((w, h)) => (KeptFileKind::Picture, w, h),
            None => (KeptFileKind::File, 0, 0),
        },
        Some(FileKind::Video) => (KeptFileKind::Recording, 0, 0),
        _ => (KeptFileKind::File, 0, 0),
    }
}

pub(super) fn find(s: &Session, r: &Reading, key: &str) -> Result<(PathBuf, &'static str)> {
    let file = in_texts(s, r)
        .into_iter()
        .filter(|x| artifact_files::picture_size(&x.file).is_some())
        .chain(kept(s, r))
        .flat_map(|x| [Some((x.key, x.file)), x.dark])
        .flatten()
        .find_map(|(k, file)| (k == key).then_some(file))
        .ok_or_else(|| no(404, "the change does not show that any more"))?;
    let mut start = Vec::new();
    std::fs::File::open(&file)?.take(64).read_to_end(&mut start)?;
    let mime = match imagesize::image_type(&start) {
        Ok(imagesize::ImageType::Png) => "image/png",
        Ok(imagesize::ImageType::Jpeg) => "image/jpeg",
        Ok(imagesize::ImageType::Gif) => "image/gif",
        Ok(imagesize::ImageType::Webp) => "image/webp",
        _ => artifact_files::protocol::mime(&file.to_string_lossy()),
    };
    Ok((file, mime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_link_shows_only_a_stored_file_by_its_stored_name() {
        let git_dir = tempfile::tempdir().unwrap();
        let store = Store::new(git_dir.path());
        let dir = store.locate(&format!("{}.png", "a".repeat(64))).unwrap().parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("{}.png", "b".repeat(64));
        std::fs::write(dir.join(&name), b"png").unwrap();
        std::fs::write(git_dir.path().join("secret.png"), b"no").unwrap();
        let link = |p: &Path| format!("file://{}", p.display());
        assert_eq!(written(Some(&store), &link(&dir.join(&name))), Some(dir.join(&name)));
        for no in [
            link(&dir.join("..").join(&name)),
            link(&git_dir.path().join("secret.png")),
            link(&dir.join("..").join("..").join("secret.png")),
            "file:///etc/passwd".to_string(),
        ] {
            assert_eq!(written(Some(&store), &no), None, "{no}");
        }
    }
}
