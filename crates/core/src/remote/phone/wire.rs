use serde::{Deserialize, Serialize};

macro_rules! wire {
    ($($(#[$m:meta])* pub $kind:ident $name:ident $body:tt)*) => {
        $(
            #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
            #[cfg_attr(test, derive(ts_rs::TS))]
            $(#[$m])*
            pub $kind $name $body
        )*
        #[cfg(test)]
        pub(in crate::remote) fn declarations() -> Vec<String> {
            let cfg = ts_rs::Config::new().with_large_int("number");
            vec![$(<$name as ts_rs::TS>::decl(&cfg)),*]
        }
    };
}

wire! {
    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum Tone { Quiet, Info, Good, Warn, Bad }

    #[derive(Copy, Hash)]
    #[serde(rename_all = "snake_case")]
    pub enum OpKind {
        Push, Restack, Sync, Pull, Merge, CancelAutoMerge, Undo,
        Open, Retarget, PushDraft, PushStack, PushOver, PushTrunk, Fold, Delete,
        Untrack, CleanUp,
        OpenOnHost,
        Hide,
        Decline,
        /// Out of draft, and those are asked who are to be. An edit, with no plan to read first.
        Ready,
    }

    pub struct OpButton {
        pub op: OpKind,
        pub label: String,
    }

    pub struct Home {
        pub machine: String,
        pub can_act: bool,
        pub review: Vec<ReviewRow>,
        pub mine: Vec<MineRow>,
        pub offers: Vec<MineRow>,
        pub repos: Vec<RepoNote>,
    }

    pub struct RepoNote {
        pub repo: String,
        pub connection: Option<String>,
        pub problem: Option<String>,
        /// When its lists were last read whole. None: never.
        pub read: Option<String>,
        pub late: bool,
    }

    pub struct ReviewRow {
        pub repo: String,
        pub pr: u64,
        pub title: String,
        pub author: String,
        pub face: Option<String>,
        pub branch: String,
        pub destination: String,
        pub updated: String,
        pub draft: bool,
        pub waiting: bool,
        pub verdict: Option<VerdictKind>,
        pub approvals: u64,
        pub comments: u64,
        pub keys: Vec<String>,
        pub url: Option<String>,
        pub can_request_changes: bool,
    }

    pub struct MineRow {
        pub repo: String,
        pub branch: String,
        pub parent: Option<String>,
        pub pr: Option<u64>,
        pub title: String,
        pub depth: u32,
        pub chip: Option<String>,
        pub says: String,
        pub tone: Tone,
        pub op: Option<OpButton>,
        pub updated: String,
        pub approvals: u64,
        pub comments: u64,
        pub asked_for_changes: bool,
        pub approved: Option<bool>,
        pub keys: Vec<String>,
        pub url: Option<String>,
        pub more: Vec<OpButton>,
        pub draft: bool,
        pub open: bool,
    }

    pub struct BranchesView {
        pub rows: Vec<MineRow>,
        pub trunk: String,
        pub clean_up: Option<OpButton>,
        pub undo: Option<OpButton>,
    }

    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum VerdictKind { Approved, ChangesRequested }

    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum ChangeState { Open, Merged, Declined, Local }

    pub struct Change {
        pub repo: String,
        pub pr: Option<u64>,
        pub branch: String,
        pub destination: Option<String>,
        pub title: String,
        pub description: String,
        pub written: String,
        /// The title or description above is new, and reviewers do not see it yet.
        pub words: Option<Waiting>,
        pub author: String,
        pub mine: bool,
        pub state: ChangeState,
        pub commit: Option<String>,
        pub draft: bool,
        pub url: Option<String>,
        pub updated: String,
        /// Names the lines this was read with. `file` is asked with it, and answers 409 once the
        /// change has moved on.
        pub rev: String,
        pub head: Option<String>,
        pub added: u32,
        pub removed: u32,
        pub kinds: Vec<KindRow>,
        pub files: Vec<FileRow>,
        pub reviewers: Vec<ReviewerRow>,
        pub verdict: Option<VerdictKind>,
        pub can: Can,
        pub builds: Vec<BuildRow>,
        pub gates: Vec<NoteView>,
        /// A merge the host was asked for and has not answered: how long ago, and that it may still happen.
        pub waits: Option<String>,
        pub auto_merge: bool,
        pub cancel_auto_merge: Option<OpButton>,
        pub threads: Vec<Thread>,
        pub tasks: Vec<TaskRow>,
        pub keys: Vec<String>,
        pub commits: Vec<CommitRow>,
        pub op: Option<OpButton>,
        /// Where it starts instead, when nothing starts here.
        pub below: Option<BelowRow>,
        pub more: Vec<OpButton>,
        pub undo: Option<OpButton>,
        pub says: Option<String>,
        pub tone: Tone,
        pub unpushed: u32,
        pub stack: Vec<StackRow>,
        pub pictures: Vec<PictureRow>,
        pub kept_files: Vec<KeptFileRow>,
        pub artifacts: Vec<ArtifactRow>,
        /// Why the host's artifacts are not here, where it did not say them.
        pub artifacts_unread: Option<String>,
    }

    pub struct Waiting {
        pub says: String,
        /// Somebody changed it on the host, and a person picks one of the two.
        pub changed: bool,
        pub open: bool,
        pub texts: Vec<WaitingText>,
    }

    pub struct WaitingText {
        /// `title` or `description`.
        pub what: String,
        pub mine: String,
        pub host: String,
    }

    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum WaitingAct { Send, UseMine, Discard }

    pub struct ArtifactRow {
        pub key: String,
        pub name: String,
        /// `HTML` or `MD`.
        pub kind: String,
        pub author: String,
        pub at: Option<String>,
        pub updated: String,
        /// It describes a commit before the head.
        pub stale: bool,
    }

    pub struct ArtifactView {
        /// What it says: of a page, its text, for where the page is not shown.
        pub markdown: String,
        pub page: Option<PageView>,
        /// Why a page is not here, and where it is.
        pub note: Option<String>,
    }

    /// A page as it is to be shown, with the policy for what was asked for in it.
    pub struct PageView {
        pub html: String,
        pub scripts: bool,
        /// Nothing in it comes from another site, so there is nothing to ask for.
        pub self_contained: bool,
    }

    pub struct PictureRow {
        pub href: String,
        pub key: String,
        pub width: u32,
        pub height: u32,
        /// The same picture for a dark screen, where it has one.
        pub dark: Option<String>,
    }

    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum KeptFileKind { Picture, Recording, File }

    pub struct KeptFileRow {
        pub key: String,
        pub title: String,
        pub kind: KeptFileKind,
        pub width: u32,
        pub height: u32,
        pub reads: bool,
    }

    pub struct KindRow {
        pub kind: String,
        pub files: u32,
        pub added: u32,
        pub removed: u32,
    }

    pub struct Can {
        pub comment: bool,
        pub approve: bool,
        pub request_changes: bool,
        pub edit: bool,
        /// Its title and description, which may be somebody else's.
        pub words: bool,
        pub move_tasks: bool,
        pub ask_again: bool,
        pub mark_viewed: bool,
        pub review: bool,
        pub comment_lines: bool,
        pub browse: bool,
        pub add_files: bool,
    }

    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum FileStatus { Added, Deleted, Modified, Renamed }

    pub struct FileRow {
        pub path: String,
        pub old_path: Option<String>,
        pub status: FileStatus,
        pub added: u32,
        pub removed: u32,
        pub kind: String,
        pub viewed: bool,
    }

    pub struct ReviewerRow {
        pub id: Option<String>,
        pub name: String,
        pub face: Option<String>,
        pub is_me: bool,
        pub verdict: Option<VerdictKind>,
        /// The host has not told them yet: they are asked when it is pushed, or marked ready.
        pub unasked: bool,
    }

    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum RunState { Passed, Failed, Running, Stopped, Unknown }

    pub struct BuildRow {
        pub key: String,
        pub name: String,
        pub state: RunState,
        pub description: Option<String>,
        pub updated: String,
        pub url: Option<String>,
        pub can_rerun: bool,
    }

    pub struct Thread {
        pub id: u64,
        pub at: Option<At>,
        pub outdated: bool,
        pub resolved: bool,
        pub comments: Vec<CommentRow>,
    }

    pub struct At {
        pub path: String,
        pub new: Option<u32>,
        pub old: Option<u32>,
        pub start: Option<u32>,
    }

    pub struct CommentRow {
        pub id: u64,
        pub author: String,
        pub face: Option<String>,
        pub mine: bool,
        pub body: String,
        pub created: String,
        pub pending: bool,
    }

    pub struct TaskRow {
        pub key: String,
        pub summary: String,
        pub status: String,
        pub url: String,
    }

    pub struct CommitRow {
        pub sha: String,
        pub subject: String,
        pub author: String,
        pub date: String,
        pub unpushed: bool,
    }

    pub struct BelowRow {
        pub branch: String,
        pub pr: Option<u64>,
        pub label: String,
    }

    pub struct StackRow {
        pub branch: String,
        pub pr: Option<u64>,
        pub title: String,
        pub says: String,
        pub tone: Tone,
        pub here: bool,
    }

    pub struct FileView {
        pub path: String,
        pub rev: String,
        pub hunks: Vec<HunkView>,
        pub note: Option<String>,
    }

    pub struct HunkView {
        pub id: String,
        pub context: String,
        pub lines: Vec<LineView>,
    }

    #[derive(Copy)]
    #[serde(rename_all = "snake_case")]
    pub enum Side { Same, Added, Removed }

    pub struct LineView {
        pub side: Side,
        pub old: Option<u32>,
        pub new: Option<u32>,
        pub runs: Vec<Run>,
        /// The runs are the start of a line that is too long to show, and this says how much of it. No text of it is
        /// ever taken for the whole line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        pub cut: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
        pub unpushed: bool,
    }

    /// A piece of a line in one colour. A line's runs joined are the line, or what is shown of it: the phone
    /// counts text in other units than this machine does, so no offsets cross the wire.
    pub struct Run {
        pub t: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        pub c: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
        pub e: bool,
    }

    pub struct TreeView {
        pub rows: Vec<TreeRow>,
        pub note: Option<String>,
    }

    pub struct TreeRow {
        pub path: String,
        pub name: String,
        pub files: u32,
        pub changed: bool,
        pub added: u32,
        pub removed: u32,
    }

    pub struct BlameView {
        pub sha: String,
        pub subject: String,
        pub body: String,
        pub author: String,
        pub date: String,
    }

    pub struct PeekView {
        pub declared: Vec<DeclaredRow>,
        pub uses: Vec<UseRow>,
        pub note: Option<String>,
    }

    pub struct DeclaredRow {
        pub name: String,
        pub place: String,
        pub why: String,
        pub path: Option<String>,
        pub line: u32,
        pub lines: Vec<LineView>,
    }

    pub struct UseRow {
        pub path: String,
        pub line: u32,
        pub within: Option<String>,
        pub text: String,
    }

    pub struct BuildView {
        pub name: String,
        pub state: RunState,
        pub steps: Vec<BuildStep>,
        pub tests: Vec<FailedTest>,
        pub note: Option<String>,
    }

    pub struct BuildStep {
        pub id: String,
        pub name: String,
        pub state: RunState,
        pub seconds: Option<u64>,
    }

    pub struct FailedTest {
        pub step: String,
        pub name: String,
        pub message: Option<String>,
    }

    pub struct LogLine {
        pub text: String,
        /// As a `LineView`'s.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        pub cut: Option<String>,
    }

    pub struct LogView {
        pub lines: Vec<LogLine>,
        pub omitted: u32,
        pub done: bool,
    }

    pub struct ShownView {
        pub rows: Vec<Vec<String>>,
        pub markdown: Option<String>,
        pub lines: Vec<LineView>,
        pub note: Option<String>,
    }

    pub struct PlanView {
        pub op: OpKind,
        pub branch: String,
        pub title: String,
        pub steps: Vec<String>,
        pub notes: Vec<NoteView>,
        /// As the change's. `confirm` then asks the host once more.
        pub waits: Option<String>,
        pub writes: Option<WritesView>,
        pub ways: Vec<WayView>,
        /// Beside the ways, each on or off by itself.
        pub ticks: Vec<TickView>,
        pub moves: Option<TaskMove>,
        pub blocked: Option<String>,
        pub confirm: String,
        pub schedules: bool,
        pub merges: Option<MergesView>,
        pub fingerprint: String,
    }

    pub struct MergesView {
        pub title: String,
        pub from: String,
        pub into: String,
    }

    pub struct TaskMove {
        pub keys: Vec<String>,
        pub to: Vec<String>,
        pub on: Option<String>,
    }

    pub struct NoteView {
        pub says: String,
        pub tone: Tone,
    }

    pub struct WritesView {
        pub label: String,
        pub text: String,
        pub may_edit: bool,
        /// It may stay empty.
        pub optional: bool,
    }

    pub struct WayView {
        pub id: String,
        pub label: String,
        pub on: bool,
    }

    pub struct TickView {
        /// The `how` of the plan once it is pressed.
        pub id: String,
        pub label: String,
        pub on: bool,
        /// Whether it can be pressed; `label` says why not.
        pub can: bool,
    }

    /// `POST /v1/act`: run the plan that was read. Every write names itself with a fresh `key`;
    /// sending the same one again answers what the first did and does nothing.
    pub struct ActRequest {
        pub key: String,
        pub repo: String,
        pub branch: String,
        pub pr: Option<u64>,
        pub op: OpKind,
        pub fingerprint: String,
        pub how: Option<String>,
        pub message: Option<String>,
        pub move_to: Option<String>,
    }

    pub struct ViewedRequest {
        pub key: String,
        pub repo: String,
        pub pr: Option<u64>,
        pub branch: Option<String>,
        pub path: String,
        pub rev: String,
        pub on: bool,
    }

    pub struct ActAnswer {
        /// What it came to. None: all of it was done.
        pub title: Option<String>,
        pub lines: Vec<String>,
        pub stopped: Option<String>,
        /// `stopped` is a merge the host may still make: neither done nor refused.
        pub waits: bool,
        pub undo: bool,
        pub gone: bool,
    }

    pub struct CommentRequest {
        pub key: String,
        pub repo: String,
        pub pr: u64,
        pub body: String,
        pub at: Option<At>,
        pub parent: Option<u64>,
        pub rev: Option<String>,
    }

    pub struct KeptRequest {
        pub key: String,
        pub repo: String,
        pub pr: u64,
        pub comment: u64,
        pub was: String,
        pub body: Option<String>,
    }

    /// `POST /v1/review/move`: one of my held comments goes to another line, in one write.
    pub struct MoveRequest {
        pub key: String,
        pub repo: String,
        pub pr: u64,
        pub comment: u64,
        pub was: String,
        pub body: String,
        pub at: At,
        pub rev: String,
    }

    pub struct SendRequest {
        pub key: String,
        pub repo: String,
        pub pr: u64,
        pub comments: u32,
        pub body: Option<String>,
    }

    pub struct MemberRow {
        pub id: String,
        pub name: String,
        pub face: Option<String>,
    }

    pub struct Moves {
        pub key: String,
        pub to: Vec<String>,
    }

    pub struct Found {
        pub rows: Vec<FoundRow>,
        pub repos: Vec<RepoNote>,
    }

    pub struct FoundRow {
        pub repo: String,
        pub pr: u64,
        pub title: String,
        pub author: String,
        pub state: ChangeState,
        pub draft: bool,
        pub updated: String,
        pub url: Option<String>,
    }

    pub struct EditRequest {
        pub key: String,
        pub repo: String,
        pub pr: Option<u64>,
        pub branch: Option<String>,
        pub edit: Edit,
    }

    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Edit {
        Title { was: String, now: String },
        Description { was: String, now: String },
        Waiting { act: WaitingAct, texts: Vec<WaitingText> },
        Draft { on: bool },
        Reviewers { add: Vec<String>, remove: Vec<String> },
        AskAgain { who: String },
        Comment { comment: u64, was: String, now: String },
        DeleteComment { comment: u64 },
        Task { task: String, to: String },
    }

    pub struct ResolveRequest {
        pub key: String,
        pub repo: String,
        pub pr: u64,
        pub thread: u64,
        pub resolved: bool,
    }

    pub struct VerdictRequest {
        pub key: String,
        pub repo: String,
        pub pr: u64,
        pub verdict: Option<VerdictKind>,
        pub head: Option<String>,
        pub body: Option<String>,
        pub held: Option<u32>,
    }

    #[derive(Default)]
    pub struct Answered {
        pub said: String,
        pub body_left: Option<String>,
        pub held_left: Option<String>,
        pub verdict_left: Option<String>,
        /// Nobody said whether the host took the verdict.
        pub verdict_unsure: bool,
    }

    pub struct RerunRequest {
        pub key: String,
        pub repo: String,
        pub pr: u64,
        pub build: String,
    }

    pub struct KeptFileRequest {
        pub key: String,
        pub repo: String,
        pub pr: Option<u64>,
        pub branch: Option<String>,
        pub name: String,
        pub data: String,
        pub caption: Option<String>,
        pub describe: bool,
    }

    pub struct KeptFileAnswer {
        pub waits: Option<String>,
    }

    pub struct KeptFileGone {
        pub key: String,
        pub repo: String,
        pub pr: Option<u64>,
        pub branch: Option<String>,
        pub file: String,
    }

    pub struct Done {
        pub said: String,
    }
}
