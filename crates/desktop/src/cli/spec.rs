use murdock_core::{brand::CLI, cli};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Safety {
    Reads,
    Here,
    Undo,
    Lease,
    LeaseOnly,
    Shown,
    Asks,
}

impl Safety {
    pub fn tag(self) -> &'static str {
        match self {
            Safety::Reads => "reads",
            Safety::Here => "local",
            Safety::Undo => "undoable",
            Safety::Lease => "leased push",
            Safety::LeaseOnly => "leased, no undo",
            Safety::Shown => "on the host",
            Safety::Asks => "asks first",
        }
    }

    pub fn says(self) -> &'static str {
        match self {
            Safety::Reads => "Only reads.",
            Safety::Here => "Writes on this machine only.",
            Safety::Undo => {
                "Changes branches and the stack here, nothing on origin. It ends with the `undo ID` that puts it back."
            }
            Safety::Lease => {
                "Can force-push, always with a lease: origin takes it only if the branch is still where it was when you asked. Prints each branch it replaced, and ends with the `undo ID` that puts it back, or with what it told the host that no undo takes back."
            }
            Safety::LeaseOnly => {
                "Can force-push, always with a lease: origin takes it only if the branch is still where it was when you asked. `undo` here does not cover it."
            }
            Safety::Shown => "Others see it on the host as soon as it runs.",
            Safety::Asks => {
                "Prints what it will do, with a code, and waits for a yes: typed at a terminal, or `--yes=CODE`. Without one, or when the plan is another by then, it changes nothing and exits 3."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Read,
    Stack,
    Publish,
    Pr,
    Agents,
    Code,
    Setup,
}

impl Group {
    pub const ALL: [Group; 7] =
        [Group::Read, Group::Stack, Group::Publish, Group::Pr, Group::Agents, Group::Code, Group::Setup];

    pub fn title(self) -> &'static str {
        match self {
            Group::Read => "Reading a change",
            Group::Stack => "Building a stack",
            Group::Publish => "Pushing and merging",
            Group::Pr => "Pull requests on the host",
            Group::Agents => "Artifacts and agents",
            Group::Code => "Code and languages",
            Group::Setup => "Setup and this machine",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Takes {
    Nothing,
    Value(&'static str),
    Code,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Flag {
    pub names: &'static [&'static str],
    pub takes: Takes,
    pub what: &'static str,
}

pub(super) const fn on(names: &'static [&'static str], what: &'static str) -> Flag {
    Flag { names, takes: Takes::Nothing, what }
}

pub(super) const fn val(names: &'static [&'static str], v: &'static str, what: &'static str) -> Flag {
    Flag { names, takes: Takes::Value(v), what }
}

// recursion: a command's `subs`, written out in `TABLE`, three levels; deep test:
// help_json_on_the_smallest_stack
#[derive(Debug, Clone, Copy)]
pub(super) struct Spec {
    pub names: &'static [&'static str],
    pub what: &'static str,
    pub safety: Safety,
    pub forms: &'static [&'static str],
    pub flags: &'static [Flag],
    pub notes: &'static [&'static str],
    pub examples: &'static [(&'static str, &'static str)],
    pub subs: &'static [Spec],
    pub after: bool,
    /// It runs and has its own `--help`, and no list, page or suggestion names it.
    pub hidden: bool,
}

impl Spec {
    const fn new(names: &'static [&'static str], safety: Safety, what: &'static str) -> Self {
        Spec {
            names,
            what,
            safety,
            forms: &[""],
            flags: &[],
            notes: &[],
            examples: &[],
            subs: &[],
            after: false,
            hidden: false,
        }
    }
    const fn forms(mut self, f: &'static [&'static str]) -> Self {
        self.forms = f;
        self
    }
    const fn flags(mut self, f: &'static [Flag]) -> Self {
        self.flags = f;
        self
    }
    const fn notes(mut self, n: &'static [&'static str]) -> Self {
        self.notes = n;
        self
    }
    const fn eg(mut self, e: &'static [(&'static str, &'static str)]) -> Self {
        self.examples = e;
        self
    }
    const fn subs(mut self, s: &'static [Spec]) -> Self {
        self.subs = s;
        self
    }
    const fn after(mut self) -> Self {
        self.after = true;
        self
    }
    const fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }

    pub fn name(&self) -> &'static str {
        self.names[0]
    }

    /// Those of its commands a person is told of.
    pub fn listed(&self) -> impl Iterator<Item = &'static Spec> + use<> {
        self.subs.iter().filter(|s| !s.hidden)
    }

    pub fn flag(&self, name: &str) -> Option<&'static Flag> {
        self.flags.iter().find(|f| f.names.contains(&name))
    }

    pub fn path(&'static self, args: &[String]) -> Vec<&'static Spec> {
        let mut out = vec![self];
        let mut here = self;
        let mut args = args;
        loop {
            let named = |i: usize, after: bool| {
                let a = args.get(i)?;
                here.subs.iter().find(|s| s.after == after && s.names.contains(&a.as_str())).map(|s| (i, s))
            };
            let asks = wants_help(args);
            let Some((i, sub)) =
                named(0, false).or_else(|| named(1, true)).or_else(|| named(0, true).filter(|_| asks))
            else {
                return out;
            };
            out.push(sub);
            here = sub;
            args = &args[i + 1..];
        }
    }
}

use Safety::{Asks, Here, Lease, LeaseOnly, Reads, Shown, Undo};

const YES: Flag = Flag {
    names: &["--yes", "-y"],
    takes: Takes::Code,
    what: "carry out the plan that was printed with CODE, or print it again if it has changed; without CODE, whatever the plan is now",
};
const DRY: Flag = on(&["--dry-run", "-n"], "print what it would do and change nothing");
const JSON: Flag = on(&["--json"], "print JSON, for a script or an agent");
const ADAPTER_OF: Flag =
    val(&["--connection"], "NAME", "that connection's, from any folder (the repository's here)");
const CONNECTION: Flag = val(
    &["--connection"],
    "CONNECTION",
    "the account to read it with, where several could: `auth` lists them",
);
const REBUILD: Flag = on(&["--rebuild"], "index the repository again first");

const NOW: Flag = on(&["--now"], "send it at once, also while its commits wait");
const WAITS: &str = "On an open pull request it waits here while the branch has commits you have not pushed, and goes out with them. It never goes over a text somebody else changed: then both stay, and a person picks (`waiting`).";
const HELD: &str = "Comments held back in your review go with it: they are shown first and wait for a yes.";
const TARGET_NOTE: &str =
    "A target is a pull request number, a branch or commit, base..head, staged, unstaged or uncommitted.";

const fn s(names: &'static [&'static str], safety: Safety, what: &'static str) -> Spec {
    Spec::new(names, safety, what)
}

pub(super) static TABLE: &[(Group, Spec)] = &[
    (
        Group::Read,
        s(&["diff"], Reads, "A change's files and hunk ids, split by kind")
            .forms(&["TARGET [--kind KIND] [--patch]"])
            .flags(&[
                val(&["--kind"], "KIND", "only code, tests, evals, docs, config or generated"),
                on(&["--patch"], "print every hunk's lines under its id"),
            ])
            .notes(&[TARGET_NOTE])
            .eg(&[
                ("diff 12 --patch", "pull request 12, every line"),
                ("diff main..HEAD --kind tests", "what this branch tests"),
            ]),
    ),
    (
        Group::Read,
        s(&["comments"], Reads, "A pull request's comments under the line each is on")
            .forms(&["PR [COMMENT] [--json]"])
            .flags(&[JSON])
            .notes(&["With COMMENT, the thread it is in as Markdown with the code it is about, as Copy gives it."]),
    ),
    (
        Group::Read,
        s(&["browse"], Reads, "The repository's files as the change leaves them")
            .forms(&["TARGET [PATH[:LINE]]", "TARGET --search TEXT"])
            .flags(&[val(&["--search"], "TEXT", "every line that has TEXT, in any file of trunk, a pull request or a commit")])
            .notes(&[TARGET_NOTE, "`trunk` is the repository's trunk as origin had it at the last fetch."])
            .eg(&[
                ("browse trunk", "what trunk's last commit is, and every file of it"),
                ("browse trunk README.md", "that file as trunk has it, whatever is checked out"),
                ("browse trunk --search plan", "the lines of trunk that say plan"),
            ]),
    ),
    (
        Group::Read,
        s(&["tags"], Reads, "A repository's tags, and what is different between two")
            .forms(&[
                "[--find TEXT] [--all] [--limit N] [--json]",
                "TAG [--from TAG|BRANCH] [--json]",
                "--pr PR [--json]",
            ])
            .flags(&[
                val(&["--find"], "TEXT", "only those with this in their name, or in their pull request's number or title"),
                on(&["--all"], "of every repository on your list"),
                val(&["--limit"], "N", "how many, the newest (50)"),
                val(&["--from"], "TAG|BRANCH", "what to compare with, in place of the tag before it"),
                val(&["--pr"], "PR", "the tags this pull request is in, the oldest first"),
                JSON,
            ])
            .eg(&[
                ("tags v1.4.0", "what came in since the tag before it"),
                ("tags --pr 12", "where pull request 12 went out"),
            ]),
    ),
    (
        Group::Read,
        s(&["check"], Reads, "Findings the change introduced, from the repository's own analysers")
            .forms(&["TARGET [--only NAME] [--json]"])
            .flags(&[val(&["--only"], "NAME", "run one of [checks] alone"), JSON])
            .notes(&[TARGET_NOTE]),
    ),
    (
        Group::Read,
        s(&["highlight"], Reads, "Why code is or is not coloured").forms(&["TARGET [PATH]"]).notes(&[TARGET_NOTE]),
    ),
    (
        Group::Read,
        s(&["link"], Reads, "The link that opens a pull request in the app, also a local one")
            .forms(&["[PR|BRANCH]… [--web] [--markdown] [--json]"])
            .flags(&[
                on(&["--web"], "print it as a web address that opens the app, for a chat, where often only those can be clicked"),
                on(&["--markdown"], "print each as a Markdown link with its title"),
                JSON,
            ])
            .notes(&[
                "The checked-out branch when none is named. The link is of the repository and not of a folder, so it opens on \
                 another computer, and after the worktree is gone. A local pull request's link opens the pull request \
                 once it is pushed. Teammates without the app need its address on the host: `url` in --json.",
            ])
            .eg(&[
                ("link 12 14 --web --markdown", "two pull requests, as lines for a chat"),
                ("link count-slack-lines", "a local pull request, by its branch"),
            ]),
    ),
    (
        Group::Read,
        s(&["open"], Here, "Open a change in the app: a checkout's, or a pull request")
            .forms(&["[PATH[:LINE]] [BASE]", "PR|BRANCH", "trunk [PATH[:LINE]]"])
            .notes(&[
                "A file or a folder of that name goes before a branch.",
                "With trunk, the repository's page: its README, its files and its pull requests.",
            ])
            .eg(&[
                ("open 12", "pull request 12"),
                ("open src/cache.rs:14", "this branch's change, at that line"),
                ("open trunk", "the repository's page"),
            ]),
    ),
    (
        Group::Stack,
        s(&["status"], Reads, "Where the checked-out branch stands, and what is next")
            .forms(&["[--json]"])
            .flags(&[JSON]),
    ),
    (
        Group::Stack,
        s(&["stack"], Reads, "The checked-out branch's stack, trunk first").forms(&["[--json]"]).flags(&[JSON]),
    ),
    (
        Group::Stack,
        s(&["branches"], Reads, "Every branch in flight and its state").forms(&["[--json]"]).flags(&[JSON]),
    ),
    (
        Group::Stack,
        s(&["local"], Reads, "Local pull requests: tracked, not on the host yet")
            .forms(&["[--json]"])
            .flags(&[JSON]),
    ),
    (
        Group::Stack,
        s(&["create"], Undo, "Start a branch on top of this one, already stacked on it")
            .forms(&["NAME [-m MESSAGE]"])
            .flags(&[val(&["--message", "-m"], "MESSAGE", "commit what is staged as its first commit")])
            .notes(&["Uncommitted work comes along."])
            .eg(&[("create cache-ttl -m \"Expire cached rows\"", "a branch with the staged work on it")]),
    ),
    (
        Group::Stack,
        s(&["up"], Here, "Check out the branch that sits on this one")
            .forms(&["[BRANCH]"])
            .notes(&["Where the stack forks, name the branch. Refuses over uncommitted work."]),
    ),
    (Group::Stack, s(&["down"], Here, "Check out the branch this one sits on")),
    (
        Group::Stack,
        s(&["top"], Here, "Check out the last branch of the stack")
            .forms(&["[BRANCH]"])
            .notes(&["Where the stack forks, name the branch."]),
    ),
    (Group::Stack, s(&["bottom"], Here, "Check out the first branch of the stack")),
    (
        Group::Stack,
        s(&["track"], Undo, "Make this branch a local pull request onto a parent")
            .forms(&["[PARENT] [--title TEXT] [--description-file FILE|-]"])
            .flags(&[
                val(&["--title"], "TEXT", "its title; the commits' otherwise"),
                val(&["--description-file"], "FILE|-", "its description, from a file or - for stdin"),
            ])
            .notes(&[
                "The parent is trunk when none is given. Run on a tracked branch, it moves it onto another parent.",
                "`pr conventions` says how titles and descriptions are written here.",
                "A line `![alt](FILE)` or `![alt](artifact:N)` in a description puts that picture or recording there: it is kept as an artifact and goes up through the connection's artifact storage, now or at push, and only its link changes. `artifact:N` with no caption of its own shows the artifact's `--caption` under it.",
                "Run in a T3 Code thread (`T3CODE_THREAD_ID`), it notes that the thread made the branch, for its link on the pull request.",
            ])
            .eg(&[("track main --title \"Cache rows\" --description-file pr.md", "a local pull request onto main")]),
    ),
    (
        Group::Stack,
        s(&["untrack"], Undo, "Forget a branch's parent and its local pull request")
            .forms(&["[BRANCH]"])
            .notes(&["The branch and its commits stay."]),
    ),
    (
        Group::Stack,
        s(&["restack"], Undo, "Rebase this branch and everything on it onto moved parents")
            .forms(&["[BRANCH] [--dry-run]"])
            .flags(&[on(&["--explain", "--dry-run", "-n"], "say whether it applies, and what conflicts if not")])
            .notes(&["Every branch moves or none does: a conflict changes nothing.",
                "A branch under it that needs a restack is named and left where it is.",
                "Nothing is pushed, unlike the app's Restack: `push` sends what moved.",
                "Origin is asked first. A branch with a commit there that is not here stays, and the commit is named."]),
    ),
    (
        Group::Stack,
        s(&["pull"], Undo, "Get what someone else pushed to a branch")
            .forms(&["[BRANCH] [--theirs] [--yes]"])
            .flags(&[on(&["--theirs"], "get only theirs: what was never pushed from here leaves the branch"), DRY, YES])
            .notes(&[
                "The way out of \"changed on origin since your last push\". Nothing is pushed.",
                "Where every commit here was on origin once, the branch is then exactly what origin has. What somebody took off there goes here too.",
                "A commit never pushed goes on top of theirs, or nothing moves and it says why. `--theirs` names those that leave the branch, and asks.",
                "Where nothing here says whether yours were on origin before, it prints the plan and asks. So does the next push of them.",
                "Where origin only has yours from before you rewrote them, there is nothing to pull.",
                "On trunk it fast-forwards, or refuses.",
            ]),
    ),
    (
        Group::Stack,
        s(&["fold"], Asks, "Fold this branch into the one under it: they are one change")
            .forms(&["[-m MESSAGE] [--yes]"])
            .flags(&[val(&["--message", "-m"], "MESSAGE", "the folded commit's message"), DRY, YES])
            .notes(&[
                "Its pull request is declined with a note where the code went; what sits on it and beside it moves too, and is pushed where it has a pull request. Where nothing is pushed, closed or put back it does not ask: `undo ID` brings all of it back.",
            ]),
    ),
    (
        Group::Stack,
        s(&["delete"], Asks, "Delete a branch and its clean worktree")
            .forms(&["BRANCH [--yes]"])
            .flags(&[DRY, YES])
            .notes(&[
                "Says how many commits are on no remote and not in trunk. What sat on it moves to its parent. A branch with an open pull request is refused. `undo` brings the branch back, not the worktree: the plan names the files git ignores there, which go for good.",
            ]),
    ),
    (
        Group::Stack,
        s(&["rename"], Asks, "Rename a branch, with its local pull request and what is stacked on it")
            .forms(&["[BRANCH] NEW [--replace-pr] [--yes]"])
            .flags(&[
                DRY,
                YES,
                on(
                    &["--replace-pr"],
                    "close the branch's open pull request and open it again from NEW; without it such a branch is refused",
                ),
            ])
            .notes(&[
                "The checked-out branch when only NEW is given. Its parent, base, title, description and artifacts move to NEW, and the branches on it stay stacked on it.",
                "A branch only this machine has is renamed at once, and `undo ID` puts the old name back.",
                "A branch origin has asks first: NEW goes up, the pull requests onto the old name are pointed at NEW, and the old name is deleted on origin. The host goes first and the rename here last; one that stopped part way is finished by running it again.",
                "No host lets a pull request change its source branch, so a branch with an open one is refused unless --replace-pr is given: it is closed with a note and opened again from NEW, and the refusal says how many approvals and comments stay behind on it.",
            ])
            .eg(&[("rename cache-rows", "the checked-out branch, as cache-rows")]),
    ),
    (
        Group::Stack,
        s(&["clean-up"], Asks, "Delete the branches here whose pull requests merged, or the finished ones you name")
            .forms(&["[BRANCH…] [--yes]"])
            .flags(&[DRY, YES])
            .notes(&["It lists the others that are finished, by why: on trunk without a pull request, declined and kept on another branch, or only kept on another branch. Those go only by name.", "Local only. `undo` brings the branches back, not the worktrees: the plan names the files git ignores there, which go for good."]),
    ),
    (
        Group::Stack,
        s(&["undo"], Asks, "Put back the last change to branches made from this checkout")
            .forms(&["[ID] [--yes]", "--list [--json]"])
            .flags(&[on(&["--list"], "what was done from this checkout, newest first, each with its ID"), JSON, DRY, YES])
            .notes(&[
                "A command that moved something ends with its ID. Without one the newest is shown, and only a person at a terminal is asked: `--yes` needs an ID.",
                "Restores branches, origin's copy of them (one push, all or none, leased on what the write left there), the stack, the checkout and what was staged.",
                "It stops rather than lose anything, and changes nothing: when a branch moved since, when trunk or a base moved on origin, or when the host was told something a push does not take back. Then it says what was told and how to put that right by hand.",
                "It covers what was done from this checkout by a command, in the window, from a phone and from another computer, also where that failed half way. The last 50 are kept for each checkout.",
            ])
            .eg(&[("undo u17", "put back what u17 did, after a yes")]),
    ),
    (
        Group::Stack,
        s(&["history"], Reads, "What the stack's record saw, newest first")
            .forms(&["[N] [--json]"])
            .flags(&[JSON]),
    ),
    (
        Group::Publish,
        s(&["push"], Lease, "Push a branch, and what is under it down to an open pull request, and open those that have none")
            .forms(&["[PR|BRANCH] [--onto BRANCH] [--draft] [--dry-run] [--yes]", "PR|BRANCH… [--draft] [--dry-run] [--yes]", "--all [--draft] [--dry-run] [--yes]", "--over BRANCH [--rewrite BRANCH] [--dry-run] [--yes]"])
            .flags(&[
                on(&["--all"], "every local pull request, parents first"),
                val(&["--onto"], "BRANCH", "open the pull request onto BRANCH, or point it there"),
                on(&["--draft"], "open them as drafts"),
                val(&["--over"], "BRANCH", "replace what someone else pushed to BRANCH with yours"),
                val(&["--rewrite"], "BRANCH", "with --over: yes to rewriting trunk or a base others build on"),
                DRY,
                YES,
            ])
            .notes(&[
                "The checked-out branch when none is named. Naming one checks nothing out and touches no file, also where the branch is checked out in another worktree. Of several, one that cannot go keeps back all of them.",
                "Opening a pull request, pointing one elsewhere, adding to somebody else's, and --over print the plan and wait for a yes. New commits on your open pull request do not, nor does `push --draft` with no branch named where your agent setup says push=draft.",
                "A push that puts back what somebody took off on origin prints that, changes nothing and ends with 3. It goes with the --yes=CODE it prints.",
                "A bare --yes is refused: the yes is to a plan a person saw, by its code.",
                "Every push is leased on your last one: if a teammate pushed since, it stops. Then `pull` takes theirs in, and `push --over BRANCH` replaces it.",
                "--rewrite is a person's word: an agent asks the user before passing it.",
            ])
            .eg(&[
                ("push --dry-run", "what would go up, and what it would replace"),
                ("push --draft", "open the pull request as a draft"),
                ("push fix-login 12", "that branch and the one #12 is from, whatever is checked out"),
            ]),
    ),
    (
        Group::Publish,
        s(&["sync"], Lease, "After merges: drop merged branches, retarget and restack what is left, push it")
            .forms(&["[--dry-run] [--yes]"])
            .flags(&[
                on(&["--dry-run", "-n"], "run it on a throwaway copy and say what it did there"),
                Flag { what: "do what was printed with CODE as well, once for each; without CODE, all it asks about", ..YES },
            ])
            .notes(&[
                "Two things it only asks about, each on its own: closing a pull request whose commits landed through one above it, and moving somebody else's. Without a yes it leaves them, does the rest, and prints the `--yes=CODE` of each. Yours that sat on a merged branch moves without asking.",
            ]),
    ),
    (
        Group::Publish,
        s(&["merge"], Asks, "Merge a stack of pull requests, bottom first")
            .forms(&["[TARGET] [--one-commit|--every-commit] [--keep-branches] [--ask-again] [--yes]"])
            .flags(&[
                on(&["--one-commit"], "each pull request lands as one commit"),
                on(&["--every-commit"], "each lands commit by commit"),
                on(&["--keep-branches"], "the merged branches stay, here and on the host"),
                on(&["--ask-again"], "ask once more for a merge the host has not made, if it is still open"),
                DRY,
                YES,
            ])
            .notes(&["Stops at the first that cannot merge and says why. A merge cannot be undone.",
                "It deletes what merged, here and on the host, and the plan names it. A branch kept with `--keep-branches` stays through every later `sync`, until you delete it."])
            .subs(&[s(&["setup"], Reads, "What stack merges need here").subs(&[s(
                &["edit"],
                Here,
                "Turn stack merges on or off, and say how they land",
            )
            .forms(&[
                "--on|--off [--one-commit|--every-commit] [--checked ID]…",
                "--one-commit|--every-commit [--checked ID]…",
                "--checked ID…",
            ])
            .flags(&[
                on(&["--on"], "turn stack merges on"),
                on(&["--off"], "turn them off"),
                on(&["--one-commit"], "each pull request lands as one commit"),
                on(&["--every-commit"], "each lands commit by commit"),
                val(&["--checked"], "ID", "a person looked at this setting and it is right"),
            ])
            .notes(&["An agent shows the user the output and asks before passing any of these."])])]),
    ),
    (
        Group::Publish,
        s(&["decline"], Asks, "Decline a pull request")
            .forms(&[
                "PR [--alone] [--delete-branches] [--reason TEXT] [--reason-file FILE|-] [--yes]",
                "PR --stack [--theirs] [--delete-branches] [--reason TEXT] [--reason-file FILE|-] [--yes]",
            ])
            .flags(&[
                on(&["--alone"], "leave what stands on it where it is"),
                on(&["--stack"], "decline every open pull request of its stack, from the top down"),
                on(&["--theirs"], "somebody else's in it too"),
                on(&["--delete-branches"], "delete the branches of what is declined on origin too"),
                val(&["--reason"], "TEXT", "why, for whoever reads it"),
                val(&["--reason-file"], "FILE|-", "the same from a file, or - for stdin"),
                DRY,
                YES,
            ])
            .notes(&[
                "An open pull request that goes to its branch goes onto what it went onto instead. No branch is rebased and nothing is pushed, so it keeps the commits. A branch there with no pull request yet goes too. Where one of yours does not have the newest commits, nothing is declined and the way to bring it up to date is printed. The declined one gets a note where its commits go on. Where one is somebody else's, a bare `--yes` is not enough. If the host refuses one, nothing is declined.",
                "With `--stack` nothing goes onto what is under it, so the work is in no open pull request afterwards. Somebody else's stays open and is named, unless `--theirs` is given and a yes by code. After a stop halfway the same command goes on with what is still open, also where PR itself is declined by then. A yes by code is asked for again. Where the host does not show for sure which stack PR was in, nothing is done and an open one to run it on is named.",
                "`--delete-branches` deletes a branch only where the branch of that name here has every commit it has on origin. It keeps trunk, a base, a fork's, somebody else's in the stack, and one that another open pull request or a branch here still needs, and says why. No branch here is deleted, and `git push origin BRANCH` puts one back. Where the host does not answer and one stays for that, the command that deletes it is printed.",
                "The reason stands on each that is declined: on Bitbucket in the place it has for that, elsewhere as a comment right before. Where the host does not take that comment, nothing is declined.",
                "Bitbucket cannot reopen a declined pull request.",
            ]),
    ),
    (
        Group::Pr,
        s(&["prs"], Reads, "Open pull requests as stacks, or every one a filter names")
            .forms(&["[FILTER…] [--limit N] [--json]"])
            .flags(&[val(&["--limit"], "N", "how many at most, with a filter (50)"), JSON])
            .eg(&[("prs is:merged author:@me", "what you have merged")]),
    ),
    (
        Group::Pr,
        s(&["pr"], Reads, "One pull request: read it, write it, review it")
            .forms(&["PR|BRANCH [--json]"])
            .flags(&[JSON])
            .notes(&["A branch name is its local pull request; its title, description and reviewers are the only things there to write. Once that is open, write it by its number."])
            .eg(&[
                ("pr 12 approve", "approve pull request 12"),
                ("pr 12 comment add \"Why 30 s?\" --at src/cache.rs:14 --commit 3f9c2ab41d07", "a comment on a line, as read on that commit"),
            ])
            .subs(&[
                s(&["new"], Undo, "Give this branch a destination, as a local pull request")
                    .forms(&["[--onto BRANCH]"])
                    .flags(&[val(&["--onto"], "BRANCH", "where it goes; where it was cut from otherwise")]),
                s(&["conventions"], Reads, "How titles and descriptions are written here"),
                s(&["show"], Reads, "Title, description, branches and state").after().forms(&["[--json]"]).flags(&[JSON]),
                s(&["title"], Reads, "Its title")
                    .after()
                    .forms(&["[--json]"])
                    .flags(&[JSON])
                    .subs(&[s(&["edit"], Shown, "Write the title").forms(&["TEXT|- [--now]"]).flags(&[NOW]).notes(&[WAITS])]),
                s(&["description"], Reads, "Its description")
                    .after()
                    .forms(&["[--json]"])
                    .flags(&[JSON])
                    .subs(&[s(&["edit"], Shown, "Write the description")
                        .forms(&["--file FILE|- [--now]", "TEXT|- [--now]"])
                        .flags(&[val(&["--file"], "FILE|-", "take it from a file, or - for stdin"), NOW])
                        .notes(&[WAITS, "An empty text is refused, so this does not clear a description.", "A line `![alt](FILE)` or `![alt](artifact:N)` in a description puts that picture or recording there: it is kept as an artifact and goes up through the connection's artifact storage, now or at push, and only its link changes. `artifact:N` with no caption of its own shows the artifact's `--caption` under it."])]),
                s(&["waiting"], Reads, "The new title or description that waits here, beside what reviewers see")
                    .after()
                    .forms(&["[--json]"])
                    .flags(&[JSON])
                    .subs(&[
                        s(&["send"], Shown, "Send it now, before the commits")
                            .forms(&["[--over] [--yes]"])
                            .flags(&[on(&["--over"], "where somebody changed the text on the host, yours takes its place, after a yes"), YES]),
                        s(&["discard"], Asks, "Throw it away; reviewers keep what they see").forms(&["[--yes]"]).flags(&[YES]),
                    ]),
                s(&["approve"], Asks, "Approve it, optionally requiring the reviewed commit").after().forms(&["[HEAD] [--yes]"]).flags(&[YES]).notes(&[HELD]),
                s(&["unapprove"], Shown, "Take your approval back").after(),
                s(&["request-changes"], Asks, "Ask for changes on the reviewed commit").after().forms(&["[HEAD] [--yes]"]).flags(&[YES]).notes(&[HELD]),
                s(&["send-review"], Asks, "Send the comments held back, with no verdict").after().forms(&["[--yes]"]).flags(&[YES]),
                s(&["unrequest-changes"], Shown, "Take your request for changes back").after(),
                s(&["draft"], Asks, "Mark it a draft, or ready for review")
                    .after()
                    .forms(&["on", "off [--yes]"])
                    .flags(&[YES])
                    .notes(&["GitHub and GitLab tell a reviewer of a draft at once, so there they are kept here until `off`, which names them and asks them."]),
                s(&["auto-merge"], Asks, "Merge the reviewed commit when the builds pass, or cancel it")
                    .after()
                    .forms(&["HEAD --into BRANCH [--yes]", "cancel [--yes]"])
                    .flags(&[val(&["--into"], "BRANCH", "the branch you read it into; it stops where that is another now"), YES])
                    .notes(&["`checks` prints the commit and the branch to give. New commits cancel auto-merge. The source branch stays."]),
                s(&["checks"], Reads, "What the host requires before it merges this, and what is missing").after().forms(&["[--json]"]).flags(&[JSON]),
                s(&["commits"], Reads, "Its commits, the oldest first")
                    .after()
                    .forms(&["[--json]"])
                    .flags(&[JSON])
                    .notes(&["`diff SHA` reads one of them."]),
                s(&["reviewers"], Reads, "Who reviews it, and what each said")
                    .after()
                    .forms(&["[--json]"])
                    .flags(&[JSON])
                    .notes(&["On a branch, whom it asks once it is pushed: the repository's default reviewers until you add or remove one."])
                    .subs(&[
                        s(&["add"], Shown, "Ask one").forms(&["NAME"]),
                        s(&["remove"], Shown, "Take one off").forms(&["NAME"]),
                        s(&["rerequest"], Shown, "Ask one again").forms(&["NAME"]),
                    ]),
                s(&["comment"], Shown, "Add, edit, resolve or delete a comment")
                    .after()
                    .forms(&["add TEXT|-", "add TEXT|- --at PATH:LINE --commit HEAD", "ID edit TEXT|-", "ID resolve|reopen", "ID delete [--yes]"])
                    .flags(&[
                        val(&["--at"], "PATH:LINE", "the line of the new file it is about; needs --commit"),
                        val(&["--commit"], "HEAD", "the commit you read that line on (`diff` prints it)"),
                        YES,
                    ])
                    .notes(&["Deleting shows the comment and waits for a yes.", "A comment on a line is refused when the pull request has commits after HEAD."]),
                s(&["attach"], Shown, "Put a picture in the description").after().forms(&["FILE [ALT]"]),
            ]),
    ),
    (
        Group::Pr,
        s(&["threads"], Shown, "Answer a conversation on a pull request")
            .forms(&["COMMAND …"])
            .subs(&[s(&["reply"], Shown, "Reply under a comment's thread").forms(&["PR COMMENT TEXT|-"])]),
    ),
    (
        Group::Pr,
        s(&["builds"], Reads, "A pull request's CI runs, and why one failed")
            .forms(&["PR [RUN] [--step NAME] [--log] [--full|--lines N] [--tests] [--json]"])
            .flags(&[
                val(&["--step"], "NAME", "one step of the run"),
                on(&["--log"], "the failed steps' last 80 lines"),
                on(&["--full"], "the whole log"),
                val(&["--lines"], "N", "how many lines of it"),
                on(&["--tests"], "the tests that failed"),
                JSON,
            ])
            .eg(&[("builds 12 --log --tests", "why pull request 12 is red")])
            .subs(&[s(&["rerun"], Shown, "Start a run again on the host").after().forms(&["NAME"])]),
    ),
    (
        Group::Pr,
        s(&["issues"], Reads, "The tracker's tasks a pull request names, or those you name")
            .forms(&["PR", "KEY…"])
            .subs(&[s(&["move"], Shown, "Move tasks to another status, on the tracker")
                .forms(&["KEY… --to STATUS"])
                .flags(&[val(&["--to"], "STATUS", "where to")])]),
    ),
    (
        Group::Pr,
        s(&["members"], Reads, "Who can review, with the handle that mentions each")
            .forms(&["[QUERY] [--json]"])
            .flags(&[JSON])
            .subs(&[s(&["default"], Reads, "Whom a new pull request asks")
                .notes(&["Where the host has no such list, the one you make here."])
                .subs(&[
                    s(&["add"], Here, "Put one on the list here").forms(&["NAME"]),
                    s(&["remove"], Here, "Take one off it").forms(&["NAME"]),
                ])]),
    ),
    (
        Group::Agents,
        s(&["artifact", "artifacts"], Reads, "Files with a change: pictures, recordings, pages, reports, anything")
            .forms(&["[PR] [--branch BRANCH]"])
            .flags(&[val(&["--branch"], "BRANCH", "another branch's")])
            .notes(&[
                "One kept here has a number and stays on this computer until it is sent. One on the pull request has a name, and every reviewer sees it.",
                "GitHub keeps the published ones itself, with every version; on Bitbucket and GitLab each is one comment of yours per name, its files put up through the artifact adapter. Replacing one asks first where no earlier version is kept, or where it is a teammate's: on Bitbucket and GitLab theirs stays beside yours, on GitHub yours becomes its newest version. Taking one off always asks. A page is read as its text here, never run.",
            ])
            .subs(&[
                s(&["list"], Reads, "What is on the pull request, by name, then what is kept here, by number")
                    .forms(&["[PR|BRANCH|--branch BRANCH]"])
                    .flags(&[val(&["--branch"], "BRANCH", "another branch's")]),
                s(&["show"], Reads, "One as it reads; a page as its text")
                    .forms(&["NAME [PR]", "N [PR|--branch BRANCH]"])
                    .flags(&[val(&["--branch"], "BRANCH", "another branch's, by its number there")]),
                s(&["add"], Here, "Keep a file with the change")
                    .forms(&["FILE [--caption TEXT] [--describe] [--branch BRANCH]"])
                    .flags(&[
                        val(&["--caption"], "TEXT", "what it shows"),
                        on(&["--describe"], "also put the picture in the description, on the host if it is there"),
                        val(&["--branch"], "BRANCH", "another branch's change"),
                    ])
                    .notes(&[
                        "`--describe` puts it at the description's end; to put it in the middle, write `![alt](artifact:N)` there instead.",
                        "Its `--caption` is what shows under the picture in the description, in the form the host draws (Bitbucket's own caption; on GitHub and GitLab an emphasised line joined under it); the alt shows on no page. `artifact:N` written with no caption of its own takes it.",
                    ]),
                s(&["remove"], Here, "Take one kept here off the list; its file stays in the store")
                    .forms(&["N|FILENAME [--branch BRANCH]"])
                    .flags(&[val(&["--branch"], "BRANCH", "another branch's")]),
                s(&["send"], Shown, "Send pictures waiting for the description")
                    .forms(&["[BRANCH|--branch BRANCH]"])
                    .flags(&[val(&["--branch"], "BRANCH", "another branch's")]),
                s(&["publish"], Asks, "Put a .md or .html file on the pull request by name, or a new version of one")
                    .forms(&["FILE [--name NAME] [--commit REV] [PR] [--dry-run] [--yes]"])
                    .flags(&[
                        val(&["--name"], "NAME", "what it is called; the file's name without its ending by default"),
                        val(&["--commit"], "REV", "the commit it describes; the pull request's head by default"),
                        DRY,
                        YES,
                    ]),
                s(&["unpublish"], Asks, "Take one off the pull request").forms(&["NAME [PR] [--dry-run] [--yes]"]).flags(&[DRY, YES]),
                s(&["setup"], Reads, "How HTML ones open in the app on this system, and the command that would open them inside it")
                    .forms(&[""]),
                s(&["storage"], Reads, "Where a connection's pictures and artifacts go").forms(&["[status]"]).subs(&[
                    s(&["setup"], Reads, "The steps for your agent to set one up, change it or take it away")
                        .forms(&["[CONNECTION]"])
                        .notes(&["Copy the prompt from Settings › Artifacts and paste it into your agent in any folder."]),
                    s(&["set"], Asks, "Have a connection upload with a program")
                        .forms(&["CONNECTION PROGRAM [--yes]"])
                        .flags(&[YES])
                        .notes(&["PROGRAM is a command line, in quotes. It is started once first, and nothing is set if it does not answer."])
                        .eg(&[("artifact storage set work '~/bin/upload-to-s3'", "pictures for `work` go through that program")]),
                    s(&["clear"], Asks, "Take a connection's adapter away")
                        .forms(&["CONNECTION [--yes]"])
                        .flags(&[YES])
                        .notes(&["A program that `artifact storage setup` had written for it is deleted as well."]),
                    s(&["status"], Reads, "Where they go or why nowhere, and what its program can do").forms(&["[--connection NAME]"]).flags(&[ADAPTER_OF]),
                    s(&["downloads"], Here, "Put them in the repository's Downloads, or not (Bitbucket)")
                        .forms(&["CONNECTION on|off"])
                        .notes(&["On unless said otherwise, where no program of your own is set. Files already there stay."]),
                    s(&["put"], Shown, "Upload a file").forms(&["FILE [--connection NAME]"]).flags(&[ADAPTER_OF]),
                    s(&["fetch"], Here, "Fetch one, or a pull request's attachment").forms(&["URL", "NAME PR"]),
                    s(&["attachments"], Reads, "A pull request's attachments, and which are yours").forms(&["PR"]),
                    s(&["allow"], Here, "Let the adapter reach what it needs to attach files"),
                ]),
            ]),
    ),
    (
        Group::Agents,
        s(&["t3"], Reads, "T3 Code threads about a change").forms(&["COMMAND …"]).subs(&[
            s(&["thread"], Reads, "The thread that worked on a branch").forms(&["[BRANCH]"]),
            s(&["resolve"], Lease, "Have that thread resolve a conflict").forms(&["TARGET"]),
        ]),
    ),
    (
        Group::Code,
        s(&["intel"], Reads, "What code declares, and where its names are written")
            .forms(&["COMMAND …"])
            .notes(&["Built from syntax trees, not a compiler: a mention is a name that matches."])
            .subs(&[
                s(&["entrypoints"], Reads, "The routes, jobs and screens a change reaches")
                    .forms(&["TARGET [--all] [--json]"])
                    .flags(&[on(&["--all"], "also those more than five calls away"), JSON, REBUILD])
                    .hidden(),
                s(&["impact"], Reads, "What it declares or edits, and every place that writes those names")
                    .forms(&["TARGET [--json]"])
                    .flags(&[JSON, REBUILD]),
                s(&["uses"], Reads, "Every place a name is written")
                    .forms(&["NAME… [--calls] [--json]"])
                    .flags(&[on(&["--calls"], "only where it is called"), JSON, REBUILD]),
                s(&["peek"], Here, "A name’s declarations, most likely first. The code of a library that is not here can be fetched")
                    .forms(&["NAME [--from PATH] [--at LINE[:COLUMN]] [--rev REV] [--on RECEIVER] [--here] [--fetch] [--lines N] [--json]"])
                    .flags(&[
                        val(&["--from"], "PATH", "the file it is read in"),
                        val(&["--at"], "LINE[:COLUMN]", "where in it, for the exact declaration"),
                        val(&["--rev"], "REV", "the version of it that is read, else the one on disk"),
                        val(&["--on"], "RECEIVER", "what it is called on"),
                        on(&["--here"], "that file alone, with no index"),
                        on(&["--fetch"], "your yes to fetching the library it offers, kept for this project"),
                        val(&["--lines"], "N", "how much of each to print"),
                        JSON,
                        REBUILD,
                    ]),
                s(&["symbols"], Reads, "A file's declarations").forms(&["PATH"]),
                s(&["doors"], Reads, "The front doors found in one file").forms(&["PATH"]).hidden(),
                s(&["tree"], Reads, "A file's syntax tree")
                    .forms(&["PATH [--lines A-B] [--all]"])
                    .flags(&[val(&["--lines"], "A-B", "only those lines"), on(&["--all"], "punctuation too")]),
                s(&["deps"], Reads, "Where libraries' sources are, and what a file imports")
                    .forms(&["[PATH] [--json]"])
                    .flags(&[JSON]),
                s(&["index"], Reads, "What the index holds, and the grammars").forms(&["[--rebuild]"]).flags(&[REBUILD]),
            ]),
    ),
    (
        Group::Code,
        s(&["reach"], Reads, "Label and check what Reach finds").forms(&["COMMAND …"]).subs(&[
            s(&["label"], Reads, "A commit's doors, and what was said of each").forms(&["REV"]).subs(&[
                s(&["mark"], Here, "Say whether a reviewer should open them")
                    .forms(&["REV N[,N…] real|wrong [WHY]"]),
                s(&["missed"], Here, "Write down one it should list and does not").forms(&["REV LABEL PATH [WHY]"]),
                s(&["gap"], Here, "Write down one that is not found and may stay so")
                    .forms(&["LABEL PATH WHY [--rev REV]"])
                    .flags(&[val(&["--rev"], "REV", "of that commit alone, not of every one")]),
                s(&["rename"], Here, "Keep a verdict under the name a door has now")
                    .forms(&["REV LABEL PATH NEW_LABEL NEW_PATH"]),
                s(&["drop"], Here, "Take a verdict away")
                    .forms(&["LABEL PATH [--rev REV]"])
                    .flags(&[val(&["--rev"], "REV", "of that commit, not of every one")]),
            ]),
            s(&["why"], Reads, "One door's chain, line by line").forms(&["REV N"]),
            s(&["check"], Here, "What the packs see and stopped seeing, and recall and precision over the repository's labels")
                .forms(&["[--since REV] [--save]"])
                .flags(&[
                    val(&["--since"], "REV", "compare what the packs see with this commit, not with where the branch left trunk"),
                    on(&["--save"], "keep the score to compare with"),
                ]),
            s(&["teach"], Reads, "For an agent: how to teach Reach a missing door, in this clone").forms(&["[FOLDER]"]),
            s(&["map"], Here, "For an agent: how to map this folder of repositories, so that any agent can say which app a commit broke")
                .forms(&["[--to FOLDER]"])
                .flags(&[val(&["--to"], "FOLDER", "where the map is kept, outside every repository")]),
        ]).hidden(),
    ),
    (
        Group::Code,
        s(&["frameworks"], Reads, "Which framework packs apply here, and why").forms(&["[list]"]).subs(&[
            s(&["list"], Reads, "Every pack and whether it applies"),
            s(&["test"], Here, "Run the packs' own samples")
                .forms(&["[NAME] [--bless]"])
                .flags(&[on(&["--bless"], "write what they find as what is expected")]),
            s(&["sign"], Here, "For the catalog's maintainer: sign packs")
                .forms(&["DIR --key FILE"])
                .flags(&[val(&["--key"], "FILE", "the 32-byte hex seed")]),
            s(&["keygen"], Reads, "For the catalog's maintainer: print a new key"),
        ]).hidden(),
    ),
    (
        Group::Code,
        s(&["packs"], Reads, "Language packs: the grammars that colour and index code").forms(&["[list]"]).subs(&[
            s(&["list"], Reads, "Every pack installed or built in"),
            s(&["status"], Reads, "How well names in each repository can be looked up, and which of its languages are coloured")
                .forms(&["[--json]"])
                .flags(&[JSON]),
            s(&["fetch"], Here, "Fetch what they are missing, as the window does by itself")
                .forms(&["[--json]"])
                .flags(&[JSON])
                .notes(&["Exits 1 when something did not come. `status` says what and why."]),
            s(&["add"], Asks, "Fetch a grammar's release and show it before trusting it")
                .forms(&["NAME|URL [--rev TAG] [--ext A,B] [--name NAME] [--wasm NAME] [--expect SHA256] [--yes]"])
                .flags(&[
                    val(&["--rev"], "TAG", "which release"),
                    val(&["--ext"], "A,B", "the file endings it claims"),
                    val(&["--name"], "NAME", "what to call it"),
                    val(&["--wasm"], "NAME", "which parser of the release"),
                    val(&["--expect"], "SHA256", "refuse anything but these bytes"),
                    YES,
                ]),
            s(&["install"], Asks, "The same from a directory")
                .forms(&["DIR [--expect SHA256] [--yes]"])
                .flags(&[val(&["--expect"], "SHA256", "refuse anything but these bytes"), YES]),
            s(&["remove"], Here, "Take one out").forms(&["NAME[@VERSION]"]),
            s(&["use"], Here, "Which version is read")
                .forms(&["NAME VERSION|--default"])
                .flags(&[on(&["--default"], "the newest")]),
            s(&["pin"], Here, "Which version this project reads")
                .forms(&["NAME VERSION|--none"])
                .flags(&[on(&["--none"], "no pin")]),
            s(&["update"], Asks, "Fetch newer releases").forms(&["[NAME] [--yes]"]).flags(&[YES]),
            s(&["retry"], Here, "Try a pack that failed to load again").forms(&["NAME"]),
            s(&["teach"], Reads, "All that an agent needs to teach the app a language that nothing here reads")
                .forms(&["NAME [--json]"])
                .flags(&[JSON])
                .notes(&["Run it inside a project in that language. It writes nothing."]),
            s(&["try"], Here, "Try what was written for it on its sample, and read files by it once all of that passes")
                .forms(&["NAME [--json]", "NAME --in DIR [--all] [--json]", "NAME --tree FILE"])
                .flags(&[
                    val(&["--in"], "DIR", "only look what it finds in a real project"),
                    on(&["--all"], "every name it finds there, not some"),
                    val(&["--tree"], "FILE", "print a file as the parser sees it, to write queries"),
                    JSON,
                ])
                .notes(&["Exits 1 where something is wrong, and says what to write instead."]),
            s(&["sign"], Here, "For the list's maintainer: sign the list of languages in a folder")
                .forms(&["DIR --number N --key FILE"])
                .flags(&[
                    val(&["--number"], "N", "of this list, one more than the last"),
                    val(&["--key"], "FILE", "the 32-byte hex seed"),
                ]),
            s(&["allow"], Asks, "Turn on Exact ⌘-click here: the languages' own tools say where a name is declared")
                .forms(&["[--yes]"])
                .flags(&[YES])
                .notes(&["Prints what they may run. A bare --yes is none here: it is a person's to give."]),
            s(&["forget"], Here, "Take that back, or say no: the window does not ask about it here again"),
        ]),
    ),
    (
        Group::Setup,
        s(&["doctor"], Reads, "Check git, origin, the host, tokens and the stack, and say what to fix")
            .forms(&["[--json]"])
            .flags(&[JSON])
            .notes(&["Exits 1 when something is broken."]),
    ),
    (
        Group::Setup,
        s(&["auth"], Reads, "Connect an account, and what each one's token may do")
            .forms(&["[CONNECTION] [--json]"])
            .flags(&[JSON])
            .subs(&[
                s(&["add"], Here, "Connect an account, or give one a new token")
                    .forms(&["github|bitbucket|gitlab [--name NAME] [--email ADDRESS] [--workspace NAME]… [--token-file FILE|-]"])
                    .flags(&[
                        val(&["--name"], "NAME", "what to call it, for a second account on one host"),
                        val(&["--email"], "ADDRESS", "the account's email, which Bitbucket asks for"),
                        val(&["--workspace"], "NAME", "a workspace or group the token cannot list by itself"),
                        val(&["--token-file"], "FILE|-", "read the token from a file, or - for stdin"),
                    ])
                    .notes(&[
                        "At a terminal it says which token to make and asks for it, unseen. The host checks it before anything is saved, and it goes to the system's secret store.",
                        "A token is a person's to make and to type: an agent asks for it in a file, never in the conversation.",
                        "On an account that is here, --email or --workspace alone changes that and keeps the token.",
                    ])
                    .eg(&[
                        ("auth add github", "and paste the token when it asks"),
                        ("auth add bitbucket --email ada@example.com --token-file token.txt", "for a script"),
                    ]),
                s(&["forget"], Here, "Ask the host again what its token may do").forms(&["CONNECTION"]),
            ]),
    ),
    (
        Group::Setup,
        s(&["secrets"], Reads, "Where tokens are kept").forms(&["[status]"]).subs(&[
            s(&["status"], Reads, "Where each token is read from"),
        ]),
    ),
    (
        Group::Setup,
        s(&["repos"], Reads, "The repositories you added, and what each still needs")
            .forms(&["[--json]", "DIR [--json]"])
            .flags(&[JSON])
            .notes(&[
                "A clone in a folder that `repos add` was given is listed too, added or not. With DIR: every clone and worktree under it.",
                "NAME is WORKSPACE/REPO, or REPO alone where only one has it. An unclear one lists what it could be.",
            ])
            .eg(&[
                ("repos search foghorn", "find it on your hosts"),
                ("repos add ~/code/api", "a clone that is there"),
                ("repos add ~/code", "all clones in a folder, and what is cloned there later"),
                ("repos add foghorn-sync seed-drawer loft-pitch", "several at once"),
            ])
            .subs(&[
                s(&["list"], Reads, "Every repository here").forms(&["[--json]"]).flags(&[JSON]),
                s(&["search"], Reads, "Find one on your hosts by its name")
                    .forms(&["[WORD…] [--json]"])
                    .flags(&[JSON])
                    .notes(&["Without a WORD it lists the ones you worked in lately, then those last changed."]),
                s(&["add"], Here, "Add clones that are there, folders of clones, or repositories of a host to read without one")
                    .forms(&["PATH|NAME… [--connection CONNECTION]"])
                    .flags(&[CONNECTION])
                    .notes(&["Of a folder of clones, all join the list, and so does what is cloned there later: `repos hide` with that folder ends it.", "One that is unclear stops them all: nothing is added."]),
                s(&["hide", "remove"], Here, "Take one off the list; its folder stays").forms(&["NAME|PATH"]),
                s(&["unhide"], Here, "Put it back").forms(&["NAME|PATH"]),
            ]),
    ),
    (
        Group::Setup,
        s(&["clone"], Here, "Clone a repository and add it")
            .forms(&["NAME [DIR] [--connection CONNECTION]"])
            .flags(&[CONNECTION])
            .notes(&[
                "NAME is WORKSPACE/REPO, its clone address, or REPO alone where only one has it. `github:`, `bitbucket:` or `gitlab:` before it says which host.",
                "Without DIR it goes beside the other clones of its owner, or into the one folder that `repos add` was given. One that is cloned already is not cloned again.",
            ])
            .eg(&[("clone baltic-marina-guild/foghorn-sync", "beside what is cloned of baltic-marina-guild"), ("clone foghorn-sync ~/boats", "into a folder of your own")]),
    ),
    (
        Group::Setup,
        s(&["theme", "themes"], Reads, "Themes, and which is on").forms(&["[show]"]).subs(&[
            s(&["show", "list"], Reads, "Every theme and the one picked"),
            s(&["set"], Here, "Pick one").forms(&["ID"]),
            s(&["clear"], Here, "Back to the default"),
            s(&["new"], Here, "Start a theme file")
                .forms(&["ID [--dark|--light]"])
                .flags(&[on(&["--dark"], "a dark one (the default)"), on(&["--light"], "a light one")]),
            s(&["roles"], Reads, "The colours a theme can set"),
            s(&["check"], Reads, "Code colours too faint to read").forms(&["[ID]"]),
        ]),
    ),
    (
        Group::Setup,
        s(&["browser"], Reads, "The browser link that carries pictures to Bitbucket").forms(&["[status]"]).subs(&[
            s(&["status"], Reads, "Whether it is linked and signed in"),
            s(&["install"], Here, "Install the extension's host").forms(&["DIR"]),
            s(&["link"], Here, "Tie the browser to a connection"),
            s(&["reload"], Here, "Have the extension read its files again"),
            s(&["fetch"], Here, "Fetch one picture").forms(&["URL"]),
        ]).hidden(),
    ),
    (
        Group::Setup,
        s(&["bring"], Asks, "Your accounts, repositories and settings from your other computer, over Tailscale")
            .forms(&["[COMPUTER] [--yes]"])
            .flags(&[YES])
            .notes(&[
                "Without a name it lists your computers. With one it asks there and shows a number. Nothing leaves that computer before a person says yes on it, where it shows the same number.",
                "Nothing here is replaced without a yes. The accounts and tokens that are here stay.",
                "Folders do not come over: it looks through the home folder, two folders down, for clones of what came.",
            ])
            .subs(&[
                s(&["send"], Shown, "Be asked where no window is open, and send it")
                    .forms(&["[NUMBER]"])
                    .notes(&["Sends to the computer that shows NUMBER. At a terminal it asks. The number is a person's to read out: it stands for their yes."]),
                s(&["on"], Here, "Let your other computers ask this one"),
                s(&["off"], Here, "Let none ask"),
            ])
            .eg(&[("bring desk", "on the new computer, and say yes on desk")]),
    ),
    (
        Group::Setup,
        s(&["serve"], Here, "Let paired machines read this one")
            .forms(&["[--bind ADDR|--tailscale] [--port N]"])
            .flags(&[
                val(&["--bind"], "ADDR", "the address to listen on (127.0.0.1)"),
                on(&["--tailscale"], "listen on this machine's tailnet address"),
                val(&["--port"], "N", "the port"),
            ]),
    ),
    (
        Group::Setup,
        s(&["machines"], Reads, "This machine, and which may reach it").forms(&["[whoami]"]).subs(&[
            s(&["whoami"], Reads, "This machine's name and id"),
            s(&["rename"], Here, "Name it").forms(&["NAME"]),
            s(&["list"], Reads, "The machines paired with it"),
            s(&["pair"], Here, "Print a one-time code for a phone or another machine")
                .forms(&["[--act] [--ttl MIN] [--url URL]"])
                .flags(&[
                    on(&["--act"], "it may also push, merge and answer reviews from here"),
                    val(&["--ttl"], "MIN", "how long the code lasts (10)"),
                    val(&["--url"], "URL", "the address to put in it (where `serve` last listened)"),
                ]),
            s(&["revoke"], Here, "Shut a machine out, from its next request").forms(&["ID|NAME"]),
        ]),
    ),
    (
        Group::Setup,
        s(&["remote"], Reads, "Machines this one is paired with, and working on them")
            .forms(&["[NAME]"])
            .subs(&[
                s(&["list"], Reads, "Every paired machine, and whether it answers"),
                s(&["add"], Here, "Pair with one").forms(&["URL CODE"]),
                s(&["forget"], Here, "Let go of one").forms(&["NAME"]),
                s(&["prs"], Reads, "Its repositories' branches and pull requests").after(),
                s(&["push"], LeaseOnly, "Push a branch from its checkout")
                    .after()
                    .forms(&["BRANCH [--repo ID]"])
                    .flags(&[val(&["--repo"], "ID", "which repository, when several have the branch")])
                    .notes(&["Never rewrites trunk or a base."]),
            ]),
    ),
    (
        Group::Setup,
        s(&["usage"], Reads, "Days used, and how every flow went")
            .forms(&["[--machines] [--json]"])
            .flags(&[on(&["--machines"], "paired machines' too"), JSON]),
    ),
    (
        Group::Setup,
        s(&["refresh"], Here, "Have the open window read something again")
            .forms(&["[config|stack|pr|packs]"])
            .notes(&["The word is what changed. Everything when left out."]),
    ),
    (Group::Setup, s(&["lab"], Here, "The app's components on sample data").forms(&["[SCENE]"])),
    (
        Group::Setup,
        s(&["completions"], Reads, "Print completion for a shell")
            .forms(&["bash|zsh|fish"])
            .eg(&[(concat!("completions fish > ~/.config/fish/completions/", cli!(), ".fish"), "for fish, for good")])
            .notes(&[concat!("For bash or zsh, put `source <(", cli!(), " completions bash)` (or zsh) in the shell's rc file.")]),
    ),
    (
        Group::Setup,
        s(&["update"], Asks, "Put the newest release in this one's place")
            .forms(&["[--yes]", "--check [--json]", "--back [--yes]"])
            .flags(&[
                on(&["--check"], "only say whether there is one"),
                on(&["--back"], "return to the version before this one, kept beside it"),
                YES,
                JSON,
            ])
            .notes(&[
                "A release is signed, and one that does not start on this machine is never put in place.",
                "An open window keeps running its own version until it is restarted.",
            ]),
    ),
    (
        Group::Setup,
        s(&["feedback"], Here, "Open a new issue on GitHub about a problem or an idea, filled in")
            .forms(&["[TEXT|-] [--idea] [--json]", "--crash [--json]"])
            .flags(&[
                on(&["--idea"], "an idea, and not a problem"),
                on(&["--crash"], "the report of the last crash, which a window that does not open cannot ask about"),
                JSON,
            ])
            .notes(&["It prints the address, and at a terminal opens it in the browser. An issue is public, and nothing is posted before you press Submit there."]),
    ),
    (
        Group::Agents,
        s(&["rules"], Reads, "How an agent works in this repository, as the person set it up"),
    ),
    (
        Group::Agents,
        s(&["setup"], Reads, "Set up your agents for the repositories you pick")
            .notes(&[
                "Copy the prompt from Settings › Agents and paste it into your agent in any folder.",
            ])
            .subs(&[
                s(&["apply"], Asks, "Save your choices and update your agents' instructions")
                    .forms(&["[KEY=VALUE]… [--agent NAME]… [--pointer FILE] [--yes]"])
                    .flags(&[
                        val(&["--agent"], "NAME", "update the instructions for claude or codex"),
                        val(&["--pointer"], "FILE", "another agent's own instruction file, outside every repository"),
                        YES,
                    ])
                    .notes(&[
                        "With no new choices, update the instructions and keep your settings.",
                        "`setup` lists the answers.",
                    ])
                    .eg(&[
                        ("setup apply --agent claude", "set it up with the defaults"),
                        ("setup apply push=ask", "change one answer"),
                    ]),
                s(&["clear"], Asks, "Clear your agent setup")
                    .forms(&["[--yes]"])
                    .flags(&[YES]),
                s(&["share"], Asks, "Share your setup with a team through its repository")
                    .forms(&["[DIR] [--yes]"])
                    .flags(&[YES])
                    .notes(&["DIR is a clone; left out, the one you are in. Teammates get it when it is merged."]),
                s(&["unshare"], Asks, "Remove the shared setup from a repository")
                    .forms(&["[DIR] [--yes]"])
                    .flags(&[YES]),
            ]),
    ),
    (
        Group::Setup,
        s(&["version", "--version", "-V"], Reads, "The version and the commit it was built from")
            .forms(&["[--about]", "[--check]", "[--licences]"])
            .flags(&[
                on(&["--about"], "also when it was built, whether it is a release, and the system, for a bug report"),
                on(&["--check"], "also prove this build can run its language packs"),
                on(&["--licences"], "the licences of the work of others a release carries"),
            ]),
    ),
    (
        Group::Setup,
        s(&["help", "--help", "-h"], Reads, "This list, or one command")
            .forms(&["[COMMAND…]", "--json", "--markdown"])
            .flags(&[
                on(&["--json"], "every command as JSON, for an agent"),
                on(&["--markdown"], "the page docs/cli.md is"),
            ]),
    ),
];

/// Every command a person is told of.
pub(super) fn listed() -> impl Iterator<Item = &'static (Group, Spec)> {
    TABLE.iter().filter(|(_, s)| !s.hidden)
}

pub(super) fn find(name: &str) -> Option<&'static Spec> {
    TABLE.iter().map(|(_, s)| s).find(|s| s.names.contains(&name))
}

pub(super) fn nearest<'a>(word: &str, among: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    among
        .filter(|n| n.len() > 1)
        .map(|n| (distance(word, n), n))
        .filter(|(d, n)| *d <= 1 + n.trim_start_matches('-').len() / 5 && *d < word.len())
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n)
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut d = (rows[i - 1][j] + 1)
                .min(row[j - 1] + 1)
                .min(rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(rows[i - 2][j - 2] + 1);
            }
            row.push(d);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// Asked anywhere but after `--`.
pub(super) fn wants_help(args: &[String]) -> bool {
    before_dashes(args).iter().any(|a| a == "--help" || a == "-h")
}

pub(super) fn before_dashes(args: &[String]) -> &[String] {
    &args[..args.iter().position(|a| a == "--").unwrap_or(args.len())]
}

pub(super) fn called(path: &[&'static Spec]) -> String {
    let mut out = CLI.to_string();
    for (i, s) in path.iter().enumerate() {
        if s.after {
            out.push_str(match path[i - 1].name() {
                "remote" => " NAME",
                _ => " PR",
            });
        }
        out.push(' ');
        out.push_str(s.name());
    }
    out
}
