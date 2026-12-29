//! One conversation with a tool that runs, over the Language Server Protocol. Nothing it says or fails to say holds
//! anybody up: whoever waits does so in short turns, in which it can be stopped and its memory is looked at.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::family::{Family, dies_with_us, mark};
use super::setup::Env;
use super::tool::{Complaint, Reads};
use crate::link::file_url;
use crate::text::decode;

/// How long nobody looks whether it was stopped or grew too big.
const TURN: Duration = Duration::from_millis(100);
/// How often it is looked whether the person still lets it run.
const LOOK_FOR_A_NO: Duration = Duration::from_secs(2);
/// The longest message and the longest line of a header that is read.
const MOST_SAID: usize = 64 * 1024 * 1024;
const MOST_HEADER: u64 = 8 * 1024;

/// Why it gives no answer any more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Over {
    Stopped,
    TooBig,
    Late,
    /// What it needs of the person's own is not here, in a whole sentence.
    Lacks(String),
    Ended(String),
}

/// A program that ends when anybody says so, and with this one.
pub(super) struct Leash {
    held: Mutex<Option<Family>>,
    over: std::sync::atomic::AtomicBool,
    /// Whether the person still lets it run.
    may: Box<dyn Fn() -> bool + Send + Sync>,
    looked: Mutex<Instant>,
}

/// This app ends, and starts none any more.
static IS_OVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Those that may hold one.
static ALL: Mutex<Vec<std::sync::Weak<Leash>>> = Mutex::new(Vec::new());

/// Ends every program, for good.
pub(super) fn end_all() {
    IS_OVER.store(true, std::sync::atomic::Ordering::SeqCst);
    let all = std::mem::take(&mut *ALL.lock().unwrap_or_else(|e| e.into_inner()));
    all.iter().filter_map(std::sync::Weak::upgrade).for_each(|leash| leash.end());
}

impl Leash {
    /// It is over once `may` says no.
    pub fn new(may: Box<dyn Fn() -> bool + Send + Sync>) -> Arc<Leash> {
        let (held, looked) = (Mutex::default(), Mutex::new(Instant::now()));
        let leash = Arc::new(Leash { held, over: false.into(), may, looked });
        let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|leash| leash.strong_count() > 0);
        all.push(Arc::downgrade(&leash));
        leash
    }

    /// Whether it is over, or the person took their yes back since: that is looked at now and then.
    fn is_called_off(&self) -> bool {
        let mut looked = self.looked.lock().unwrap_or_else(|e| e.into_inner());
        if looked.elapsed() >= LOOK_FOR_A_NO {
            *looked = Instant::now();
            if !(self.may)() {
                self.end();
            }
        }
        self.is_over()
    }

    pub fn is_over(&self) -> bool {
        self.over.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Whether it was still wanted. One it held before ends.
    pub fn hold(&self, child: Child) -> bool {
        let (mut held, new) = (self.held(), Family::of(child));
        if self.is_over() || IS_OVER.load(std::sync::atomic::Ordering::SeqCst) {
            new.end();
            return false;
        }
        if let Some(before) = held.replace(new) {
            before.end();
        }
        true
    }

    /// How the one it holds ended, or `None` in it while it runs. Nothing where it holds none any more.
    pub fn status(&self) -> Option<std::io::Result<Option<ExitStatus>>> {
        self.held().as_mut().map(|family| family.child().try_wait())
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<Family>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Kills it with all it started, and returns once it is gone.
    pub fn end(&self) {
        let mut held = self.held();
        self.over.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(family) = held.take() {
            family.end();
        }
    }

    /// Ends the one it holds, before another is started.
    pub fn let_go(&self) {
        if let Some(family) = self.held().take() {
            family.end();
        }
    }

    /// Starts what ends by itself, and waits for that. Whether it ended well.
    pub fn run(&self, mut cmd: Command, limit: Duration) -> Result<bool, Over> {
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        dies_with_us(&mut cmd);
        mark(&mut cmd);
        let child = cmd.spawn().map_err(|e| Over::Ended(format!("it does not start: {e}")))?;
        let end = Instant::now() + limit;
        if !self.hold(child) {
            return Err(Over::Stopped);
        }
        loop {
            if self.is_called_off() {
                return Err(Over::Stopped);
            }
            // It looks who is new.
            self.memory();
            match self.status().and_then(Result::transpose) {
                Some(status) => {
                    self.let_go();
                    return status.map(|s| s.success()).map_err(|e| Over::Ended(e.to_string()));
                }
                None if Instant::now() >= end => {
                    self.end();
                    return Err(Over::Late);
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    fn memory(&self) -> Option<u64> {
        self.held().as_mut()?.memory()
    }

    /// How it ended by itself, in words.
    fn ended(&self) -> String {
        // Its output may close a moment before it is gone.
        for _ in 0..20 {
            match self.status() {
                Some(Ok(Some(status))) => return format!("it ended by itself ({status})"),
                Some(Ok(None)) => std::thread::sleep(Duration::from_millis(5)),
                _ => break,
            }
        }
        "it stopped talking".to_string()
    }
}

/// What is started, with all that it is given: `env` is its whole environment, and it stands in `folder`.
pub(super) struct Start<'a> {
    pub program: &'a Path,
    pub args: &'a [String],
    pub env: Env,
    pub folder: &'a Path,
    pub root: &'a Path,
    pub init: Value,
    pub settings: Value,
    pub most_memory_mb: u64,
    pub settles: Duration,
    /// How libraries that are no files are read, and the folder for their texts.
    pub reads: Option<(Reads, PathBuf)>,
    pub complains: &'a [Complaint],
    /// One that does not say that it finds declarations is over at once: it is a linter, or another kind of tool.
    pub must_look_up: bool,
}

/// One place it names. `line` counts from 1, `unit` from 0 in the UTF-16 units of the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    pub file: PathBuf,
    pub line: u32,
    pub unit: u32,
}

/// What it cannot read of the project.
struct Lack {
    /// Which of the complaints it is. The first counts most.
    ix: usize,
    why: String,
    /// The work it said so of, which is over once this is.
    of: Option<String>,
}

pub(super) struct Session {
    leash: Arc<Leash>,
    to: Sender<Vec<u8>>,
    from: Receiver<Value>,
    next: i64,
    settings: Value,
    /// Work it says it is at, such as reading the project.
    busy: BTreeSet<String>,
    /// When it last said that all of it was done.
    done: Option<Instant>,
    /// When it started, where nobody measured it: it may answer before it says that it reads the project.
    began: Option<Instant>,
    settles: Duration,
    /// What was handed over, by address, with its version.
    open: BTreeMap<String, (i64, Arc<str>)>,
    most_memory_mb: u64,
    was_too_big: bool,
    reads: Option<(Reads, regex::Regex, PathBuf)>,
    complains: Vec<(regex::Regex, String)>,
    lacks: Option<Lack>,
    /// What else it said was wrong, in its own words.
    complaint: Option<String>,
    /// Why it refused the last question, in its own words.
    refused: Option<String>,
    /// The last line it wrote beside the protocol that says what went wrong.
    wrote: Arc<Mutex<Option<String>>>,
    /// Nothing is sent. It is over when all of that was read.
    writes: Option<Receiver<()>>,
}

impl Session {
    /// Starts it. The thread that calls this must live as long as the session does.
    pub fn start(start: &Start, leash: &Arc<Leash>, limit: Duration) -> Result<Session, Over> {
        let failed = |e: anyhow::Error| Over::Ended(format!("{e:#}"));
        let reads = start
            .reads
            .clone()
            .map(|(reads, into)| regex::Regex::new(&reads.address).map(|address| (reads, address, into)));
        let reads = reads.transpose().context("how it reads libraries").map_err(failed)?;
        let complains = start.complains.iter().map(|c| Ok((regex::Regex::new(&c.says)?, c.means.clone())));
        let complains = complains.collect::<Result<_>>().context("what it says").map_err(failed)?;
        let mut cmd = Command::new(start.program);
        cmd.args(start.args)
            .current_dir(start.folder)
            .env_clear()
            .envs(&start.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        dies_with_us(&mut cmd);
        mark(&mut cmd);
        let mut child = cmd.spawn().context("it did not start").map_err(failed)?;
        let (input, output, errors) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        if !leash.hold(child) {
            return Err(Over::Stopped);
        }
        let (Some(mut input), Some(output)) = (input, output) else { return Err(Over::Stopped) };
        let (to, written) = channel::<Vec<u8>>();
        let (heard, from) = sync_channel(256);
        let threads = crate::work::try_spawn("exact-write", move || {
            // One that does not read holds up this thread alone.
            while let Ok(bytes) = written.recv() {
                if input.write_all(&bytes).and_then(|()| input.flush()).is_err() {
                    break;
                }
            }
        })
        .and_then(|_| crate::work::try_spawn("exact-read", move || listen(BufReader::new(output), &heard)));
        threads.context("no thread for it").map_err(failed)?;
        let wrote = Arc::<Mutex<Option<String>>>::default();
        let mut writes = None;
        if let Some(errors) = errors {
            let wrote = wrote.clone();
            let (until, is_read) = channel::<()>();
            writes = Some(is_read);
            // One whose errors nobody reads would stand still.
            crate::work::try_spawn("exact-errors", move || {
                keep_the_worst(BufReader::new(errors), &wrote);
                drop(until);
            })
            .context("no thread for it")
            .map_err(failed)?;
        }
        let mut s = Session {
            leash: leash.clone(),
            to,
            from,
            next: 0,
            settings: start.settings.clone(),
            busy: BTreeSet::new(),
            done: None,
            began: None,
            settles: start.settles,
            open: BTreeMap::new(),
            most_memory_mb: start.most_memory_mb,
            was_too_big: false,
            reads,
            complains,
            lacks: None,
            complaint: None,
            refused: None,
            wrote,
            writes,
        };
        let root = file_url(start.root);
        let name = start.root.file_name().unwrap_or_default().to_string_lossy();
        let hello = json!({
            "processId": std::process::id(),
            "rootUri": root,
            "workspaceFolders": [{ "uri": root, "name": name }],
            "initializationOptions": start.init,
            "capabilities": {
                "general": { "positionEncodings": ["utf-16"] },
                "window": { "workDoneProgress": true },
                "workspace": { "configuration": true, "workspaceFolders": true },
                "textDocument": { "definition": { "linkSupport": true }, "synchronization": {} },
            },
        });
        match s.ask("initialize", hello, Instant::now() + limit)? {
            Ok(said) if start.must_look_up && !finds(&said) => {
                return Err(Over::Ended("it says that it does not look up declarations".into()));
            }
            Ok(_) => s.tell("initialized", json!({})),
            Err(e) => return Err(Over::Ended(format!("it does not start: {}", words_of(&e)))),
        }
        s.began = start.must_look_up.then(Instant::now);
        Ok(s)
    }

    /// Makes `texts` all that is handed over: each a file, the protocol's name for its language and its text.
    pub fn hand_over(&mut self, texts: &[(PathBuf, String, Arc<str>)]) {
        let wanted: BTreeMap<String, _> = texts.iter().map(|t| (file_url(&t.0), t)).collect();
        let gone: Vec<String> = self.open.keys().filter(|u| !wanted.contains_key(*u)).cloned().collect();
        for uri in gone {
            self.open.remove(&uri);
            self.tell("textDocument/didClose", json!({ "textDocument": { "uri": uri } }));
        }
        for (uri, (_, language, text)) in wanted {
            let version = match self.open.get(&uri) {
                Some((_, held)) if held == text => continue,
                Some((version, _)) => version + 1,
                None => 1,
            };
            if version == 1 {
                let document = json!({ "uri": uri, "languageId": language, "version": 1, "text": &**text });
                self.tell("textDocument/didOpen", json!({ "textDocument": document }));
            } else {
                let document = json!({ "uri": uri, "version": version });
                let whole = json!([{ "text": &**text }]);
                let change = json!({ "textDocument": document, "contentChanges": whole });
                self.tell("textDocument/didChange", change);
            }
            self.open.insert(uri, (version, text.clone()));
        }
    }

    /// Files on disk that are new, are others or are gone. `reads_anew`: it reads the project again for one of them, and
    /// says again what it cannot. Of a source file it does not.
    pub fn tell_changed(&mut self, changed: &[(PathBuf, Change)], reads_anew: bool) {
        if !changed.is_empty() {
            self.lacks.take_if(|lack| reads_anew && lack.of.is_none());
            let all = changed.iter().map(|(path, how)| json!({ "uri": file_url(path), "type": *how as u8 }));
            self.tell("workspace/didChangeWatchedFiles", json!({ "changes": all.collect::<Vec<_>>() }));
        }
    }

    /// Where the name at a line, from 1, and a UTF-16 unit of it, from 0, is declared. One it refuses is empty.
    pub fn definition(&mut self, at: &Place, end: Instant) -> Result<Vec<Place>, Over> {
        let mut said = self.ask_at("textDocument/definition", at, end)?;
        for _ in 0..ASKED_AGAIN {
            if !said.as_ref().is_err_and(|e| is_to_be_asked_again(e)) {
                break;
            }
            self.wait(end)?;
            said = self.ask_at("textDocument/definition", at, end)?;
        }
        let real = |e: &String| (!is_to_be_asked_again(e)).then(|| words_of(e));
        // What it refused while it still read the project counts no more once it answers.
        self.refused = said.as_ref().err().and_then(real);
        let said = said.unwrap_or_default();
        let mut out = Vec::new();
        for (address, line, unit) in places(&said) {
            let file = match address.strip_prefix("file://") {
                Some(path) => Some(PathBuf::from(decode(path))),
                None => self.library(&address, end)?,
            };
            out.extend(file.map(|file| Place { file, line, unit }));
        }
        Ok(out)
    }

    /// The text of a library that is at `address`, as a file: `PACKAGE@VERSION/FOLDER/NAME.ENDING` in the folder for them.
    fn library(&mut self, address: &str, end: Instant) -> Result<Option<PathBuf>, Over> {
        let Some((reads, pattern, into)) = &self.reads else { return Ok(None) };
        let Some(said) = pattern.captures(address) else { return Ok(None) };
        let part = |name: &str| PathBuf::from(decode(said.name(name).map_or("", |m| m.as_str())));
        let folder = part("folder").to_string_lossy().replace('.', "/");
        let name = format!("{}.{}", part("file").display(), reads.ending);
        let mut package = part("package").into_os_string();
        if said.name("version").is_some() {
            package.push("@");
            package.push(part("version"));
        }
        let rel = Path::new(&package).join(folder).join(name);
        // It is made of names that come out of the project.
        if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return Ok(None);
        }
        let (method, file) = (reads.method.clone(), into.join(rel));
        let text = self.ask(&method, json!({ "uri": address }), end)?.unwrap_or_default();
        let Some(text) = text.as_str().filter(|text| !text.is_empty()) else { return Ok(None) };
        if std::fs::read_to_string(&file).is_ok_and(|had| had == text) {
            return Ok(Some(file));
        }
        let wrote = crate::remote::write_private(&file, text);
        Ok(wrote.is_ok().then_some(file))
    }

    /// What it says of the name there, in words.
    pub fn says(&mut self, at: &Place, end: Instant) -> Result<String, Over> {
        let said = self.ask_at("textDocument/hover", at, end)?.unwrap_or_default();
        let one = |v: &Value| v.as_str().or_else(|| v["value"].as_str()).map(str::to_string);
        let all = match &said["contents"] {
            Value::Array(all) => all.iter().filter_map(one).collect(),
            only => Vec::from_iter(one(only)),
        };
        Ok(all.join("\n"))
    }

    fn ask_at(&mut self, method: &str, at: &Place, end: Instant) -> Result<Result<Value, String>, Over> {
        let position = json!({ "line": at.line.saturating_sub(1), "character": at.unit });
        self.ask(method, json!({ "textDocument": { "uri": file_url(&at.file) }, "position": position }), end)
    }

    /// Whether it is still at work, such as reading the project, or was until now: what it does not know yet it may
    /// know then.
    pub fn is_busy(&self) -> bool {
        let since = |at: Option<Instant>| at.is_some_and(|at| at.elapsed() < self.settles);
        !self.busy.is_empty() || since(self.done) || since(self.began) && self.complaint().is_none()
    }

    /// Why it does not know the whole project, where it said so: a sentence for a person.
    pub fn lacks(&self) -> Option<&str> {
        self.lacks.as_ref().map(|lack| lack.why.as_str())
    }

    /// What it said was wrong and nobody here has words for.
    pub fn complaint(&self) -> Option<&str> {
        self.refused.as_deref().or(self.complaint.as_deref())
    }

    /// How it ended by itself, with its own last words.
    fn ended(&self) -> String {
        let how = self.leash.ended();
        // They come by another way than its end. A program it leaves behind may hold that open.
        let _ = self.writes.as_ref().map(|writes| writes.recv_timeout(Duration::from_millis(500)));
        let wrote = self.wrote.lock().unwrap_or_else(|e| e.into_inner()).clone();
        wrote.map_or(how.clone(), |wrote| format!("{how}. It says “{wrote}”"))
    }

    /// Whether it does, in what it `said` of that work.
    fn complains_of(&mut self, said: &str, of: Option<&str>) -> bool {
        let found = self.complains.iter().enumerate().find_map(|(ix, (says, means))| {
            let found = says.captures(said)?;
            // Of a pattern with more ways to say it, the one that was used.
            let version = found.iter().skip(1).flatten().next().map_or("", |m| m.as_str());
            Some(Lack { ix, why: means.replace("{}", version), of: of.map(str::to_string) })
        });
        let is_one = found.is_some();
        if let Some(found) = found.filter(|found| self.lacks.as_ref().is_none_or(|had| found.ix < had.ix)) {
            self.lacks = Some(found);
        }
        is_one
    }

    /// Waits a moment, no longer than it is at work.
    pub fn wait(&mut self, end: Instant) -> Result<(), Over> {
        self.hear(None, end.min(Instant::now() + 2 * TURN))?;
        if Instant::now() < end { Ok(()) } else { Err(Over::Late) }
    }

    /// Reads what it said while nobody asked, and looks at its memory.
    pub fn look(&mut self) -> Result<(), Over> {
        self.hear(None, Instant::now()).map(drop)
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.say(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Where it does not listen any more, that is seen when it is heard.
    fn say(&mut self, message: Value) {
        let body = message.to_string();
        let _ = self.to.send(format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes());
    }

    /// Its answer, or its reason for giving none.
    fn ask(&mut self, method: &str, params: Value, end: Instant) -> Result<Result<Value, String>, Over> {
        self.next += 1;
        let id = self.next;
        self.say(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        self.hear(Some(id), end)?.ok_or(Over::Late)
    }

    /// Hears it out until it answers `id`, or until `end`. With no `id`, no longer than it is busy.
    fn hear(&mut self, id: Option<i64>, end: Instant) -> Result<Option<Result<Value, String>>, Over> {
        loop {
            if self.leash.is_called_off() {
                return Err(Over::Stopped);
            }
            // A program that is just being started has all the memory of the one that starts it, for a moment.
            let is_too_big = self.leash.memory().is_some_and(|mb| mb > self.most_memory_mb);
            if std::mem::replace(&mut self.was_too_big, is_too_big) && is_too_big {
                return Err(Over::TooBig);
            }
            let turn = Instant::now() + TURN;
            loop {
                let left = end.min(turn).saturating_duration_since(Instant::now());
                match self.from.recv_timeout(left) {
                    Ok(message) => {
                        let was_busy = !self.busy.is_empty();
                        if let Some(answer) = self.heard(message, id) {
                            return Ok(Some(answer));
                        }
                        if id.is_none() && was_busy && self.busy.is_empty() {
                            return Ok(None);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) if self.leash.is_over() => return Err(Over::Stopped),
                    Err(RecvTimeoutError::Disconnected) => return Err(Over::Ended(self.ended())),
                }
                // One that never stops talking is looked at all the same.
                if Instant::now() >= turn {
                    break;
                }
            }
            if Instant::now() >= end {
                return Ok(None);
            }
        }
    }

    fn heard(&mut self, mut message: Value, id: Option<i64>) -> Option<Result<Value, String>> {
        let Some(method) = message.get("method").and_then(Value::as_str).map(str::to_string) else {
            if id.is_none() || message.get("id").and_then(Value::as_i64) != id {
                return None;
            }
            return Some(match message.get("error").filter(|e| !e.is_null()) {
                Some(error) => Err(error.to_string()),
                None => Ok(message.get_mut("result").map(Value::take).unwrap_or_default()),
            });
        };
        let params = message.get("params").cloned().unwrap_or_default();
        if method.starts_with("window/") {
            let said = params["message"].as_str().unwrap_or_default();
            // 1 is an error in the protocol. What it only logs is for its makers, and it may work all the same.
            let is_for_a_person =
                method.starts_with("window/showMessage") && params["type"].as_u64() == Some(1);
            if !self.complains_of(said, None) && is_for_a_person && !said.trim().is_empty() {
                self.complaint = Some(shortly(said));
            }
        }
        if let Some(id) = message.get("id").filter(|id| !id.is_null()).cloned() {
            let result = match method.as_str() {
                "workspace/configuration" => {
                    let items = params["items"].as_array().cloned().unwrap_or_default();
                    items.iter().map(|i| self.setting(i["section"].as_str().unwrap_or_default())).collect()
                }
                "workspace/applyEdit" => json!({ "applied": false }),
                _ => Value::Null,
            };
            self.say(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        } else if method == "$/progress" {
            let token = params["token"].to_string();
            let said = |key: &str| params["value"][key].as_str().unwrap_or_default();
            let is_complaint =
                self.complains_of(&format!("{} {}", said("title"), said("message")), Some(&token));
            match params["value"]["kind"].as_str() {
                // Go's says so for good.
                Some("begin") if is_complaint => {}
                Some("begin") => _ = self.busy.insert(token),
                Some("end") => {
                    self.lacks.take_if(|lack| lack.of.as_ref() == Some(&token));
                    let was_last = self.busy.remove(&token) && self.busy.is_empty();
                    self.done = was_last.then(Instant::now).or(self.done);
                }
                _ => {}
            }
        }
        None
    }

    fn setting(&self, section: &str) -> Value {
        section.split('.').filter(|s| !s.is_empty()).fold(self.settings.clone(), |at, key| at[key].clone())
    }
}

/// Whether it says that it finds declarations.
fn finds(said: &Value) -> bool {
    !matches!(said["capabilities"]["definitionProvider"], Value::Null | Value::Bool(false))
}

/// The most of a tool's own words that a card has room for.
const MOST_WORDS: usize = 240;

fn shortly(said: &str) -> String {
    let said = crate::text::one_line(said.lines().find(|line| !line.trim().is_empty()).unwrap_or_default());
    let said = said.trim();
    match said.char_indices().nth(MOST_WORDS) {
        Some((at, _)) => {
            let whole = said[..at].rsplit_once(' ').map_or(&said[..at], |(words, _)| words);
            format!("{}…", whole.trim_end_matches([' ', ',', ';', ':', '.']))
        }
        None => said.to_string(),
    }
}

/// How often a question is asked again that a tool had no time for.
const ASKED_AGAIN: usize = 5;

/// By the protocol's numbers: it was cancelled, or its files changed meanwhile. That says nothing of the project.
fn is_to_be_asked_again(error: &str) -> bool {
    let error: Value = serde_json::from_str(error).unwrap_or_default();
    matches!(error["code"].as_i64(), Some(-32802..=-32800))
}

/// What an error of the protocol says: its message, where it has one.
fn words_of(error: &str) -> String {
    let value: Value = serde_json::from_str(error).unwrap_or_default();
    shortly(value["message"].as_str().unwrap_or(error))
}

/// Reads what it writes beside the protocol, and keeps the last line that names an error, or else the last one.
fn keep_the_worst(mut from: impl BufRead, to: &Mutex<Option<String>>) {
    let mut has_error = false;
    loop {
        let mut line = Vec::new();
        match from.by_ref().take(MOST_HEADER).read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
        let line = shortly(&String::from_utf8_lossy(&line));
        let is_error = line.to_lowercase().contains("error");
        if !line.is_empty() && (is_error || !has_error) {
            has_error |= is_error;
            *to.lock().unwrap_or_else(|e| e.into_inner()) = Some(line);
        }
    }
}

/// The protocol's numbers for what happened to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    New = 1,
    Other = 2,
    Gone = 3,
}

/// The address, the line from 1 and the unit of each.
fn places(value: &Value) -> Vec<(String, u32, u32)> {
    let all = match value {
        Value::Array(all) => all.as_slice(),
        Value::Null => &[],
        one => std::slice::from_ref(one),
    };
    all.iter()
        .filter_map(|v| {
            let uri = v.get("targetUri").or_else(|| v.get("uri"))?.as_str()?;
            let start = &v.get("targetSelectionRange").or_else(|| v.get("range"))?["start"];
            let number = |key: &str| u32::try_from(start[key].as_u64()?).ok();
            Some((uri.to_string(), number("line")?.checked_add(1)?, number("character")?))
        })
        .collect()
}

/// Hands on what it answers and asks, and what it says of its progress and to the person, until it says something that is no message.
fn listen(mut from: impl BufRead, to: &SyncSender<Value>) {
    while let Ok(Some(message)) = read(&mut from) {
        let method = message.get("method").and_then(Value::as_str);
        let matters = method.is_none_or(|m| {
            matches!(m, "$/progress" | "window/showMessage" | "window/logMessage")
                || message.get("id").is_some()
        });
        if matters && to.send(message).is_err() {
            break;
        }
    }
}

fn read(from: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length: Option<usize> = None;
    loop {
        let mut line = Vec::new();
        let read = from.by_ref().take(MOST_HEADER).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let line = String::from_utf8_lossy(&line);
        let line = line.trim();
        if line.is_empty() {
            let Some(length) = length else { continue };
            anyhow::ensure!(length <= MOST_SAID, "a message of {length} bytes");
            let mut body = Vec::new();
            from.by_ref().take(length as u64).read_to_end(&mut body)?;
            anyhow::ensure!(body.len() == length, "a message that was cut");
            return Ok(Some(serde_json::from_slice(&body)?));
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_leads_back_to_its_file() {
        for path in ["/a b/@scope/[id].tsx", "/ä/日本/100%.ts", "/a/%41.ts", "/plain/file.ts"] {
            let address = file_url(Path::new(path));
            assert!(address.is_ascii(), "{address}");
            assert_eq!(PathBuf::from(decode(address.strip_prefix("file://").unwrap())), Path::new(path));
        }
        assert_eq!(decode("/a%zz%4"), "/a%zz%4");
    }

    #[test]
    fn a_message_is_read_past_what_is_none_and_no_length_is_believed() {
        let mut said =
            &b"running 1 test\n\nContent-Length: 2\r\nX: y\r\n\r\n{}Content-Length: 4\r\n\r\n{}"[..];
        assert_eq!(read(&mut said).unwrap(), Some(json!({})));
        assert!(read(&mut said).is_err(), "it was cut");
        assert!(read(&mut &b"Content-Length: 99999999999999\r\n\r\n{}"[..]).is_err());
        assert_eq!(read(&mut &b"Content-Length: -4\r\n\r\n"[..]).unwrap(), None);
    }
}
