#!/usr/bin/env python3
"""A made-up home for the first run: nothing connected, clones in a few folders, and a host with many repositories.

  scripts/first-run-world.py DIR [--bare] [--empty] [--many]

--bare: no clone on the computer, and nothing touched lately. --empty: a host with no repository. --many: 60 more.
It prints the MURDOCK_FAKE_TEAM to run with (docs/ui-flow.md). An edit of that file is what the host does next.
"""

import json
import os
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
NOW = datetime.now(timezone.utc)
ME = "Astrid Holm"

FILES = {
    "Cargo.toml": '[package]\nname = "billing"\nversion = "0.1.0"\n',
    "src/limits.rs": """/// What a workspace pays for, and what that buys it.
pub enum Plan {
    Free,
    Team,
}

impl Plan {
    pub fn per_minute(&self) -> u32 {
        match self {
            Plan::Free => 60,
            Plan::Team => 600,
        }
    }
}
""",
    "web/invoices.ts": """import { request } from "./client";

export interface Invoice {
  id: string;
  total: number;
}

export async function loadInvoices(month: string): Promise<Invoice[]> {
  const res = await request(`/invoices?month=${month}`);
  return res.json();
}
""",
    "web/client.ts": """export async function request(path: string): Promise<Response> {
  return fetch(`/api${path}`);
}
""",
    "app/Ledger.kt": """package acme.ledger

data class Entry(val id: Long, val cents: Long)

class Ledger(private val entries: List<Entry>) {
    fun total(): Long = entries.sumOf { it.cents }
}
""",
    "infra/main.tf": 'resource "aws_sqs_queue" "invoices" {\n  name = "invoices"\n}\n',
    "db/close.sql": "select id, sum(cents) from entries group by id;\n",
}

# What a branch changes, whoever wrote it.
CHANGES = {
    "src/limits.rs": ("Plan::Team => 600,", "Plan::Team => 600 + BURST,"),
    "web/invoices.ts": ("  return res.json();", "  const page: Invoice[] = await res.json();\n  return page;"),
    "app/Ledger.kt": (
        "    fun total(): Long = entries.sumOf { it.cents }",
        "    /** Closed months do not count. */\n    fun total(open: Boolean = true): Long =\n"
        "        if (open) entries.sumOf { it.cents } else 0L",
    ),
    "infra/main.tf": ('  name = "invoices"', '  name = "invoices"\n  message_retention_seconds = 1209600'),
}


def ago(**by):
    return (NOW - timedelta(**by)).strftime("%Y-%m-%dT%H:%M:%SZ")


def who(name, approved=False):
    return {"name": name, "approved": approved, "changes_requested": False, "asked_again": False, "is_me": name == ME}


def pr(branch, title, at, author=None, reviewers=(), **rest):
    return {"branch": branch, "title": title, "at": at, "reviewers": list(reviewers), "author": author, **rest}


REPOSITORIES = {
    "billing-api": [
        pr("pay-412-rate-limits", "PAY-412 Per-workspace rate limits on the usage endpoints", ago(hours=2),
           reviewers=[who("Casey Lund", True), who("Jun Park")]),
        pr("chart-tooltip-dates", "Chart tooltips show dates in the workspace's timezone", ago(hours=5),
           "Casey Lund", [who(ME), who("Dana Wu", True)]),
        pr("pay-398-empty-invoices", "PAY-398 Empty state when a workspace has no invoices yet", ago(days=5), draft=True),
        pr("pay-420-refunds", "PAY-420 Refunds keep the plan they were billed on", ago(days=1),
           reviewers=[who("Jun Park")]),
    ],
    "web-console": [
        pr("keyboard-filter", "Filter workspaces from the keyboard", ago(days=1), "Jun Park", [who(ME)]),
        pr("icon-components", "Icons are components, one file each", ago(days=1), reviewers=[who("Alex Roy")]),
        pr("quiet-toasts", "Toasts stay out of the way of the totals", ago(days=2), reviewers=[who("Alex Roy")]),
    ],
    "billing-web": [
        pr("invoice-months", "Invoices load a month at a time", ago(days=3),
           reviewers=[who("Casey Lund", True), who("Dana Wu")]),
    ],
    "ledger": [
        pr("month-end-lock", "Lock a month once it is closed", ago(hours=7), "Dana Wu", [who(ME)]),
        pr("cents-everywhere", "Amounts are cents everywhere", ago(days=2), "Jun Park", [who("Dana Wu")]),
    ],
    "infra": [
        pr("longer-queues", "Invoices stay in the queue for two weeks", ago(hours=9), "Alex Roy", [who(ME)]),
    ],
}

CLONES = {
    "billing-api": "code", "web-console": "code", "ledger": "code", "infra": "code", "design-tokens": "code",
    "android-app": "work",
}

LISTED = [
    ("billing-api", dict(hours=2), dict(open=3)),
    ("web-console", dict(days=1), dict(open=2)),
    ("billing-web", dict(days=3), dict(open=1)),
    ("ledger", dict(hours=7), dict(merged=dict(days=3))),
    ("usage-jobs", dict(days=12), dict(merged=dict(days=12))),
    ("infra", dict(hours=9), {}),
    ("design-tokens", dict(days=30), {}),
    ("android-app", dict(days=40), {}),
    ("billing-exports", dict(minutes=20), {}),
    ("status-page", dict(hours=1), {}),
    ("ios-app", dict(days=1), {}),
    ("payments-sdk", dict(days=1, hours=1), {}),
    ("docs-site", dict(days=3), {}),
    ("mail-templates", dict(days=8), {}),
    ("feature-flags", dict(days=9), {}),
    ("support-tools", dict(days=20), {}),
    ("search-indexer", dict(days=90), {}),
    ("old-billing", dict(days=700), {}),
]


def git(at, *args, when=None):
    env = dict(os.environ, GIT_CONFIG_GLOBAL=str(HOME / ".gitconfig"), GIT_CONFIG_SYSTEM="/dev/null")
    if when:
        env |= {"GIT_AUTHOR_DATE": when, "GIT_COMMITTER_DATE": when}
    done = subprocess.run(["git", *args], cwd=at, env=env, capture_output=True, text=True, check=True)
    return done.stdout.strip()


def origin(name, prs):
    """A bare repository with `main` and a branch for each pull request."""
    bare, work = HOME / "origins" / f"{name}.git", HOME / ".making" / name
    work.mkdir(parents=True)
    git(HOME, "init", "-q", "--bare", "-b", "main", str(bare))
    git(work, "init", "-q", "-b", "main")
    git(work, "remote", "add", "origin", str(bare))
    for path, text in {"README.md": f"# {name}\n", **FILES}.items():
        (work / path).parent.mkdir(parents=True, exist_ok=True)
        (work / path).write_text(text)
    git(work, "add", ".")
    git(work, "commit", "-qm", "First version", when=ago(days=60))
    for one in prs:
        git(work, "checkout", "-q", "-b", one["branch"], "main")
        for path, (was, now) in CHANGES.items():
            (work / path).write_text((work / path).read_text().replace(was, now))
        git(work, "commit", "-qam", one["title"], when=one["at"])
        one["head"] = git(work, "rev-parse", "HEAD")
    git(work, "push", "-q", "origin", "--all")
    return bare


args = sys.argv[1:]
given = {a for a in args if a.startswith("--")}
folder = [a for a in args if a not in given]
if len(folder) != 1 or given - {"--bare", "--empty", "--many"}:
    sys.exit(__doc__)
HOME = Path(folder[0]).absolute()
subprocess.run([HERE / "sandbox.sh", HOME, "true"], check=True, env=dict(os.environ, MURDOCK_SANDBOX="no-repository"))
HOME = HOME.resolve()
(HOME / ".gitconfig").write_text(
    f"[user]\n\tname = {ME}\n\temail = astrid@example.invalid\n[init]\n\tdefaultBranch = main\n"
    f'[url "{HOME}/origins/"]\n\tinsteadOf = git@bitbucket.org:acme/\n'
)
(HOME / "seeds").mkdir()
listed = [] if "--empty" in given else LISTED
if "--many" in given:
    listed = listed + [(f"service-{n:02}", dict(days=100 + n), {}) for n in range(60)]
team = {"me": ME, "away": False, "fail": "", "repositories": []}
for name, changed, more in listed:
    more = {} if "--bare" in given else more
    prs = REPOSITORIES.get(name, [])
    one = {"name": f"acme/{name}", "changed": ago(**changed), "fail": "", "origin": str(origin(name, prs))}
    one |= {k: ago(**v) if isinstance(v, dict) else v for k, v in more.items()}
    if prs:
        seed = HOME / "seeds" / f"{name}.json"
        seed.write_text(json.dumps({"alone": True, "prs": prs, "comments": []}, indent=1))
        one["seed"] = str(seed)
    team["repositories"].append(one)
    if name in CLONES and not given & {"--bare", "--empty"}:
        at = HOME / CLONES[name]
        at.mkdir(exist_ok=True)
        git(at, "clone", "-q", f"git@bitbucket.org:acme/{name}.git", name)
subprocess.run(["rm", "-rf", str(HOME / ".making")], check=True)
(HOME / "team.json").write_text(json.dumps(team, indent=1))
print(HOME / "team.json")
