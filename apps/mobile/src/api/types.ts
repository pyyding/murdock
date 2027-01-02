// Written from crates/core/src/remote/phone/ by `just mobile-types`. Do not edit.

export type Tone = "quiet" | "info" | "good" | "warn" | "bad";

export type OpKind = "push" | "restack" | "sync" | "pull" | "merge" | "cancel_auto_merge" | "undo" | "open" | "retarget" | "push_draft" | "push_stack" | "push_over" | "push_trunk" | "fold" | "delete" | "untrack" | "clean_up" | "open_on_host" | "hide" | "decline" | "ready";

export type OpButton = { op: OpKind, label: string, };

export type Home = { machine: string, can_act: boolean, review: Array<ReviewRow>, mine: Array<MineRow>, offers: Array<MineRow>, repos: Array<RepoNote>, };

export type RepoNote = { repo: string, connection: string | null, problem: string | null,
/**
 * When its lists were last read whole. None: never.
 */
read: string | null, late: boolean, };

export type ReviewRow = { repo: string, pr: number, title: string, author: string, face: string | null, branch: string, destination: string, updated: string, draft: boolean, waiting: boolean, verdict: VerdictKind | null, approvals: number, comments: number, keys: Array<string>, url: string | null, can_request_changes: boolean, };

export type MineRow = { repo: string, branch: string, parent: string | null, pr: number | null, title: string, depth: number, chip: string | null, says: string, tone: Tone, op: OpButton | null, updated: string, approvals: number, comments: number, asked_for_changes: boolean, approved: boolean | null, keys: Array<string>, url: string | null, more: Array<OpButton>, draft: boolean, open: boolean, };

export type BranchesView = { rows: Array<MineRow>, trunk: string, clean_up: OpButton | null, undo: OpButton | null, };

export type VerdictKind = "approved" | "changes_requested";

export type ChangeState = "open" | "merged" | "declined" | "local";

export type Change = { repo: string, pr: number | null, branch: string, destination: string | null, title: string, description: string, written: string,
/**
 * The title or description above is new, and reviewers do not see it yet.
 */
words: Waiting | null, author: string, mine: boolean, state: ChangeState, commit: string | null, draft: boolean, url: string | null, updated: string,
/**
 * Names the lines this was read with. `file` is asked with it, and answers 409 once the
 * change has moved on.
 */
rev: string, head: string | null, added: number, removed: number, kinds: Array<KindRow>, files: Array<FileRow>, reviewers: Array<ReviewerRow>, verdict: VerdictKind | null, can: Can, builds: Array<BuildRow>, gates: Array<NoteView>,
/**
 * A merge the host was asked for and has not answered: how long ago, and that it may still happen.
 */
waits: string | null, auto_merge: boolean, cancel_auto_merge: OpButton | null, threads: Array<Thread>, tasks: Array<TaskRow>, keys: Array<string>, commits: Array<CommitRow>, op: OpButton | null,
/**
 * Where it starts instead, when nothing starts here.
 */
below: BelowRow | null, more: Array<OpButton>, undo: OpButton | null, says: string | null, tone: Tone, unpushed: number, stack: Array<StackRow>, pictures: Array<PictureRow>, kept_files: Array<KeptFileRow>, artifacts: Array<ArtifactRow>,
/**
 * Why the host's artifacts are not here, where it did not say them.
 */
artifacts_unread: string | null, };

export type Waiting = { says: string,
/**
 * Somebody changed it on the host, and a person picks one of the two.
 */
changed: boolean, open: boolean, texts: Array<WaitingText>, };

export type WaitingText = {
/**
 * `title` or `description`.
 */
what: string, mine: string, host: string, };

export type WaitingAct = "send" | "use_mine" | "discard";

export type ArtifactRow = { key: string, name: string,
/**
 * `HTML` or `MD`.
 */
kind: string, author: string, at: string | null, updated: string,
/**
 * It describes a commit before the head.
 */
stale: boolean, };

export type ArtifactView = {
/**
 * What it says: of a page, its text, for where the page is not shown.
 */
markdown: string, page: PageView | null,
/**
 * Why a page is not here, and where it is.
 */
note: string | null, };

export type PageView = { html: string, scripts: boolean,
/**
 * Nothing in it comes from another site, so there is nothing to ask for.
 */
self_contained: boolean, };

export type PictureRow = { href: string, key: string, width: number, height: number,
/**
 * The same picture for a dark screen, where it has one.
 */
dark: string | null, };

export type KeptFileKind = "picture" | "recording" | "file";

export type KeptFileRow = { key: string, title: string, kind: KeptFileKind, width: number, height: number, reads: boolean, };

export type KindRow = { kind: string, files: number, added: number, removed: number, };

export type Can = { comment: boolean, approve: boolean, request_changes: boolean, edit: boolean,
/**
 * Its title and description, which may be somebody else's.
 */
words: boolean, move_tasks: boolean, ask_again: boolean, mark_viewed: boolean, review: boolean, comment_lines: boolean, browse: boolean, add_files: boolean, };

export type FileStatus = "added" | "deleted" | "modified" | "renamed";

export type FileRow = { path: string, old_path: string | null, status: FileStatus, added: number, removed: number, kind: string, viewed: boolean, };

export type ReviewerRow = { id: string | null, name: string, face: string | null, is_me: boolean, verdict: VerdictKind | null,
/**
 * The host has not told them yet: they are asked when it is pushed, or marked ready.
 */
unasked: boolean, };

export type RunState = "passed" | "failed" | "running" | "stopped" | "unknown";

export type BuildRow = { key: string, name: string, state: RunState, description: string | null, updated: string, url: string | null, can_rerun: boolean, };

export type Thread = { id: number, at: At | null, outdated: boolean, resolved: boolean, comments: Array<CommentRow>, };

export type At = { path: string, new: number | null, old: number | null, start: number | null, };

export type CommentRow = { id: number, author: string, face: string | null, mine: boolean, body: string, created: string, pending: boolean, };

export type TaskRow = { key: string, summary: string, status: string, url: string, };

export type CommitRow = { sha: string, subject: string, author: string, date: string, unpushed: boolean, };

export type BelowRow = { branch: string, pr: number | null, label: string, };

export type StackRow = { branch: string, pr: number | null, title: string, says: string, tone: Tone, here: boolean, };

export type FileView = { path: string, rev: string, hunks: Array<HunkView>, note: string | null, };

export type HunkView = { id: string, context: string, lines: Array<LineView>, };

export type Side = "same" | "added" | "removed";

export type LineView = { side: Side, old: number | null, new: number | null, runs: Array<Run>,
/**
 * The runs are the start of a line that is too long to show, and this says how much of it. No text of it is
 * ever taken for the whole line.
 */
cut?: string, unpushed?: boolean, };

export type Run = { t: string, c?: string, e?: boolean, };

export type TreeView = { rows: Array<TreeRow>, note: string | null, };

export type TreeRow = { path: string, name: string, files: number, changed: boolean, added: number, removed: number, };

export type BlameView = { sha: string, subject: string, body: string, author: string, date: string, };

export type PeekView = { declared: Array<DeclaredRow>, uses: Array<UseRow>, note: string | null, };

export type DeclaredRow = { name: string, place: string, why: string, path: string | null, line: number, lines: Array<LineView>, };

export type UseRow = { path: string, line: number, within: string | null, text: string, };

export type BuildView = { name: string, state: RunState, steps: Array<BuildStep>, tests: Array<FailedTest>, note: string | null, };

export type BuildStep = { id: string, name: string, state: RunState, seconds: number | null, };

export type FailedTest = { step: string, name: string, message: string | null, };

export type LogLine = { text: string,
/**
 * As a `LineView`'s.
 */
cut?: string, };

export type LogView = { lines: Array<LogLine>, omitted: number, done: boolean, };

export type ShownView = { rows: Array<Array<string>>, markdown: string | null, lines: Array<LineView>, note: string | null, };

export type PlanView = { op: OpKind, branch: string, title: string, steps: Array<string>, notes: Array<NoteView>,
/**
 * As the change's. `confirm` then asks the host once more.
 */
waits: string | null, writes: WritesView | null, ways: Array<WayView>,
/**
 * Beside the ways, each on or off by itself.
 */
ticks: Array<TickView>, moves: TaskMove | null, blocked: string | null, confirm: string, schedules: boolean, merges: MergesView | null, fingerprint: string, };

export type MergesView = { title: string, from: string, into: string, };

export type TaskMove = { keys: Array<string>, to: Array<string>, on: string | null, };

export type NoteView = { says: string, tone: Tone, };

export type WritesView = { label: string, text: string, may_edit: boolean,
/**
 * It may stay empty.
 */
optional: boolean, };

export type WayView = { id: string, label: string, on: boolean, };

export type TickView = {
/**
 * The `how` of the plan once it is pressed.
 */
id: string, label: string, on: boolean,
/**
 * Whether it can be pressed; `label` says why not.
 */
can: boolean, };

export type ActRequest = { key: string, repo: string, branch: string, pr: number | null, op: OpKind, fingerprint: string, how: string | null, message: string | null, move_to: string | null, };

export type ViewedRequest = { key: string, repo: string, pr: number | null, branch: string | null, path: string, rev: string, on: boolean, };

export type ActAnswer = {
/**
 * What it came to. None: all of it was done.
 */
title: string | null, lines: Array<string>, stopped: string | null,
/**
 * `stopped` is a merge the host may still make: neither done nor refused.
 */
waits: boolean, undo: boolean, gone: boolean, };

export type CommentRequest = { key: string, repo: string, pr: number, body: string, at: At | null, parent: number | null, rev: string | null, };

export type KeptRequest = { key: string, repo: string, pr: number, comment: number, was: string, body: string | null, };

export type MoveRequest = { key: string, repo: string, pr: number, comment: number, was: string, body: string, at: At, rev: string, };

export type SendRequest = { key: string, repo: string, pr: number, comments: number, body: string | null, };

export type MemberRow = { id: string, name: string, face: string | null, };

export type Moves = { key: string, to: Array<string>, };

export type Found = { rows: Array<FoundRow>, repos: Array<RepoNote>, };

export type FoundRow = { repo: string, pr: number, title: string, author: string, state: ChangeState, draft: boolean, updated: string, url: string | null, };

export type EditRequest = { key: string, repo: string, pr: number | null, branch: string | null, edit: Edit, };

export type Edit = { "type": "title", was: string, now: string, } | { "type": "description", was: string, now: string, } | { "type": "waiting", act: WaitingAct, texts: Array<WaitingText>, } | { "type": "draft", on: boolean, } | { "type": "reviewers", add: Array<string>, remove: Array<string>, } | { "type": "ask_again", who: string, } | { "type": "comment", comment: number, was: string, now: string, } | { "type": "delete_comment", comment: number, } | { "type": "task", task: string, to: string, };

export type ResolveRequest = { key: string, repo: string, pr: number, thread: number, resolved: boolean, };

export type VerdictRequest = { key: string, repo: string, pr: number, verdict: VerdictKind | null, head: string | null, body: string | null, held: number | null, };

export type Answered = { said: string, body_left: string | null, held_left: string | null, verdict_left: string | null,
/**
 * Nobody said whether the host took the verdict.
 */
verdict_unsure: boolean, };

export type RerunRequest = { key: string, repo: string, pr: number, build: string, };

export type KeptFileRequest = { key: string, repo: string, pr: number | null, branch: string | null, name: string, data: string, caption: string | null, describe: boolean, };

export type KeptFileAnswer = { waits: string | null, };

export type KeptFileGone = { key: string, repo: string, pr: number | null, branch: string | null, file: string, };

export type Done = { said: string, };

/** What each write sends, and what it hears. */
export type Writes = {
"/v1/act": { sends: ActRequest, hears: ActAnswer, },
"/v1/edit": { sends: EditRequest, hears: Done, },
"/v1/comment": { sends: CommentRequest, hears: CommentRow, },
"/v1/review/add": { sends: CommentRequest, hears: Done, },
"/v1/review/edit": { sends: KeptRequest, hears: Done, },
"/v1/review/move": { sends: MoveRequest, hears: Done, },
"/v1/review/send": { sends: SendRequest, hears: Answered, },
"/v1/viewed": { sends: ViewedRequest, hears: Done, },
"/v1/resolve": { sends: ResolveRequest, hears: Done, },
"/v1/verdict": { sends: VerdictRequest, hears: Answered, },
"/v1/build/rerun": { sends: RerunRequest, hears: Done, },
"/v1/artifact/add": { sends: KeptFileRequest, hears: KeptFileAnswer, },
"/v1/artifact/remove": { sends: KeptFileGone, hears: Done, },
};
