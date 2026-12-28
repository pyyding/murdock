use anyhow::Context as _;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub link: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub parent: String,
    pub worktree: PathBuf,
    pub branch: String,
    pub created: String,
    pub updated: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Built {
    pub branch: String,
    pub thread: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Branch {
    common: PathBuf,
    name: String,
}

#[derive(Debug, Default, Clone)]
pub struct Threads {
    by: HashMap<Branch, Vec<Thread>>,
}

struct Rows(HashMap<String, Row>);

impl Rows {
    fn owner<'a>(&'a self, id: &'a str) -> &'a str {
        let mut at = id;
        for _ in 0..64 {
            let Some(row) = self.0.get(at) else { break };
            let Some(parent) = self.0.get(&row.parent) else { break };
            if parent.worktree != row.worktree {
                break;
            }
            at = &parent.id;
        }
        at
    }

    fn seen(&self, id: &str) -> Claim {
        Claim::Seen(self.0.get(id).map_or(0, |r| seconds(&r.updated)))
    }
}

/// The address by which T3 Code opens a thread, escaped as T3 does it: an id may hold `:` and `%3A`.
fn link(env: &str, id: &str) -> String {
    let part = |s: &str| murdock_http::urlencode(s).replace('.', "%2E").replace('~', "%7E");
    format!("t3code://threads/{}/{}", part(env), part(id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Claim {
    Seen(i64),
    Made(i64),
}

#[derive(Default)]
struct Claims(HashMap<Branch, HashMap<String, Claim>>);

impl Claims {
    fn add(&mut self, common: &Path, branch: String, thread: &str, claim: Claim) {
        let key = Branch { common: common.to_path_buf(), name: branch };
        let at = self.0.entry(key).or_default().entry(thread.to_string()).or_insert(claim);
        *at = (*at).max(claim);
    }

    fn newest_first(self, rows: &Rows, env: &str) -> HashMap<Branch, Vec<Thread>> {
        self.0
            .into_iter()
            .map(|(branch, threads)| {
                let mut v: Vec<(Claim, Thread)> = threads
                    .into_iter()
                    .filter_map(|(id, claim)| {
                        let r = rows.0.get(&id)?;
                        let thread = Thread { link: link(env, &id), title: r.title.clone(), id };
                        Some((claim, thread))
                    })
                    .collect();
                v.sort_by(|(a, at), (b, bt)| b.cmp(a).then_with(|| at.id.cmp(&bt.id)));
                (branch, v.into_iter().map(|(_, t)| t).collect())
            })
            .collect()
    }
}

const QUERY: &str = "select thread_id, title, \
    coalesce(json_extract(payload_json, '$.lineage.parentThreadId'), ''), \
    coalesce(json_extract(payload_json, '$.worktreePath'), ''), \
    coalesce(json_extract(payload_json, '$.branch'), ''), \
    created_at, updated_at \
    from orchestration_v2_projection_threads where deleted_at is null";

fn seconds(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso).map_or(0, |t| t.timestamp())
}

impl Threads {
    pub fn load(commons: impl IntoIterator<Item = PathBuf>) -> Self {
        // What T3 Code left behind when it was removed names threads nobody can open or write to.
        let Some(home) = crate::brand::home().filter(|_| installed()) else { return Self::default() };
        Self::load_from(&home.join(".t3/userdata"), commons)
    }

    pub fn load_from(userdata: &Path, commons: impl IntoIterator<Item = PathBuf>) -> Self {
        let db = userdata.join("statev2.sqlite");
        let Ok(env) = std::fs::read_to_string(userdata.join("environment-id")) else {
            return Self::default();
        };
        if !db.is_file() {
            return Self::default();
        }
        let out = crate::trace::timed("t3 threads", || {
            Command::new("sqlite3")
                .args(["-readonly", "-batch", "-noheader", "-separator", "\u{1f}", "-newline", "\u{1e}"])
                .arg(&db)
                .arg(QUERY)
                .output()
        });
        let rows = match out {
            Ok(o) if o.status.success() => parse(&String::from_utf8_lossy(&o.stdout)),
            Ok(o) => {
                tracing::debug!(target: "murdock::t3", "sqlite3: {}", String::from_utf8_lossy(&o.stderr).trim());
                return Self::default();
            }
            Err(e) => {
                tracing::debug!(target: "murdock::t3", "sqlite3: {e}");
                return Self::default();
            }
        };
        Self::from_parts(env.trim(), rows, commons)
    }

    pub fn from_parts(
        env: &str,
        rows: impl IntoIterator<Item = Row>,
        commons: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let rows = Rows(rows.into_iter().filter(|r| !r.id.is_empty()).map(|r| (r.id.clone(), r)).collect());
        let mut commons: Vec<PathBuf> = commons.into_iter().map(|c| c.canonicalize().unwrap_or(c)).collect();
        let mut claims = Claims::default();
        let mut trees: HashMap<&Path, Vec<&Row>> = HashMap::new();
        for r in rows.0.values().filter(|r| !r.worktree.as_os_str().is_empty()) {
            trees.entry(r.worktree.as_path()).or_default().push(r);
        }
        for (tree, in_tree) in trees {
            let Some(at) = checkout_of(tree) else { continue };
            commons.push(at.common.clone());
            let mut owners: Vec<&Row> =
                in_tree.iter().copied().filter(|r| rows.owner(&r.id) == r.id).collect();
            owners.sort_by(|a, b| (seconds(&a.created), &a.id).cmp(&(seconds(&b.created), &b.id)));
            let Some(newest) = owners.last() else { continue };
            let reflog = crate::git::layout::reflog(&at.git_dir, "HEAD").unwrap_or_default();
            for c in committed_on(&reflog, at.head.as_deref()) {
                let owner = owners.iter().rev().find(|o| seconds(&o.created) <= c.at).unwrap_or(&owners[0]);
                claims.add(&at.common, c.branch, &owner.id, Claim::Made(c.at));
            }
            for r in in_tree.iter().filter(|r| !r.branch.is_empty()) {
                let owner = rows.owner(&r.id);
                claims.add(&at.common, r.branch.clone(), owner, rows.seen(owner));
            }
            if let Some(head) = at.head {
                claims.add(&at.common, head, &newest.id, rows.seen(&newest.id));
            }
        }
        commons.sort();
        commons.dedup();
        for common in commons {
            for b in read_built(&common) {
                claims.add(&common, b.branch, rows.owner(&b.thread), Claim::Made(b.at));
            }
        }
        Self { by: claims.newest_first(&rows, env) }
    }

    pub fn of(&self, common_dir: &Path, branch: &str) -> &[Thread] {
        let common = common_dir.canonicalize().unwrap_or_else(|_| common_dir.to_path_buf());
        let key = Branch { common, name: branch.to_string() };
        self.by.get(&key).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn newest(&self, common_dir: &Path, branch: &str) -> Option<&Thread> {
        self.of(common_dir, branch).first()
    }

    pub fn is_empty(&self) -> bool {
        self.by.is_empty()
    }
}

fn parse(text: &str) -> Vec<Row> {
    text.split('\u{1e}')
        .filter_map(|row| {
            let mut f = row.trim_start_matches('\n').split('\u{1f}');
            let mut next = || f.next().map(str::to_string);
            Some(Row {
                id: next()?,
                title: next()?,
                parent: next()?,
                worktree: PathBuf::from(next()?),
                branch: next()?,
                created: next()?,
                updated: next()?,
            })
        })
        .collect()
}

pub const THREAD_ENV: &str = "T3CODE_THREAD_ID";

fn slug_file(dir: &Path, branch: &str) -> PathBuf {
    let slug: String =
        branch.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    dir.join(format!("{slug}-{:08x}.json", crate::text::fnv(branch) as u32))
}

fn built_dir(common: &Path) -> PathBuf {
    common.join(crate::brand::ID).join("t3").join("built")
}

pub fn record_built(common: &Path, branch: &str, thread: &str) -> anyhow::Result<()> {
    let at = chrono::Utc::now().timestamp();
    let built = Built { branch: branch.into(), thread: thread.into(), at };
    crate::disk::write_whole(&slug_file(&built_dir(common), branch), &serde_json::to_vec(&built)?)
}

fn read_built(common: &Path) -> Vec<Built> {
    let Ok(dir) = std::fs::read_dir(built_dir(common)) else { return Vec::new() };
    dir.flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct Commit {
    branch: String,
    at: i64,
}

struct ReflogLine<'a> {
    at: i64,
    msg: &'a str,
}

impl<'a> ReflogLine<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let (who, msg) = line.split_once('\t')?;
        let at = who.rsplit(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        Some(Self { at, msg })
    }
}

enum On {
    Unnamed,
    Detached,
    Branch(String),
}

impl On {
    fn to(name: &str) -> Self {
        let object_id = (name.len() == 40 || name.len() == 64) && name.bytes().all(|c| c.is_ascii_hexdigit());
        if object_id { On::Detached } else { On::Branch(name.to_string()) }
    }
}

#[derive(Default)]
struct Unnamed {
    commits: Vec<i64>,
    rebasing: bool,
}

impl Unnamed {
    fn name(&mut self, branch: &str, made: &mut Vec<Commit>) {
        made.extend(self.commits.drain(..).map(|at| Commit { branch: branch.to_string(), at }));
    }
}

struct Walk {
    on: On,
    unnamed: Unnamed,
    made: Vec<Commit>,
}

impl Walk {
    fn name_unnamed(&mut self, branch: &str) {
        if matches!(self.on, On::Unnamed) {
            self.unnamed.name(branch, &mut self.made);
        }
    }

    fn read(&mut self, ReflogLine { at, msg }: ReflogLine) {
        if let Some((from, into)) =
            msg.strip_prefix("checkout: moving from ").and_then(|r| r.split_once(" to "))
        {
            self.name_unnamed(from);
            self.on = On::to(into.trim());
        } else if let Some((old, new)) =
            msg.strip_prefix("Branch: renamed refs/heads/").and_then(|r| r.split_once(" to refs/heads/"))
        {
            self.rename(old, new.trim());
        } else if msg.starts_with("rebase") && msg.contains("(start)") {
            self.unnamed.rebasing = matches!(self.on, On::Unnamed);
            self.on = On::Detached;
        } else if let Some(b) = msg.split_once(": returning to refs/heads/").map(|(_, b)| b.trim()) {
            if self.unnamed.rebasing {
                self.unnamed.name(b, &mut self.made);
                self.unnamed.rebasing = false;
            }
            self.on = On::to(b);
        } else if makes_a_commit(msg) {
            match &self.on {
                On::Branch(b) => self.made.push(Commit { branch: b.clone(), at }),
                On::Unnamed => self.unnamed.commits.push(at),
                On::Detached => {}
            }
        }
    }

    fn rename(&mut self, old: &str, new: &str) {
        self.name_unnamed(old);
        for c in self.made.iter_mut().filter(|c| c.branch == old) {
            c.branch = new.to_string();
        }
        if matches!(&self.on, On::Unnamed) || matches!(&self.on, On::Branch(b) if b == old) {
            self.on = On::Branch(new.to_string());
        }
    }
}

fn makes_a_commit(msg: &str) -> bool {
    ["commit", "merge ", "cherry-pick", "revert"].iter().any(|p| msg.starts_with(p))
        && !msg.ends_with(": Fast-forward")
}

fn committed_on(reflog: &str, head: Option<&str>) -> Vec<Commit> {
    let mut walk = Walk { on: On::Unnamed, unnamed: Unnamed::default(), made: Vec::new() };
    for line in reflog.lines().filter_map(ReflogLine::parse) {
        walk.read(line);
    }
    if let Some(head) = head {
        walk.name_unnamed(head);
    }
    walk.made
}

fn cli() -> anyhow::Result<PathBuf> {
    let home = crate::brand::home().with_context(crate::brand::no_home)?;
    let cli = home.join(".t3/bin/t3");
    anyhow::ensure!(cli.is_file(), "T3 Code's `t3` command is not at {}: open T3 Code once", cli.display());
    if let Some(app) = std::fs::read_to_string(&cli).ok().as_deref().and_then(app_of) {
        anyhow::ensure!(app.exists(), "T3 Code is gone from {}", app.display());
    }
    Ok(cli)
}

/// The app that T3 Code's launcher starts, from its line `app='PATH'`: the launcher stays when the app
/// is deleted.
fn app_of(launcher: &str) -> Option<PathBuf> {
    let quoted = launcher.lines().find_map(|l| l.strip_prefix("app='")?.strip_suffix('\''))?;
    Some(PathBuf::from(quoted.replace(r#"'"'"'"#, "'")))
}

pub fn installed() -> bool {
    cli().is_ok()
}

/// A message T3 Code did not say it took.
#[derive(Debug)]
pub enum Unsent {
    /// Nothing was sent, so the work can be done elsewhere.
    Refused(anyhow::Error),
    /// The thread may have it: doing the work elsewhere too could do it twice.
    Unsure(anyhow::Error),
}

/// Asks for the thread first. Where T3 Code does not answer that, nothing has been sent; once the
/// message is on its way, no failure proves that it did not arrive.
pub fn send(id: &str, message: &str) -> Result<(), Unsent> {
    let cli = cli().map_err(Unsent::Refused)?;
    answers(&cli, id).map_err(Unsent::Refused)?;
    let out = crate::trace::timed("t3 thread send", || {
        Command::new(&cli).args(["thread", "send", id, message]).output()
    })
    .map_err(|e| Unsent::Refused(e.into()))?;
    if !out.status.success() {
        let why = reason(&out.stderr);
        return Err(Unsent::Unsure(anyhow::anyhow!("T3 Code did not say it took the message: {why}")));
    }
    Ok(())
}

fn answers(cli: &Path, id: &str) -> anyhow::Result<()> {
    let out = crate::trace::timed("t3 thread show", || {
        Command::new(cli).args(["thread", "show", "--json", id]).output()
    })?;
    anyhow::ensure!(out.status.success(), "T3 Code did not answer: {}", reason(&out.stderr));
    Ok(())
}

fn reason(stderr: &[u8]) -> String {
    match String::from_utf8_lossy(stderr).split_whitespace().collect::<Vec<_>>().join(" ") {
        said if said.is_empty() => "no reason given".into(),
        said => said,
    }
}

const TURN_GIVE_UP: std::time::Duration = std::time::Duration::from_secs(3 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waited {
    Replied(String),
    Asking(String),
}

pub fn send_wait(id: &str, message: &str) -> anyhow::Result<Waited> {
    send_wait_through(Command::new(cli()?), id, message)
}

fn send_wait_through(mut t3: Command, id: &str, message: &str) -> anyhow::Result<Waited> {
    let mut child = t3
        .args(["thread", "send", "--wait", id, "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let fed = feed(child.stdin.take(), message.to_string());
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = crate::trace::timed("t3 thread send --wait", || wait_for_turn(&mut child))?;
    let _ = fed.join();
    turn_ended(status.code(), &stdout.join().unwrap_or_default(), &stderr.join().unwrap_or_default())
}

fn feed(stdin: Option<std::process::ChildStdin>, message: String) -> std::thread::JoinHandle<()> {
    crate::work::spawn("t3", move || {
        use std::io::Write;
        if let Some(mut s) = stdin {
            let _ = s.write_all(message.as_bytes());
        }
    })
}

fn drain(pipe: Option<impl std::io::Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    crate::work::spawn("t3", move || {
        let mut out = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut out);
        }
        out
    })
}

fn wait_for_turn(child: &mut std::process::Child) -> anyhow::Result<std::process::ExitStatus> {
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if started.elapsed() > TURN_GIVE_UP {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!(
                "the thread's turn has not finished after {} hours; it is still in T3",
                TURN_GIVE_UP.as_secs() / 3600
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

fn turn_ended(code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> anyhow::Result<Waited> {
    let said = String::from_utf8_lossy(stdout).trim().to_string();
    match code {
        Some(0) => Ok(Waited::Replied(said)),
        Some(2) if !said.is_empty() => Ok(Waited::Asking(said)),
        _ => {
            let err = String::from_utf8_lossy(stderr);
            let err = err.trim();
            anyhow::bail!("the thread's turn failed: {}", if err.is_empty() { said.as_str() } else { err })
        }
    }
}

pub const RESOLVE_PROMPT: &str = include_str!("resolve.md");

#[derive(Debug, Clone)]
pub struct Resolve {
    pub branch: String,
    pub onto: String,
    pub onto_tip: String,
    pub worktree: PathBuf,
    pub target: String,
}

impl Resolve {
    pub fn prompt(&self) -> String {
        RESOLVE_PROMPT
            .replace("{branch}", &self.branch)
            .replace("{onto_tip}", &self.onto_tip)
            .replace("{onto}", &self.onto)
            .replace("{worktree}", &self.worktree.display().to_string())
            .replace("{target}", &self.target)
    }
}

struct Checkout {
    git_dir: PathBuf,
    common: PathBuf,
    head: Option<String>,
}

fn checkout_of(worktree: &Path) -> Option<Checkout> {
    let dot_git = worktree.join(".git");
    let git_dir = if dot_git.is_file() {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let rel = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
        if rel.is_absolute() { rel } else { worktree.join(rel) }
    } else if dot_git.is_dir() {
        dot_git
    } else {
        return None;
    };
    let common = crate::git::scan::common_dir_of(&git_dir);
    let common = common.canonicalize().unwrap_or(common);
    let head = crate::git::layout::head_branch(&git_dir);
    Some(Checkout { git_dir, common, head })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worktree(dir: &Path, wt: &str, head: &str, reflog: &[u8]) -> PathBuf {
        let path = dir.join(wt);
        let wt_git = dir.join("repo/.git/worktrees").join(wt);
        std::fs::create_dir_all(wt_git.join("logs")).unwrap();
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();
        std::fs::write(wt_git.join("commondir"), "../..\n").unwrap();
        std::fs::write(wt_git.join("HEAD"), format!("ref: refs/heads/{head}\n")).unwrap();
        std::fs::write(wt_git.join("logs/HEAD"), reflog).unwrap();
        path
    }

    fn row(id: &str, worktree: &Path, branch: &str, created: i64, updated: i64) -> Row {
        let iso = |s: i64| chrono::DateTime::from_timestamp(s, 0).unwrap().to_rfc3339();
        Row {
            id: id.into(),
            title: format!("Title {id}"),
            worktree: worktree.into(),
            branch: branch.into(),
            created: iso(created),
            updated: iso(updated),
            ..Row::default()
        }
    }

    fn threads(rows: impl IntoIterator<Item = Row>) -> Threads {
        Threads::from_parts("env", rows, [])
    }

    fn ids(threads: &Threads, common: &Path, branch: &str) -> Vec<String> {
        threads.of(common, branch).iter().map(|t| t.id.clone()).collect()
    }

    fn at(when: i64, msg: &str) -> String {
        format!("{z} {z} t <t@t> {when} +0000\t{msg}\n", z = "0".repeat(40))
    }

    fn line(msg: &str) -> String {
        at(1, msg)
    }

    #[test]
    fn keys_a_thread_by_its_recorded_branch_and_the_one_checked_out() {
        let dir = tempfile::tempdir().unwrap();
        let wt = worktree(dir.path(), "wt", "t3/renamed", b"");
        let mut child = row("child", &wt, "t3/abc", 0, 2);
        child.parent = "root".into();
        let rows =
            [child, row("root", &wt, "t3/abc", 0, 1), row("gone", &dir.path().join("missing"), "x", 0, 3)];
        let text: String = rows
            .iter()
            .map(|r| {
                [
                    &r.id,
                    &r.title,
                    &r.parent,
                    &r.worktree.display().to_string(),
                    &r.branch,
                    &r.created,
                    &r.updated,
                ]
                .map(|f| f.as_str())
                .join("\u{1f}")
                    + "\u{1e}\n"
            })
            .collect();
        let threads = threads(parse(&text));
        let common = dir.path().join("repo/.git");
        let t = threads.newest(&common, "t3/abc").unwrap();
        assert_eq!(t.title, "Title root");
        assert_eq!(t.link, "t3code://threads/env/root");
        assert_eq!(
            ids(&threads, &common, "t3/abc"),
            ["root"],
            "a subagent in its parent's worktree is the parent"
        );
        assert_eq!(ids(&threads, &common, "t3/renamed"), ["root"]);
        assert!(threads.of(&common, "x").is_empty());
    }

    #[test]
    fn every_branch_a_thread_committed_on_is_its_after_it_moved_on() {
        let dir = tempfile::tempdir().unwrap();
        let log = [
            format!("{z} {z} t <t@t> 1 +0000\n", z = "0".repeat(40)),
            line("commit: first, before the reflog names the branch"),
            line("Branch: renamed refs/heads/t3/abc to refs/heads/one"),
            line("checkout: moving from one to two"),
            line("commit (amend): two"),
            line("checkout: moving from two to looked-at"),
            line("reset: moving to main"),
            line("merge main: Fast-forward"),
            line("checkout: moving from looked-at to three"),
            line("rebase (start): checkout main"),
            line("rebase (pick): rebased, not made"),
            line("rebase (finish): returning to refs/heads/three"),
            line("checkout: moving from three to four"),
            line("cherry-pick: four"),
            line("Branch: renamed refs/heads/four to refs/heads/five"),
            line("checkout: moving from five to 0123456789abcdef0123456789abcdef01234567"),
            line("commit: detached"),
            line("checkout: moving from 0123456789abcdef0123456789abcdef01234567 to six"),
            line("merge main: Merge made by the 'ort' strategy."),
        ]
        .concat();
        let wt = worktree(dir.path(), "wt", "seven", log.as_bytes());
        let threads = threads([row("t", &wt, "seven", 0, 1)]);
        let common = dir.path().join("repo/.git");
        for b in ["one", "two", "five", "six", "seven"] {
            assert_eq!(ids(&threads, &common, b), ["t"], "{b}");
        }
        for b in ["t3/abc", "looked-at", "three", "four", "main", "0123456789abcdef0123456789abcdef01234567"]
        {
            assert!(threads.of(&common, b).is_empty(), "{b}");
        }
    }

    #[test]
    fn a_reflog_line_says_when_after_a_name_with_spaces_and_what_after_the_tab() {
        let real = "4b825dc642cb6eb9a060e54bf8d69288fbee4904 9c1f2e8a7b6d5c4e3f2a1b0c9d8e7f6a5b4c3d2e \
                    Jane Q. Doe <jane@example.com> 1765801234 +0200\tcommit: Read the reflog";
        let line = ReflogLine::parse(real).unwrap();
        assert_eq!((line.at, line.msg), (1_765_801_234, "commit: Read the reflog"));
        assert!(ReflogLine::parse("no tab, no line").is_none());
    }

    #[test]
    fn a_reflog_with_a_byte_that_is_not_utf8_keeps_its_branches() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = line("checkout: moving from t3/a to one").into_bytes();
        log.extend(line("commit: one").into_bytes());
        log.extend(b"0 0 t <t@t> 1 +0000\tcommit: caf\xe9\n");
        log.extend(line("checkout: moving from one to two").into_bytes());
        let wt = worktree(dir.path(), "wt", "two", &log);
        let threads = threads([row("t", &wt, "", 0, 1)]);
        assert_eq!(ids(&threads, &dir.path().join("repo/.git"), "one"), ["t"]);
    }

    #[test]
    fn the_thread_that_last_committed_on_a_branch_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let a = worktree(
            dir.path(),
            "a",
            "low",
            [
                at(10, "checkout: moving from t3/a to shared"),
                at(30, "commit: a"),
                at(31, "checkout: moving from shared to low"),
            ]
            .concat()
            .as_bytes(),
        );
        let b = worktree(
            dir.path(),
            "b",
            "other",
            [
                at(20, "checkout: moving from t3/b to shared"),
                at(20, "cherry-pick: b"),
                at(21, "checkout: moving from shared to other"),
            ]
            .concat()
            .as_bytes(),
        );
        let c = worktree(dir.path(), "c", "shared", b"");
        let threads = threads([row("a", &a, "", 0, 40), row("b", &b, "", 0, 90), row("c", &c, "", 0, 99)]);
        let common = dir.path().join("repo/.git");
        assert_eq!(ids(&threads, &common, "shared"), ["a", "b", "c"]);
        assert_eq!(threads.newest(&common, "shared").unwrap().id, "a");
    }

    #[test]
    fn a_reused_worktree_gives_each_commit_to_the_thread_that_had_it_then() {
        let dir = tempfile::tempdir().unwrap();
        let log = [
            at(100, "checkout: moving from t3/x to old-work"),
            at(110, "commit: old"),
            at(300, "checkout: moving from old-work to new-work"),
            at(310, "commit: new"),
        ]
        .concat();
        let wt = worktree(dir.path(), "wt", "new-work", log.as_bytes());
        let threads = threads([row("first", &wt, "t3/x", 50, 900), row("second", &wt, "", 200, 950)]);
        let common = dir.path().join("repo/.git");
        assert_eq!(ids(&threads, &common, "old-work"), ["first"]);
        assert_eq!(ids(&threads, &common, "new-work"), ["second"]);
        assert_eq!(ids(&threads, &common, "t3/x"), ["first"]);
    }

    #[test]
    fn a_branch_track_ran_on_in_a_thread_is_its_whatever_happened_to_its_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let common = dir.path().join("repo/.git");
        let log = [
            at(10, "checkout: moving from t3/lead to stack-b"),
            at(11, "commit: a"),
            at(12, "checkout: moving from stack-b to t3/lead"),
        ]
        .concat();
        let lead = worktree(dir.path(), "lead", "t3/lead", log.as_bytes());
        let worker = worktree(dir.path(), "worker", "t3/worker", b"");
        record_built(&common, "stack-b", "lead").unwrap();
        record_built(&common, "stack-b", "worker").unwrap();
        record_built(&common, "cut", "kid").unwrap();
        record_built(&common, "feat/x", "lone").unwrap();
        record_built(&common, "feat_x", "unknown").unwrap();
        let mut built = read_built(&common);
        built.sort_by(|a, b| a.branch.cmp(&b.branch));
        assert_eq!(
            built.iter().map(|b| (b.branch.as_str(), b.thread.as_str())).collect::<Vec<_>>(),
            [("cut", "kid"), ("feat/x", "lone"), ("feat_x", "unknown"), ("stack-b", "worker")],
            "one record a branch, the latest"
        );
        let mut w = row("worker", &worker, "", 0, 1);
        w.parent = "lead".into();
        let mut kid = row("kid", &lead, "", 0, 1);
        kid.parent = "lead".into();
        let rows = [row("lead", &lead, "", 0, 99), w, kid, row("lone", Path::new(""), "", 0, 1)];
        let threads = Threads::from_parts("env", rows, [common.clone()]);
        assert_eq!(ids(&threads, &common, "stack-b"), ["worker", "lead"], "the worker tracked it last");
        assert_eq!(ids(&threads, &common, "cut"), ["lead"], "a subagent in its lead's worktree is the lead");
        assert_eq!(ids(&threads, &common, "feat/x"), ["lone"], "a thread with no worktree");
        assert!(threads.of(&common, "feat_x").is_empty(), "a thread T3 does not have");
    }

    #[test]
    fn the_resolve_prompt_is_filled_and_never_says_push() {
        let job = Resolve {
            branch: "feat".into(),
            onto: "main".into(),
            onto_tip: "abc123".into(),
            worktree: "/w".into(),
            target: "pull-request:7".into(),
        };
        let text = job.prompt();
        for gap in ["{branch}", "{onto}", "{onto_tip}", "{worktree}", "{target}"] {
            assert!(!text.contains(gap), "{gap} left in the prompt");
        }
        assert!(text.contains("git rebase abc123"));
        assert!(text.contains("Confidence N/10"));
        assert!(text.contains("**Do not push**"));
    }
}

#[cfg(test)]
mod started_tests {
    #[test]
    fn a_turn_that_exits_2_asks_only_when_it_said_something() {
        use super::{Waited, turn_ended};
        assert_eq!(turn_ended(Some(0), b"done\n", b"").unwrap(), Waited::Replied("done".into()));
        assert_eq!(turn_ended(Some(2), b"Which base?\n", b"").unwrap(), Waited::Asking("Which base?".into()));
        let usage = turn_ended(Some(2), b"", b"usage: t3 thread send").unwrap_err();
        assert_eq!(usage.to_string(), "the thread's turn failed: usage: t3 thread send");
    }
}

#[cfg(test)]
mod send_wait_tests {
    use super::*;

    #[test]
    fn a_long_brief_and_a_talkative_t3_do_not_wait_on_each_other() {
        let mut t3 = Command::new("sh");
        t3.args(["-c", "head -c 200000 /dev/zero | tr '\\0' x >&2; wc -c"]);
        let brief = "y".repeat(300_000);
        assert_eq!(send_wait_through(t3, "x", &brief).unwrap(), Waited::Replied("300000".into()));
    }
}
