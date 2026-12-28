//! A language that nobody prepared, taught by the person's own agent.
//!
//! One folder of the person's settings is one language: `languages/<name>/`, with a `language.toml`, a `sample/`, and a
//! parser and its queries where somebody published one. It is a place to write in, and nothing reads a repository's
//! file by it. `attempt` makes a pack of it (`intel::pack`) and clicks each `[[try]]` in a repository made of the sample,
//! by the way that a click goes. Only what passes is put with the installed packs, so one that is half
//! written or breaks later is never read, and what passed before stays.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use toml::Spanned;

use super::click::{Click, Patience, Pressed};
use super::deps::plain;
use super::exact;
use super::index::Index;
use super::lang::{self, Lang};
use super::pack::{self, Conventions, Manifest, Origin, Pack};
use super::peek::How;
use super::words::{self, Declares, Quoted, Rules};
use crate::brand::CLI;
use crate::git::Git;
use crate::highlight::Token;
use crate::private_dir::PrivateDir;
use crate::text::{one_line, visible};

/// The file that says how a language is read.
pub const FILE: &str = "language.toml";
/// The folder of the files it is tried on.
pub const SAMPLE: &str = "sample";
/// The version of every pack that is made here.
pub const VERSION: &str = "taught";
/// Beside the languages: how the last try of each went.
const TRIED: &str = "tried.toml";

/// A whole one, of a language that does not exist.
pub const EXAMPLE: [(&str, &str); 3] = [
    ("language.toml", include_str!("taught/example/language.toml")),
    ("sample/shop.tly", include_str!("taught/example/sample/shop.tly")),
    ("sample/main.tly", include_str!("taught/example/sample/main.tly")),
];

const FINDS_NOTHING: &str =
    "this pattern finds nothing in sample/: mend it, or put a line there that it is for";

/// The most a sample may hold: it is copied, and clicked in. No other text of a language is longer.
const MOST_FILES: usize = 200;
const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// As long as a parser that is fetched may be.
const MOST_OF_A_PARSER: u64 = 32 * 1024 * 1024;
/// The most letters of a title: it stands in sentences.
const MOST_OF_A_TITLE: usize = 40;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: Spanned<u32>,
    #[serde(default)]
    title: Option<Spanned<String>>,
    #[serde(default)]
    files: Option<Spanned<Vec<String>>>,
    /// Where the parser or the rules are from, for whoever reads the file.
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    grammar: Option<Spanned<Grammar>>,
    #[serde(default)]
    words: Option<Spanned<Words>>,
    #[serde(default)]
    declares: Vec<Pattern>,
    #[serde(default)]
    conventions: Conventions,
    /// The language's own tool (`exact::Row`).
    #[serde(default)]
    tool: Option<Spanned<exact::Row>>,
    #[serde(default, rename = "try")]
    tries: Vec<Try>,
}

/// It has a parser, `parser.wasm` beside the file, which exports `tree_sitter_<symbol>`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grammar {
    symbol: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Words {
    line_comments: Vec<String>,
    first_comments: Vec<String>,
    not_comments: Vec<String>,
    block_comments: Vec<[String; 2]>,
    nested_comments: bool,
    strings: Vec<Quoted>,
    in_names: String,
    keywords: Vec<String>,
    types: Vec<String>,
    constants: Vec<String>,
    any_case: bool,
    capitals_are_types: bool,
    imports: Vec<Spanned<String>>,
    locals: Option<Vec<Spanned<String>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pattern {
    kind: Spanned<String>,
    line: Spanned<String>,
    /// One kind, or a list of them.
    inside: Option<Spanned<toml::Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Try {
    click: Spanned<String>,
    lands: Spanned<String>,
    /// The language's own tool finds it too.
    #[serde(default = "yes")]
    exact: bool,
}

fn yes() -> bool {
    true
}

impl Pattern {
    fn inside(&self) -> Vec<String> {
        let one = |value: &toml::Value| value.as_str().map_or_else(|| value.to_string(), String::from);
        match self.inside.as_ref().map(Spanned::get_ref) {
            Some(toml::Value::Array(all)) => all.iter().map(one).collect(),
            other => other.map(one).into_iter().collect(),
        }
    }
}

/// What is wrong in a file, and what to write instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fault {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub says: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Fault { file, line, says } = self;
        match line {
            Some(line) => write!(f, "{file}, line {line}: {}", visible(says)),
            None => write!(f, "{file}: {}", visible(says)),
        }
    }
}

fn fault(file: &str, says: impl Into<String>) -> Fault {
    Fault { file: file.into(), line: None, says: says.into() }
}

/// A language as its folder has it.
struct Taught {
    title: String,
    /// None where the language is read here already, and only its tool is named.
    pack: Option<Pack>,
    /// The line of its `[tool]`, and that as it is written.
    tool: Option<(usize, toml::Value)>,
    tries: Vec<Wanted>,
    /// The line of each `[[declares]]`, and of each pattern in `locals`.
    declares: Vec<usize>,
    locals: Vec<usize>,
    files_line: usize,
}

struct Wanted {
    line: usize,
    file: String,
    at: u32,
    name: String,
    lands: (String, u32),
    is_exact: bool,
}

/// Where a person's own languages are.
pub fn folder() -> Option<PathBuf> {
    crate::brand::config_dir().map(|dir| dir.join("languages"))
}

/// The name a folder may have, or what to call it.
pub fn check_name(name: &str) -> Result<()> {
    pack::check_name(name)?;
    ensure!(!name.chars().any(|c| c.is_ascii_uppercase()), "write it small: {}", name.to_ascii_lowercase());
    Ok(())
}

/// The file that says how the language in `dir` is read, which may be a link into the person's own notes.
fn text_of(dir: &Path) -> Result<String, Fault> {
    let bytes = plain::bytes(&dir.join(FILE), true, MOST_BYTES).ok_or_else(|| {
        let most = MOST_BYTES >> 20;
        fault(FILE, format!("it is not in {}, or is no plain file of at most {most} MB", dir.display()))
    })?;
    String::from_utf8(bytes).map_err(|_| fault(FILE, "it is not UTF-8"))
}

/// What the folder of a language says, with all that is wrong in it.
fn read(dir: &Path) -> Result<Taught, Vec<Fault>> {
    let one = |fault: Fault| vec![fault];
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    check_name(&name).map_err(|e| one(fault(&name, format!("{e:#}"))))?;
    let text = text_of(dir).map_err(&one)?;
    let line = |span: Range<usize>| text[..span.start.min(text.len())].matches('\n').count() + 1;
    let file: File = toml::from_str(&text).map_err(|e| {
        let says = e.message().replace('\n', ". ");
        one(Fault { file: FILE.into(), line: e.span().map(line), says })
    })?;
    let mut faults = Vec::new();
    let mut wrong = |span: Range<usize>, says: String| {
        faults.push(Fault { file: FILE.into(), line: Some(line(span)), says });
    };
    if *file.format.get_ref() != 1 {
        wrong(file.format.span(), "this app reads format 1: write `format = 1`".into());
    }
    // Of a language that is read here already, only its tool may be named.
    let is_a_tool = file.tool.is_some() && file.grammar.is_none() && file.words.is_none();
    let title = file.title.as_ref().map(|title| one_line(title.get_ref().trim()));
    let title_span = file.title.as_ref().map(Spanned::span);
    if title.as_ref().map_or(!is_a_tool, String::is_empty) {
        wrong(
            title_span.clone().unwrap_or(0..0),
            "write what people call the language: `title = \"Tally\"`".into(),
        );
    }
    if title.as_ref().is_some_and(|title| title.chars().count() > MOST_OF_A_TITLE) {
        wrong(
            title_span.unwrap_or(0..0),
            format!("the title is only what people call the language, in at most {MOST_OF_A_TITLE} letters"),
        );
    }
    let files_span = file.files.as_ref().map_or(0..0, Spanned::span);
    let claims = file.files.as_ref().map(Spanned::get_ref).into_iter().flatten();
    let claims: Vec<String> = claims.map(|f| claim(f)).collect();
    if claims.is_empty() && !is_a_tool || claims.iter().any(String::is_empty) {
        wrong(files_span.clone(), "name the endings of its files: `files = [\"tly\"]`".into());
    }
    if let Some((tool, Err(e))) = file.tool.as_ref().map(|tool| (tool, tool.get_ref().check())) {
        wrong(tool.span(), format!("{e:#}"));
    }
    for row in &file.declares {
        if let Err(e) = words::kind(row.kind.get_ref()) {
            wrong(row.kind.span(), format!("{e:#}"));
        }
        let inside = row.inside.as_ref().map(Spanned::span);
        if let Some((span, e)) = inside.zip(row.inside().iter().find_map(|kind| words::kind(kind).err())) {
            wrong(span, format!("{e:#}"));
        }
    }
    let said = file.words.as_ref().map(Spanned::get_ref);
    let any_case = said.is_some_and(|w| w.any_case);
    let imports = said.into_iter().flat_map(|w| &w.imports).map(|p| (p, false));
    let locals = said.and_then(|w| w.locals.as_ref()).into_iter().flatten().map(|p| (p, true));
    for (line, names_one) in file.declares.iter().map(|row| (&row.line, true)).chain(imports).chain(locals) {
        if let Err(e) = words::pattern(line.get_ref(), names_one, any_case) {
            wrong(line.span(), format!("{e:#}"));
        }
    }
    let mut tries = Vec::new();
    for one in &file.tries {
        let (click, lands) = (one.click.get_ref(), one.lands.get_ref());
        let place = |text: &str| {
            let (file, line) = text.trim().rsplit_once(':')?;
            Some((file.to_string(), line.parse::<u32>().ok().filter(|n| *n > 0)?))
        };
        let from = click.trim().rsplit_once(' ').and_then(|(at, name)| Some((place(at)?, name.to_string())));
        match (from, place(lands)) {
            (Some(((file, at), name)), Some(lands)) => {
                tries.push(Wanted {
                    line: line(one.click.span()),
                    file,
                    at,
                    name,
                    lands,
                    is_exact: one.exact,
                });
            }
            (None, _) => wrong(
                one.click.span(),
                format!(
                    "`{click}` is no place: write the file in {SAMPLE}/, the line and the name, as \"main.tly:5 total\""
                ),
            ),
            (_, None) => wrong(
                one.lands.span(),
                format!(
                    "`{lands}` is no place: write the file in {SAMPLE}/ and the line, as \"shop.tly:13\""
                ),
            ),
        }
    }
    let declares = file.declares.iter().map(|row| line(row.line.span())).collect();
    let locals = file.words.as_ref().and_then(|w| w.get_ref().locals.as_ref());
    let locals = locals.into_iter().flatten().map(|p| line(p.span())).collect();
    let files_line = line(files_span);
    let tool_line = file.tool.as_ref().map(|tool| line(tool.span()));
    match (&file.grammar, &file.words) {
        (Some(grammar), Some(_)) => {
            wrong(grammar.span(), "with a [grammar] nothing reads [words]: take one of them out".into());
        }
        (None, None) if is_a_tool && file.files.is_none() && file.declares.is_empty() => {}
        (None, None) => {
            faults.push(fault(FILE, "write how it is read: a [words] table, or [grammar] with a parser.wasm"))
        }
        (Some(grammar), None) if !file.declares.is_empty() => {
            wrong(
                grammar.span(),
                "with a [grammar] what is declared is said in tags.scm: take the [[declares]] out".into(),
            );
        }
        _ => {}
    }
    if !faults.is_empty() {
        return Err(faults);
    }
    let title = title.unwrap_or_else(|| super::ready::written(&name));
    let written = || toml::from_str::<toml::Table>(&text).ok()?.remove("tool");
    let tool = tool_line.zip(tool_line.and_then(|_| written()));
    let pack = match is_a_tool {
        true => None,
        false => Some(made(dir, &name, &title, claims, file).map_err(|e| one(at_its_file(&e)))?),
    };
    Ok(Taught { title, pack, tool, tries, declares, locals, files_line })
}

/// An error that begins with the file it is of, as a `Fault`.
fn at_its_file(e: &anyhow::Error) -> Fault {
    let says = format!("{e:#}").replace('\n', " ");
    match says.split_once(": ") {
        Some((file, rest)) if pack::FILES.contains(&file) => fault(file, rest),
        _ => fault(FILE, says),
    }
}

/// `*.tly` and `.tly` are what a person may write for `tly`.
fn claim(written: &str) -> String {
    written.trim().trim_start_matches('*').trim_start_matches('.').to_string()
}

/// A file of the pack that is made.
fn part_of(dir: &Path, part: &str) -> Result<Vec<u8>> {
    let bytes = plain::bytes(&dir.join(part), false, MOST_OF_A_PARSER);
    bytes.with_context(|| format!("{part}: it is no plain file of at most {} MB", MOST_OF_A_PARSER >> 20))
}

fn made(dir: &Path, name: &str, title: &str, claims: Vec<String>, file: File) -> Result<Pack> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut symbol = String::new();
    let indexed;
    if let Some(grammar) = file.grammar {
        symbol = grammar.into_inner().symbol;
        ensure!(
            symbol.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !symbol.is_empty(),
            "`symbol` is what the parser exports behind tree_sitter_, as \"tally\""
        );
        for part in pack::FILES.iter().filter(|part| !["pack.toml", pack::WORDS].contains(part)) {
            if dir.join(part).symlink_metadata().is_ok() {
                files.insert(part.to_string(), part_of(dir, part)?);
            }
        }
        for (part, what) in [
            ("parser.wasm", "the parser that [grammar] is about"),
            ("highlights.scm", "what gives the colours"),
        ] {
            ensure!(files.contains_key(part), "{part}: it is not in {}, and is {what}", dir.display());
        }
        indexed = files.contains_key("tags.scm");
    } else {
        let Words {
            line_comments,
            first_comments,
            not_comments,
            block_comments,
            nested_comments,
            strings,
            in_names,
            keywords,
            types,
            constants,
            any_case,
            capitals_are_types,
            imports,
            locals,
        } = file.words.map(Spanned::into_inner).unwrap_or_default();
        let declares = file.declares.into_iter().map(|row| Declares {
            inside: row.inside(),
            kind: row.kind.into_inner(),
            line: row.line.into_inner(),
        });
        let plain = |all: Vec<Spanned<String>>| all.into_iter().map(Spanned::into_inner).collect();
        let rules = Rules {
            line_comments,
            first_comments,
            not_comments,
            block_comments,
            nested_comments,
            strings,
            in_names,
            keywords,
            types,
            constants,
            any_case,
            capitals_are_types,
            imports: plain(imports),
            locals: locals.map(plain),
            declares: declares.collect(),
        };
        indexed = !rules.declares.is_empty();
        files.insert(pack::WORDS.into(), toml::to_string(&rules)?.into_bytes());
    }
    let parser = files.get("parser.wasm").map(crate::text::sha256);
    let mut source =
        BTreeMap::from([("title".to_string(), title.to_string()), ("taught".into(), "yes".into())]);
    source.extend(file.from.map(|from| ("from".to_string(), from)));
    let manifest = Manifest {
        extensions: claims,
        indexed,
        conventions: file.conventions,
        source,
        ..manifest(name, symbol, parser.unwrap_or_default())
    };
    files.insert("pack.toml".into(), toml::to_string(&manifest)?.into_bytes());
    let pack = pack::from_files(files, Origin::Installed(dir.to_path_buf()))?;
    pack.validate()?;
    Ok(pack)
}

/// One that says nothing but which parser it has.
fn manifest(name: &str, grammar: String, parser_sha256: String) -> Manifest {
    Manifest {
        format: pack::FORMAT,
        name: name.into(),
        version: VERSION.into(),
        grammar,
        parser_sha256,
        extensions: Vec::new(),
        indexed: false,
        text_nodes: Vec::new(),
        note: String::new(),
        conventions: Conventions::default(),
        source: BTreeMap::new(),
    }
}

/// The language in `dir`, in this process only, to print how its parser sees a file.
pub fn parser_of(dir: &Path) -> Result<Lang> {
    let text = text_of(dir).map_err(|fault| anyhow::anyhow!("{fault}"))?;
    let file: File = toml::from_str(&text).with_context(|| FILE)?;
    let grammar = file.grammar.context("it has no [grammar], and only a parser makes a tree")?.into_inner();
    let wasm = part_of(dir, "parser.wasm")?;
    // Without the queries, which are what somebody is about to write.
    let manifest = manifest("tried", grammar.symbol, crate::text::sha256(&wasm));
    let files = [
        ("pack.toml", toml::to_string(&manifest)?.into_bytes()),
        ("parser.wasm", wasm),
        ("highlights.scm", Vec::new()),
    ];
    let files = files.into_iter().map(|(name, bytes)| (name.to_string(), bytes)).collect();
    let pack = pack::from_files(files, Origin::Installed(dir.to_path_buf()))?;
    pack.validate()?;
    Ok(lang::with(pack))
}

/// One click of a try.
#[derive(Debug, Clone, Serialize)]
pub struct Clicked {
    pub click: String,
    pub lands: String,
    /// What came first, and how it was found.
    pub first: Option<String>,
    pub how: Option<How>,
    /// Which one of the answers is the right line, from 1.
    pub place: Option<usize>,
    pub ok: bool,
}

/// How a try went.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Tried {
    pub name: String,
    pub title: String,
    pub ok: bool,
    /// The files of the sample that are read, their lines with something on them, and how many of those have a colour.
    pub files: usize,
    pub lines: usize,
    pub coloured: usize,
    /// What has each colour, the first few.
    pub colours: BTreeMap<&'static str, Vec<String>>,
    /// What each `[[declares]]`, or `tags.scm`, finds.
    pub declares: Vec<Finds>,
    pub clicks: Vec<Clicked>,
    pub faults: Vec<Fault>,
    /// The language's own tool, where one is named.
    pub tool: Option<ToolTried>,
}

/// How a try of the language's own tool went.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ToolTried {
    /// What was started: `tally lsp`.
    pub runs: String,
    pub ok: bool,
    /// Each click, and where the tool says that the name is declared.
    pub clicks: Vec<ToolClicked>,
    pub faults: Vec<Fault>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolClicked {
    pub click: String,
    /// `cart.ext:11`, or nothing.
    pub says: Option<String>,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finds {
    pub what: String,
    pub names: Vec<String>,
}

/// Tries the language in `dir`, in this process only. It takes nothing up.
pub fn attempt(dir: &Path) -> Result<Tried> {
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    ensure!(dir.is_dir(), "there is no {}: `{CLI} packs teach {name}` says what goes in it", dir.display());
    let mut out = Tried { name: name.clone(), title: name.clone(), ..Tried::default() };
    match read(dir) {
        Err(faults) => out.faults = faults,
        Ok(taught) => {
            out.title = taught.title.clone();
            if let Err(e) = tried(dir, taught, &mut out) {
                out.faults.push(fault(SAMPLE, format!("{e:#}")));
            }
        }
    }
    out.ok = out.faults.is_empty();
    Ok(out)
}

fn tried(dir: &Path, taught: Taught, out: &mut Tried) -> Result<()> {
    let Taught { title, pack, tool, tries, declares, locals, files_line } = taught;
    let of_file = |line: usize, says: String| Fault { file: FILE.into(), line: Some(line), says };
    // What this folder had taught before is no reason that it says no more how the language is read.
    let here = Lang::named(&out.name).filter(|lang| pack.is_some() || !lang.pack().is_taught());
    if let Some(other) = here.filter(|l| pack.is_some() && !l.pack().is_taught()) {
        let what = other.pack().origin.label();
        bail!(
            "{} is read here already ({what}). To name only its own tool, take all but [tool] and the [[try]] out of {FILE}. \
             To read it in another way, give the folder another name",
            out.name
        );
    }
    let made = PrivateDir::make("taught")?;
    let files = copied(&dir.join(SAMPLE), &made)?;
    ensure!(!files.is_empty(), "it is empty: write files of the language in it, as real ones look");
    let git = Git::of_a_folder(&made)?;
    let Some(pack) = pack else {
        ensure!(
            here.is_some(),
            "nothing here reads {}, so say in {FILE} how it is read too: [words] or [grammar]",
            out.name
        );
        out.tool = tool.map(|tool| tool_tried(&git, &title, tool, &tries, &out.name));
        return Ok(());
    };
    let lang = lang::with(pack);
    let mut own: Vec<(&String, String)> = Vec::new();
    for path in &files {
        let by = Lang::chosen_in(git.root(), path).or_else(|| lang.rival(path));
        match by.or_else(|| Lang::of_path_in(git.root(), path)) {
            Some(by) if by == lang => {
                own.push((path, std::fs::read_to_string(made.join(path)).context(path.clone())?))
            }
            Some(by)
                if lang::best_claim(path, [((), lang.pack().manifest.extensions.as_slice())]).is_some() =>
            {
                let ending = path.rsplit('.').next().unwrap_or(path);
                out.faults.push(of_file(
                    files_line,
                    format!(
                        "{path} is read as {} here, and a taught language takes no file from another. A project says \
                         which one it means in .murdock/packs.toml, by `[extensions]` and `{ending} = \"{}\"`",
                        super::ready::written(by.name()),
                        out.name
                    ),
                ));
                return Ok(());
            }
            _ => {}
        }
    }
    ensure!(!own.is_empty(), "none of its files ends as `files` in {FILE} says");
    out.files = own.len();
    let is_slow = |(_, text): &&(&String, String)| super::symbols::parse(lang, text).abandoned;
    if let Some((path, _)) = own.iter().find(is_slow) {
        // No pattern was tried to its end.
        let says = "it takes too long to read. Make it shorter, or a pattern or query simpler";
        out.faults.push(fault(&format!("{SAMPLE}/{path}"), says));
        return Ok(());
    }
    coloured(lang, &own, out);
    if out.coloured == 0 {
        out.faults.push(fault(SAMPLE, "no line of it has a colour"));
    }
    declared(lang, &own, &declares, out);
    let words = lang.pack().words.as_ref();
    let finds: Vec<Vec<usize>> = own.iter().filter_map(|(_, text)| Some(words?.locals_in(text))).collect();
    for (n, line) in locals.into_iter().enumerate() {
        if finds.iter().all(|found| found.get(n).is_none_or(|n| *n == 0)) {
            out.faults.push(of_file(line, FINDS_NOTHING.into()));
        }
    }
    let mut index = None;
    for wanted in &tries {
        match clicked(&git, wanted, &mut index)? {
            Ok(clicked) => {
                if !clicked.ok {
                    out.faults.push(of_file(wanted.line, missed(&clicked)));
                }
                out.clicks.push(clicked);
            }
            Err(why) => out.faults.push(of_file(wanted.line, why)),
        }
    }
    if lang.declares() && out.clicks.is_empty() && out.faults.is_empty() {
        out.faults.push(fault(
            FILE,
            "it declares names, and nothing tries one: write a [[try]] with `click` and `lands`",
        ));
    }
    if out.faults.is_empty() {
        out.tool = tool.map(|tool| tool_tried(&git, &title, tool, &tries, &out.name));
    }
    Ok(())
}

/// Clicks each in the sample again, by the language's own tool alone.
fn tool_tried(git: &Git, title: &str, tool: (usize, toml::Value), tries: &[Wanted], name: &str) -> ToolTried {
    let (at, tool) = tool;
    let of_file = |line: usize, says: String| Fault { file: FILE.into(), line: Some(line), says };
    let mut out = ToolTried::default();
    let mut is_over = false;
    let started = PrivateDir::make("tool")
        .and_then(|cache| Ok((exact::Tries::new(name, title, &tool, &cache)?, cache)));
    let (tool, _cache) = match started {
        Ok(started) => started,
        Err(e) => {
            out.faults.push(of_file(at, format!("{e:#}")));
            return out;
        }
    };
    out.runs = tool.mine.runs.clone();
    for Wanted { line, file, at, name, lands, .. } in tries.iter().filter(|wanted| wanted.is_exact) {
        let click = format!("{file}:{at} {name}");
        let pressed = pressed(git, file, *at, name);
        let Some(spot) = pressed.spot else {
            out.faults.push(of_file(*line, format!("line {at} of {SAMPLE}/{file} does not say `{name}`")));
            continue;
        };
        let asked = exact::Question {
            git: git.clone(),
            rev: None,
            path: file.clone(),
            name: pressed.name,
            spot,
            lines: 1,
        };
        let said = tool.look_up(asked);
        let first =
            said.as_ref().ok().and_then(|found| found.first()).map(|d| format!("{}:{}", d.path, d.line));
        let lands = format!("{}:{}", lands.0, lands.1);
        let wrong = match (&said, &first) {
            (Err(why), _) => Some(why.clone()),
            (_, None) => Some(
                "it names no place. Where it cannot know this one, write `exact = false` under the click"
                    .into(),
            ),
            (_, Some(first)) => (*first != lands).then(|| format!("it says {first}")),
        };
        out.faults.extend(wrong.iter().map(|why| {
            of_file(
                *line,
                format!(
                    "{}, asked where the {name} of {file}:{at} is declared, should say {lands}: {why}",
                    out.runs
                ),
            )
        }));
        out.clicks.push(ToolClicked { click, says: first, ok: wrong.is_none() });
        // It is over, and would be started again for each.
        if said.is_err() {
            is_over = true;
            break;
        }
    }
    // One thing is wrong then, and not each click.
    if !is_over && out.clicks.len() > 1 && out.clicks.iter().all(|click| click.says.is_none()) {
        out.faults = vec![of_file(at, format!("{} names no place for any of the clicks", out.runs))];
    }
    if out.clicks.is_empty() && out.faults.is_empty() {
        out.faults.push(of_file(at, "nothing tries it: write a [[try]] without `exact = false`".into()));
    }
    out.ok = out.faults.is_empty();
    out
}

fn missed(clicked: &Clicked) -> String {
    let Clicked { click, lands, first, how, place, .. } = clicked;
    let first = match (first, how) {
        (Some(first), Some(how)) if first == lands => {
            return format!(
                "a click on {click} finds {lands} {} only: nothing declares the name there",
                how.label()
            );
        }
        (Some(first), Some(how)) => format!("{first} comes first, {}", how.label()),
        _ => "nothing is found".to_string(),
    };
    let place = place.map_or(" and is not in the list".to_string(), |n| format!(" and is number {n}"));
    format!(
        "a click on {click} should find {lands}, but {first}{}",
        if first.starts_with("nothing") { "" } else { &place }
    )
}

/// What a click takes for a word has no sign in it: `paid` of `paid?`.
fn pressed(git: &Git, file: &str, line: u32, name: &str) -> Pressed {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let part = name.split(|c| !is_part(c)).max_by_key(|part| part.chars().count()).unwrap_or(name);
    Pressed::named(part, Some(file)).at(git, line, None)
}

/// Clicks one, by the way that a person's click goes. Or why it cannot be clicked.
fn clicked(git: &Git, wanted: &Wanted, index: &mut Option<Index>) -> Result<Result<Clicked, String>> {
    let Wanted { file, at, name, lands, .. } = wanted;
    let text = plain::source(&git.root().join(file)).unwrap_or_default();
    let said = text.split('\n').nth(*at as usize - 1).unwrap_or_default().trim();
    let pressed = pressed(git, file, *at, name);
    if pressed.spot.is_none() || !said.contains(name.as_str()) {
        let why = match git.root().join(file).is_file() {
            true => format!("line {at} of {SAMPLE}/{file} does not say `{name}`, but `{said}`"),
            false => format!("there is no {SAMPLE}/{file}"),
        };
        return Ok(Err(why));
    }
    let mut click = Click::asking(|_| None, git.clone(), pressed, Patience::ONCE);
    let found = match click.first().filter(|first| first.certain) {
        Some(first) => first.peeked,
        None => {
            if index.is_none() {
                *index = Some(Index::build(git)?);
            }
            click.whole(index.as_ref().expect("built above"))
        }
    };
    let is_it = |d: &super::peek::Declaration| d.path == lands.0 && d.line == lands.1;
    let first = found.found.first();
    let clicked = Clicked {
        click: format!("{file}:{at} {name}"),
        lands: format!("{}:{}", lands.0, lands.1),
        first: first.map(|d| format!("{}:{}", d.path, d.line)),
        how: first.map(|d| d.how()),
        place: found.found.iter().position(is_it).map(|n| n + 1),
        ok: first.is_some_and(|d| is_it(d) && d.how() < How::ByWord),
    };
    Ok(Ok(clicked))
}

fn coloured(lang: Lang, own: &[(&String, String)], out: &mut Tried) {
    const SHOWN: usize = 12;
    for (_, text) in own {
        let colours = crate::highlight::highlight(lang, text);
        for (line, said) in colours.iter().zip(text.split('\n')) {
            out.lines += usize::from(!said.trim().is_empty());
            out.coloured += usize::from(!line.spans.is_empty());
            for span in line.spans {
                let word = said.get(span.range()).unwrap_or_default().trim();
                let word = match span.token() {
                    Token::Comment | Token::String => crate::text::truncate(word, 24),
                    _ => word.to_string(),
                };
                let of = out.colours.entry(span.token().label()).or_default();
                if of.len() < SHOWN && !of.contains(&word) {
                    of.push(word);
                }
            }
        }
    }
}

/// What the language declares in its sample. A pattern that finds nothing there was never tried.
fn declared(lang: Lang, own: &[(&String, String)], lines: &[usize], out: &mut Tried) {
    let Some(words) = &lang.pack().words else {
        let mut names: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (path, text) in own {
            for sym in super::symbols::parse(lang, text).symbols {
                let found = format!("{} {path}:{}", sym.name, sym.line);
                names.entry(words::called(sym.kind)).or_default().push(found);
            }
        }
        if lang.declares() && names.is_empty() {
            out.faults.push(fault("tags.scm", "it finds nothing declared in the sample"));
        }
        out.declares = names.into_iter().map(|(what, names)| Finds { what: what.into(), names }).collect();
        return;
    };
    let mut found: Vec<Vec<String>> = vec![Vec::new(); words.rules.declares.len()];
    for (path, text) in own {
        for (names, all) in words.found_by(text).into_iter().zip(&mut found) {
            all.extend(names.into_iter().map(|(line, name)| format!("{name} {path}:{line}")));
        }
    }
    for ((rule, names), line) in words.rules.declares.iter().zip(found).zip(lines) {
        if names.is_empty() {
            let says = match rule.inside.as_slice() {
                [] => FINDS_NOTHING.to_string(),
                kinds => format!(
                    "this pattern finds nothing in sample/ that stands in a {}: that is between its brackets, or further \
                     in than its first line. Where the language writes it otherwise, leave this [[declares]] out",
                    kinds.join(" or ")
                ),
            };
            out.faults.push(Fault { file: FILE.into(), line: Some(*line), says });
        }
        out.declares.push(Finds { what: format!("{} (line {line})", rule.kind), names });
    }
}

/// What the language in `dir` finds in a real project, which is only read: nothing is clicked there.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Surveyed {
    /// The files that are the language's, and how many of them were looked at.
    pub of: usize,
    pub files: usize,
    pub lines: usize,
    pub coloured: usize,
    /// Files that are not read, each with why, and files that took so long that they are left plain.
    pub left_out: Vec<(String, &'static str)>,
    pub too_slow: Vec<String>,
    /// Endings that differ from those of the language only in their case, and are not read.
    pub other_case: Vec<String>,
    /// Lines too long to look for a name in, and files that the parser made mistakes in, each with how many.
    pub too_long: usize,
    pub misread: Vec<(String, usize)>,
    pub declares: Vec<Seen>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Seen {
    pub what: String,
    pub count: usize,
    /// Some of them, from all over the project, or every one where that was asked for.
    pub some: Vec<String>,
}

/// The most files of a project that are looked at.
const MOST_SURVEYED: usize = 1000;

/// What there is to say of one file of a project.
struct SeenIn {
    lines: usize,
    coloured: usize,
    is_too_slow: bool,
    too_long: usize,
    mistakes: usize,
    names: Vec<(&'static str, String)>,
}

/// Or why it is not read.
fn seen_in(lang: Lang, root: &Path, path: &str) -> Result<SeenIn, &'static str> {
    let at = root.join(path);
    let bytes = plain::bytes(&at, true, lang::MAX_BYTES as u64).ok_or_else(|| {
        let is_too_big = at.metadata().is_ok_and(|meta| meta.len() > lang::MAX_BYTES as u64);
        if is_too_big { "it is too big" } else { "it cannot be opened" }
    })?;
    let text = String::from_utf8(bytes).map_err(|_| "it is no UTF-8")?;
    let parsed = super::symbols::parse(lang, &text);
    let (mut too_long, mut mistakes) = (0, 0);
    match lang.pack().words {
        Some(_) => too_long = text.split('\n').filter(|line| line.len() > words::LONGEST).count(),
        None => mistakes = super::facts::parse(lang, &text).map_or(0, |tree| super::tree::mistakes(&tree)),
    }
    let names =
        parsed.symbols.iter().map(|s| (words::called(s.kind), format!("{} {path}:{}", s.name, s.line)));
    Ok(SeenIn {
        lines: text.split('\n').filter(|l| !l.trim().is_empty()).count(),
        coloured: crate::highlight::highlight(lang, &text)
            .iter()
            .filter(|line| !line.spans.is_empty())
            .count(),
        is_too_slow: parsed.abandoned,
        too_long,
        mistakes,
        names: names.collect(),
    })
}

pub fn survey(dir: &Path, project: &Path, is_whole: bool) -> Result<Surveyed> {
    let taught = read(dir).map_err(|faults| anyhow::anyhow!("{}", faults[0]))?;
    let git = Git::open(project)?;
    let own = || Lang::named(&dir.file_name()?.to_string_lossy());
    let lang = taught.pack.map(lang::with).or_else(own).context("nothing here reads it")?;
    let files = lang::repo_files(git.root());
    let within =
        project.canonicalize().ok().and_then(|p| Some(p.strip_prefix(git.root()).ok()?.to_path_buf()));
    let is_within = |path: &str| within.as_ref().is_none_or(|within| Path::new(path).starts_with(within));
    let is_own = |path: &&String| is_within(path) && Lang::of_path_in(git.root(), path) == Some(lang);
    let own: Vec<&String> = files.iter().filter(is_own).collect();
    let every = if is_whole { 1 } else { own.len().div_ceil(MOST_SURVEYED).max(1) };
    let looked: Vec<&String> = own.iter().copied().step_by(every).collect();
    let workers = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let some = |part: &[&String]| part.iter().map(|path| seen_in(lang, git.root(), path)).collect::<Vec<_>>();
    let seen: Vec<Result<SeenIn, _>> = std::thread::scope(|scope| {
        let parts = looked.chunks(looked.len().div_ceil(workers).max(1));
        let running: Vec<_> =
            parts.map(|part| crate::work::spawn_scoped(scope, "survey", move || some(part))).collect();
        running.into_iter().flat_map(|part| part.join().expect("no file makes it panic")).collect()
    });
    let is_close = |ending: &str| lang.extensions().iter().any(|own| own.eq_ignore_ascii_case(ending));
    let others = files.iter().filter(|path| is_within(path) && Lang::of_path_in(git.root(), path).is_none());
    let others =
        others.filter_map(|path| Path::new(path).extension()?.to_str()).filter(|ending| is_close(ending));
    let other_case: BTreeSet<String> = others.map(String::from).collect();
    let mut out =
        Surveyed { of: own.len(), other_case: other_case.into_iter().collect(), ..Surveyed::default() };
    let mut found: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (seen, path) in seen.into_iter().zip(looked) {
        let SeenIn { lines, coloured, is_too_slow, too_long, mistakes, names } = match seen {
            Ok(seen) => seen,
            Err(why) => {
                out.left_out.push((path.clone(), why));
                continue;
            }
        };
        out.files += 1;
        out.lines += lines;
        out.coloured += coloured;
        out.too_long += too_long;
        out.too_slow.extend(is_too_slow.then(|| path.clone()));
        out.misread.extend((mistakes > 0).then(|| (path.clone(), mistakes)));
        for (what, name) in names {
            found.entry(what).or_default().push(name);
        }
    }
    out.declares = found
        .into_iter()
        .map(|(what, all)| {
            let every = if is_whole { 1 } else { all.len().div_ceil(12).max(1) };
            Seen { what: what.into(), count: all.len(), some: all.into_iter().step_by(every).collect() }
        })
        .collect();
    Ok(out)
}

/// What there is to know before a language is taught.
#[derive(Debug, Clone, Serialize)]
pub struct About {
    pub name: String,
    /// How its files are read now, in a sentence.
    pub now: String,
    pub folder: PathBuf,
    /// Its folder is there already.
    pub is_begun: bool,
    /// The endings of files in the project that nothing here reads, with how many there are.
    pub unread: Vec<(String, usize)>,
    /// The program that makes a parser.wasm of a grammar's C, where the person has it.
    pub tree_sitter: Option<PathBuf>,
}

pub fn about(name: &str, languages: &Path, project: Option<&Path>) -> Result<About> {
    check_name(name)?;
    let title = super::ready::written(name);
    let now = match Lang::named(name) {
        Some(lang) if lang.pack().is_taught() => {
            format!("{title} was taught here before, and its files are read by that")
        }
        Some(lang) if lang.looks_up() => format!(
            "{title} is read here already, colours and names. Only its own tool may be named, as in 6"
        ),
        Some(_) => format!("{title} has its colours here already, and names in it go by word"),
        None if super::pack_source::known(name).is_some() => {
            format!(
                "{title} is on the app's own list, and comes by itself where a repository has files in it"
            )
        }
        None => {
            format!("nothing here reads {title}: its files are plain, and a click on a name goes by word")
        }
    };
    let unread = project.map(super::ready::unread).unwrap_or_default();
    let folder = languages.join(name);
    let tree_sitter = exact::program_here("tree-sitter", project.unwrap_or(languages));
    Ok(About { name: name.into(), now, is_begun: folder.is_dir(), folder, unread, tree_sitter })
}

/// Git's own folder, or the file that leads to one, as any disk may take its name.
fn is_gits(name: &str) -> bool {
    name.chars().filter(char::is_ascii).collect::<String>().eq_ignore_ascii_case(".git")
}

/// Copies the sample into `to`, plain files only, and nothing that tells git what to do. Their paths.
fn copied(sample: &Path, to: &Path) -> Result<Vec<String>> {
    let mut left = vec![(sample.to_path_buf(), String::new())];
    let (mut files, mut bytes) = (Vec::new(), 0);
    while let Some((folder, at)) = left.pop() {
        for entry in
            std::fs::read_dir(&folder).with_context(|| format!("{} is not there", folder.display()))?
        {
            let entry = entry?;
            let name = entry.file_name().into_string().ok().context("a file's name is no text")?;
            if is_gits(&name) {
                continue;
            }
            let (kind, path) = (entry.file_type()?, format!("{at}{name}"));
            if kind.is_dir() {
                std::fs::create_dir(to.join(&path))?;
                left.push((entry.path(), format!("{path}/")));
                continue;
            }
            ensure!(kind.is_file(), "{path} is a link: put the file itself there");
            bytes += entry.metadata()?.len();
            files.push(path.clone());
            ensure!(
                files.len() <= MOST_FILES && bytes <= MOST_BYTES,
                "it holds more than {MOST_FILES} files or {} MB: a few files are enough",
                MOST_BYTES >> 20
            );
            std::fs::copy(entry.path(), to.join(&path)).with_context(|| path.clone())?;
        }
    }
    files.sort();
    Ok(files)
}

/// How the last try of a language went.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Note {
    /// Of the folder as it was: the sha256 of all that is in it. None where that could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    why: Option<String>,
    /// Why its own tool is not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
    /// The person took it out since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    removed: bool,
}

fn notes(all: &Path) -> BTreeMap<String, Note> {
    let text = plain::bytes(&all.join(TRIED), true, MOST_BYTES).and_then(|text| String::from_utf8(text).ok());
    text.and_then(|text| toml::from_str(&text).ok()).unwrap_or_default()
}

/// Tries `languages/<name>` and, where all of it passed, reads files by it from now on.
pub fn take_up(name: &str, languages: &Path, packs: &Path) -> Result<Tried> {
    check_name(name)?;
    let dir = languages.join(name);
    let before = exact::hash_of(&dir);
    let mut out = attempt(&dir)?;
    if out.ok {
        let taught = read(&dir).map_err(|faults| anyhow::anyhow!("{}", faults[0]))?;
        if exact::hash_of(&dir)? == *before.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))? {
            if let Some(pack) = &taught.pack {
                pack::install(pack, packs)?;
            }
            // One that does not pass is not used, also where the same row did before.
            let passed = out.tool.as_ref().is_some_and(|tool| tool.ok);
            let row =
                taught.tool.as_ref().map(|(_, tool)| exact::Went { title: &taught.title, tool, passed });
            exact::keep(languages, name, row)?;
        } else {
            out.ok = false;
            out.faults.push(fault(name, "its files changed while it was tried: try it again"));
        }
    }
    let tool = out.tool.as_ref().and_then(|tool| tool.faults.first()).map(Fault::to_string);
    let mut notes = notes(languages);
    let why = out.faults.first().map(Fault::to_string);
    notes.insert(name.to_string(), Note { hash: before.ok(), why, tool, removed: false });
    notes.retain(|name, _| languages.join(name).is_dir());
    crate::remote::write_private(&languages.join(TRIED), &toml::to_string(&notes)?)?;
    Ok(out)
}

/// How a language that a person taught stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "stands")]
pub enum Stands {
    Read,
    /// What passed before is read, and its files say something else now. `why` that is not read, where it was tried.
    Other {
        why: String,
    },
    NotRead {
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub name: String,
    pub title: String,
    #[serde(flatten)]
    pub stands: Stands,
    /// It is read here by itself, and the folder names only its tool.
    pub is_only_a_tool: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<Tool>,
}

/// How it stands with the language's own tool that its folder names, or named when it passed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tool {
    /// The one that may run where a person said yes: `tally lsp`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs: Option<String>,
    /// Why the row, as it is written now, is not used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Whether something of it is used that the person had taught: how it is read, or its tool.
pub fn is_taught(name: &str, languages: &Path, packs: &Path) -> bool {
    pack::trusted_digest(&format!("{name}@{VERSION}"), packs).is_some()
        || exact::all_in(languages).iter().any(|mine| mine.language == name)
}

/// Takes a language out of the app, with its tool. The folder stays, and what it says is taken up by the next try.
pub fn remove(name: &str, languages: &Path, packs: &Path) -> Result<()> {
    check_name(name)?;
    let is_read = pack::trusted_digest(&format!("{name}@{VERSION}"), packs).is_some();
    ensure!(is_taught(name, languages, packs), "{name} was not taught here");
    exact::keep(languages, name, None)?;
    if is_read {
        pack::remove(&format!("{name}@{VERSION}"), packs)?;
    }
    let mut notes = notes(languages);
    notes.insert(
        name.into(),
        Note { hash: exact::hash_of(&languages.join(name)).ok(), why: None, tool: None, removed: true },
    );
    crate::remote::write_private(&languages.join(TRIED), &toml::to_string(&notes)?)
}

/// The languages in the person's folder, but for those that were removed from the app. Reads their files.
pub fn all(languages: &Path, packs: &Path) -> Vec<Row> {
    let Ok(entries) = std::fs::read_dir(languages) else { return Vec::new() };
    let names: BTreeSet<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    let notes = notes(languages);
    let kept = exact::all_in(languages);
    let row = |name: String| {
        let dir = languages.join(&name);
        let passed = pack::trusted_digest(&format!("{name}@{VERSION}"), packs);
        if passed.is_none() && pack::is_removed(&name, packs) {
            return None;
        }
        let read = read(&dir);
        let mine = kept.iter().find(|mine| mine.language == name);
        let note = notes.get(&name).filter(|note| note.hash == exact::hash_of(&dir).ok());
        let is_only_a_tool =
            read.as_ref().map_or(passed.is_none() && mine.is_some(), |taught| taught.pack.is_none());
        if is_only_a_tool && mine.is_none() && note.is_some_and(|note| note.removed) {
            return None;
        }
        let untried = || format!("`{CLI} packs try {name}` was not run on it as it is now");
        let row = read.as_ref().ok().and_then(|taught| Some((&taught.title, &taught.tool.as_ref()?.1)));
        let written = row.and_then(|(title, tool)| exact::which(&name, title, tool).ok());
        let is_as_kept = written.as_ref().map(|w| &w.row) == mine.map(|m| &m.row);
        let why_not = || match (&read, &written) {
            (Err(faults), _) => faults[0].to_string(),
            (_, None) => format!("{FILE} names no tool any more"),
            _ => note.and_then(|note| note.tool.clone()).unwrap_or_else(untried),
        };
        let tool = (mine.is_some() || written.is_some())
            .then(|| Tool { runs: mine.map(|mine| mine.runs.clone()), why: (!is_as_kept).then(why_not) });
        let title = match &read {
            Ok(taught) => taught.title.clone(),
            Err(_) => super::ready::written(&name),
        };
        let why = match &read {
            Err(faults) => Some(faults[0].to_string()),
            Ok(Taught { pack: Some(pack), .. }) if passed.as_ref() == Some(&pack.digest) => None,
            Ok(Taught { pack: None, .. }) if is_as_kept => None,
            Ok(_) => Some(note.and_then(|note| note.why.clone()).unwrap_or_else(untried)),
        };
        let stands = match (why, passed) {
            (None, _) => Stands::Read,
            _ if is_only_a_tool => Stands::Read,
            (Some(why), Some(_)) => Stands::Other { why },
            (Some(why), None) => Stands::NotRead { why },
        };
        Some(Row { name, title, stands, is_only_a_tool, tool })
    };
    names.into_iter().filter_map(row).collect()
}
