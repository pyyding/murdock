//! `fixtures/language_tool.py` as a language's own tool.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use murdock_core::git::Git;
use murdock_core::intel::click::{Click, Patience, Pressed};
use murdock_core::intel::exact::{self, Keeper, Limits, Says, Server, Shelf, read_servers};
use murdock_core::intel::index::Index;
use murdock_core::intel::peek::{Peeked, Spot, Why};
use murdock_core::intel::ready::Net;

/// Notes what is asked of the network, and has nothing.
#[derive(Default)]
pub struct Nothing(Mutex<Vec<String>>);

impl Nothing {
    pub fn asked(self) -> Vec<String> {
        self.0.into_inner().unwrap()
    }
}

impl Net for Nothing {
    fn get(&self, url: &str) -> anyhow::Result<Option<Vec<u8>>> {
        self.0.lock().unwrap().push(url.into());
        Ok(None)
    }

    fn reaches(&self) -> bool {
        true
    }

    fn files(&self, _: &str, _: &Path) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

/// The tool, in a folder of its own.
pub struct FakeTool {
    pub dir: tempfile::TempDir,
    /// It has the environment of the login shell, which is a real one where a test names no other in `SHELL`.
    pub asks_the_shell: bool,
}

impl FakeTool {
    pub fn new() -> FakeTool {
        let tool = FakeTool { dir: tempfile::tempdir().unwrap(), asks_the_shell: false };
        // The tool finds no program by name, so the script cannot either.
        let script =
            format!("#!{}\n{}", super::python().display(), include_str!("../fixtures/language_tool.py"));
        super::write_program(&tool.program(), &script);
        tool.does("answers");
        tool
    }

    pub fn program(&self) -> PathBuf {
        self.dir.path().join("tool")
    }

    /// Puts it in the folder `at` under that name, started as the script, with its folder before what it is given.
    pub fn is_called(&self, at: &Path, name: &str) {
        std::fs::create_dir_all(at).unwrap();
        let (program, folder) = (self.program(), self.dir.path().display());
        let script = format!("#!/bin/sh\nexec '{}' '{folder}' \"$@\"\n", program.display());
        super::write_program(&at.join(name), &script);
    }

    /// What it does with the next question.
    pub fn does(&self, what: &str) {
        std::fs::write(self.dir.path().join("does"), what).unwrap();
    }

    pub fn server(&self, most_memory_mb: u64) -> Server {
        let text = format!(
            "[[server]]\nname = 'fake'\ntitle = 'Fake'\nversion = '1'\nlicence = 'MIT'\n\
             languages = {{ typescript = 'ts' }}\nalso = {{ json = 'json' }}\nlibraries = ['libraries']\n\
             program = 'tool'\nargs = ['{}', '--listen']\ninit = '{{\"runs\":false}}'\nsettings = '{{\"tool\":{{\"types\":false}}}}'\n\
             most_memory_mb = {most_memory_mb}\nmeasured = true\nfetch = {{}}\n",
            self.dir.path().display()
        );
        read_servers(&text).unwrap().remove(0)
    }

    pub fn keeper(&self, limits: Limits) -> Keeper {
        self.keeper_of(self.server(2048), limits)
    }

    pub fn keeper_of(&self, server: Server, limits: Limits) -> Keeper {
        self.keeper_with(server, limits, |_: &Path| true)
    }

    /// The same, where `may` says whether the person said yes for a project.
    pub fn keeper_with(
        &self,
        server: Server,
        limits: Limits,
        may: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) -> Keeper {
        let (folder, asks_the_shell) = (self.dir.path().to_path_buf(), self.asks_the_shell);
        let shelf = Here { folder, asks_the_shell, may: Box::new(may) };
        Keeper::new(vec![server], shelf, self.dir.path().join("cache"), limits)
    }

    /// The process of each time it was started.
    pub fn ran(&self) -> Vec<i32> {
        let ran = std::fs::read_to_string(self.dir.path().join("ran")).unwrap_or_default();
        ran.lines().map(|pid| pid.parse().unwrap()).collect()
    }

    /// The ones that still run.
    pub fn alive(&self) -> usize {
        self.ran().into_iter().filter(|pid| is_alive(*pid)).count()
    }

    /// The processes of the programs it started.
    pub fn others(&self) -> Vec<i32> {
        let others = std::fs::read_to_string(self.dir.path().join("others")).unwrap_or_default();
        others.lines().map(|pid| pid.parse().unwrap()).collect()
    }
}

/// Whether it runs. One that ended and that nobody has waited for does not.
pub fn is_alive(pid: i32) -> bool {
    #[cfg(target_os = "linux")]
    if std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z ")) {
        return false;
    }
    // SAFETY: signal 0 only asks.
    unsafe { libc::kill(pid, 0) == 0 }
}

struct Here {
    folder: PathBuf,
    asks_the_shell: bool,
    may: Box<dyn Fn(&Path) -> bool + Send + Sync>,
}

impl Shelf for Here {
    fn folder(&self, _: &Server) -> anyhow::Result<PathBuf> {
        Ok(self.folder.clone())
    }

    fn is_here(&self, _: &Server) -> bool {
        !self.folder.join("away").exists()
    }

    fn may(&self, root: &Path) -> bool {
        (self.may)(root)
    }

    fn theirs(&self, root: &Path) -> BTreeMap<OsString, OsString> {
        if self.asks_the_shell { exact::theirs(root, false) } else { BTreeMap::new() }
    }
}

/// Whether it is so within ten seconds.
pub fn soon(is_so: impl Fn() -> bool) -> bool {
    let began = Instant::now();
    while !is_so() {
        if began.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// A login shell with that `PATH`.
pub fn shell_with(home: &Path, path: &str) {
    let shell = format!("#!/bin/sh\nfor last; do :; done\nPATH='{path}' exec /bin/sh -c \"$last\"\n");
    super::write_program(&home.join("shell"), &shell);
}

/// A click with half a minute's patience, to its end: what it finds, whether that is exact, and what it says.
pub fn clicks(git: &Git, pressed: Pressed) -> (Peeked, bool, Option<Says>) {
    let wait = Duration::from_secs(30);
    let mut click = Click::new(git.clone(), pressed, Patience { with: wait, without: wait });
    click.first();
    let mut peeked = click.whole(&Index::build(git).unwrap());
    let is_exact = peeked.found.iter().any(|d| d.why == Why::Exact);
    let says = click.says().or(peeked.tool.take());
    (peeked, is_exact, says)
}

pub fn files_of(dir: &Path, files: &[(&str, &str)]) {
    files.iter().for_each(|(path, text)| write(dir, path, text));
}

pub fn files_under(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    all.flat_map(|at| if at.is_dir() { files_under(&at) } else { vec![at] }).collect()
}

/// A file with its folders.
pub fn write(dir: &Path, path: &str, text: impl AsRef<[u8]>) {
    put(dir.join(path), text);
}

pub fn put(at: PathBuf, text: impl AsRef<[u8]>) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

/// A `.tar.gz` of one file.
pub fn tar_gz_of(path: &str, text: &str) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(text.len() as u64);
    header.set_cksum();
    tar.append_data(&mut header, path, text.as_bytes()).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

/// The place `at` of a text, as it is pressed.
pub fn spot_at(text: &str, at: usize) -> Spot {
    let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let line = text[..at].matches('\n').count() as u32 + 1;
    Spot { line, column: (at - start) as u32, text: text[start..].lines().next().unwrap().to_string() }
}
