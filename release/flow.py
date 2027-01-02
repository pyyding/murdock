#!/usr/bin/env python3
"""Cutting a release and sending it out (docs/release.md, "Every release").

  scripts/release.sh cut [VERSION] [--from REF] [--dry-run]
      the branch release/VERSION: the version bumped, the phone contract kept, notes to edit.
      Run again it finishes what was cut short and changes nothing else.
      VERSION left out: the one in Cargo.toml when nothing is out yet, else the next minor.
      --from v0.2.0: a fix to what is out, without what main has since (the next patch).
  scripts/release.sh ship [--yes]
      check everything, then say what would go out; with --yes, tag it, push it, and take the
      branch back to main. Nobody gets it before the draft CI makes is published.
      Not within 24 hours of the last published release, unless `cut --from` made it to fix that one.
  scripts/release.sh check [--ci]
      what a release needs, and what is missing in words; --ci leaves this machine out.
  scripts/release.sh gate [TAG]
      the same in the workflow's first minute, where GitHub says what it was given. No tag is a
      rehearsal.

Everything remembered is in git: the branch, the tag on origin, whether main has the branch. So a
step cut short is finished by the same command, and a version that is out never changes.
"""

import json
import os
import re
import shutil
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)$")
DRAFT = "<!-- DRAFT"
# What somebody who runs the desktop app cannot notice.
UNSEEN = ["docs", "evals", "site", "scripts", "upkeep", "release", "testdata", "skills", "apps/mobile", ".github", ".murdock", "*.md"]
NEEDS_YES = 3
APART = timedelta(hours=24)


class Refused(Exception):
    pass


def run(*cmd, ok=False, show=False, **kw):
    """What `cmd` printed. Failing is a refusal in its own words, or `None` with `ok`."""
    done = subprocess.run(cmd, text=True, stdout=None if show else subprocess.PIPE, stderr=None if show else subprocess.PIPE, **kw)
    if done.returncode:
        if ok:
            return None
        raise Refused(f"{' '.join(cmd[:4])} failed" + ("" if show else f": {(done.stderr or done.stdout).strip()}"))
    return "" if show else done.stdout.strip()


def git(*args, **kw):
    return run("git", *args, **kw)


def parts(version):
    m = VERSION.match(version)
    if not m:
        raise Refused(f"{version} is not a version: want one like 0.2.0")
    return tuple(map(int, m.groups()))


def released():
    """Every version that has a tag on origin, lowest first, and its commit. A tag that is only
    here was never pushed, so nothing was made of it."""
    found = {}
    for row in git("ls-remote", "--tags", "origin", "v*").splitlines():
        commit, name = row.split("\t")
        name = name.removeprefix("refs/tags/v")
        # An annotated tag has a second row, `^{}`, with the commit it is on.
        if VERSION.match(name.removesuffix("^{}")) and (name.endswith("^{}") or name not in found):
            found[name.removesuffix("^{}")] = commit
    return dict(sorted(found.items(), key=lambda v: parts(v[0])))


def last_before(ref, out):
    """The tag of the last version `ref` has in it."""
    return next((f"v{v}" for v, at in reversed(out.items()) if git("merge-base", "--is-ancestor", at, ref, ok=True) is not None), None)


def origins():
    """Where origin is read from, then everywhere else a push to it goes (docs/release.md, 5).
    As they are written: `remote get-url` gives what `insteadOf` makes of them."""
    read = git("config", "--get", "remote.origin.url")
    return [read, *(u for u in (git("config", "--get-all", "remote.origin.pushurl", ok=True) or "").splitlines() if u != read)]


def mirrors_agree():
    """A mirror whose main went its own way has work this release would leave out."""
    for url in origins()[1:]:
        there = git("ls-remote", url, "refs/heads/main", ok=True)
        if there is None:
            print(f"  {url} does not answer, and is left out")
            continue
        there = there.split("\t")[0]
        if there and git("merge-base", "--is-ancestor", there, "origin/main", ok=True) is None:
            raise Refused(
                f"main at {url} has commits that origin's main has not: another machine still pushes there.\n"
                f"On a branch of origin/main: `git pull {url} main`, then push that to main"
            )


def push(*refs):
    """To origin, or a refusal in git's words. A mirror that does not take it stops nothing."""
    first, *others = origins()
    git("push", "--quiet", "--atomic", first, *refs)
    for url in others:
        try:
            git("push", "--quiet", "--atomic", url, *refs)
        except Refused as e:
            print(f"  {url} did not take it, and origin did: {e}")


def version_here(ref=None):
    text = git("show", f"{ref}:Cargo.toml") if ref else Path("Cargo.toml").read_text()
    return re.search(r'^\[workspace\.package\]\n(?:(?!\[).*\n)*?version = "(.+)"$', text, re.M)[1]


def pick(asked, since, out, written):
    """The version to cut: `since` is the one its base comes from, `out` every one that is out."""
    if asked:
        want = asked.removeprefix("v")
        parts(want)
    elif not out:
        want = written
    else:
        major, minor, patch = parts(since or list(out)[-1])
        want = f"{major}.{minor}.{patch + 1}" if since else f"{major}.{minor + 1}.0"
    if want in out:
        raise Refused(f"{want} is out already, and a version never changes: cut a higher one")
    return want


def follows(version, ref, out):
    """A release is higher than the last one and has all of it: a copy never goes to a lower one, and a
    fix that went out by itself is not lost again by the next."""
    last = next((v for v in reversed(out) if v != version), None)
    if not last:
        return
    if parts(version) < parts(last):
        raise Refused(
            f"{version} is lower than {last}, which is tagged, and installed copies never go to a lower one: cut a higher one.\n"
            f"If {last} is still a draft, withdraw it first: delete the draft, then `git push --delete origin v{last}`"
        )
    if git("merge-base", "--is-ancestor", out[last], ref, ok=True) is None:
        raise Refused(f"{ref} does not have {last}, so {version} would undo what that fixed. {merge(last)}")


def merge(version):
    return (
        f"Merge it into main:\n"
        f"       git switch -c back-{version} origin/main && git merge v{version}\n"
        "       scripts/check.sh && git push origin HEAD:main"
    )


def fetch():
    # Forced: a version that was withdrawn and tagged again is at another commit.
    git("fetch", "--quiet", "origin", "main", "+refs/tags/v*:refs/tags/v*")


def files(version):
    return {
        "Cargo.toml": lambda t: re.sub(r'(^\[workspace\.package\]\n(?:(?!\[).*\n)*?version = ").+(?="$)', rf"\g<1>{version}", t, flags=re.M),
        # Ours are the ones with no source: every workspace crate takes the workspace's version.
        "Cargo.lock": lambda t: re.sub(r'(\[\[package\]\]\nname = "murdock[^"]*"\nversion = ")[^"]+(?="\n(?!source))', rf"\g<1>{version}", t),
        "apps/mobile/app.json": lambda t: re.sub(r'("version": ")[^"]+', rf"\g<1>{version}", t, count=1),
        "apps/mobile/package.json": lambda t: re.sub(r'("version": ")[^"]+', rf"\g<1>{version}", t, count=1),
        "apps/mobile/package-lock.json": lambda t: re.sub(r'("version": ")[^"]+', rf"\g<1>{version}", t, count=2),
    }


def notes_path(version):
    return f"release/notes/{version}.md"


def contract_path(version):
    return f"testdata/contract/{version}.json"


def draft(version, since):
    """What landed since the last release, for a person or an agent to make notes of."""
    landed = git("log", "--no-merges", "--format=- %s", f"{since}..HEAD" if since else "HEAD", "--", ".", *(f":(exclude){p}" for p in UNSEEN))
    return (
        f"# Murdock {version}\n\n"
        f"{DRAFT}: what landed since {since or 'the beginning'}, newest first. Keep what a user notices, say it in\n"
        "their words, one bullet each and a handful in all. Then delete this comment. -->\n\n"
        f"{landed}\n"
    )


def dirty(*but, new=False):
    rows = git("status", "--porcelain", f"--untracked-files={'all' if new else 'no'}").splitlines()
    # `run` strips the first row's leading blank, so the path is what comes after the last one.
    return [p for p in (r.split()[-1] for r in rows) if p not in but]


def cut(args):
    dry = "--dry-run" in args
    args = [a for a in args if a != "--dry-run"]
    base = "origin/main"
    if "--from" in args:
        at = args.index("--from")
        if at + 1 >= len(args):
            raise Refused("--from needs a tag: --from v0.2.0")
        base = args[at + 1]
        del args[at : at + 2]
    if len(args) > 1 or any(a.startswith("-") for a in args):
        raise Refused("want: cut [VERSION] [--from REF] [--dry-run]")

    fetch()
    mirrors_agree()
    out = released()
    here = git("branch", "--show-current")
    if not args and base == "origin/main" and here.startswith("release/"):
        args = [here.removeprefix("release/")]  # again, for the one being worked on
    if base.startswith("v") and not git("rev-parse", "--verify", "--quiet", f"{base}^{{commit}}", ok=True):
        raise Refused(f"there is no {base}; what is out: {', '.join(out) or 'nothing'}")
    asked = args[0].removeprefix("v") if args else None
    if asked in out and here == f"release/{asked}" and out[asked] == git("rev-parse", "HEAD"):
        print(f"{asked} is tagged at this commit, so there is nothing to cut. `scripts/release.sh cut VERSION` starts another.")
        return
    version = pick(args[0] if args else None, base[1:] if base[1:] in out else None, out, version_here(base))
    follows(version, f"release/{version}" if here == f"release/{version}" else base, out)
    branch = f"release/{version}"
    ours = [*files(version), notes_path(version), contract_path(version)]
    if others := dirty(*(ours if here == branch else ())):
        raise Refused(f"uncommitted changes in {', '.join(others[:3])}: commit them first")

    there = git("rev-parse", "--verify", "--quiet", f"refs/heads/{branch}", ok=True)
    far = None if there else git("ls-remote", "--heads", "origin", branch)
    start = "as it is" if there else "from origin" if far else f"from {base}"
    print(f"Murdock {version} on {branch}, {start}")
    if dry:
        if not there and not far:
            since = last_before(base, out)
            n = git("rev-list", "--count", "--no-merges", f"{since}..{base}" if since else base)
            print(f"  version   {version_here(base)} → {version}, in Cargo.toml, Cargo.lock and the phone app")
            print(f"  contract  {contract_path(version)}")
            print(f"  notes     {notes_path(version)}, from {n} commits since {since or 'the beginning'}")
        print("nothing was changed")
        return
    if here != branch:
        if there:
            git("switch", "--quiet", branch)
        elif far:
            git("fetch", "--quiet", "origin", branch)
            git("switch", "--quiet", "-c", branch, "FETCH_HEAD")
        else:
            git("switch", "--quiet", "-c", branch, "--no-track", base)

    for path, to in files(version).items():
        was = Path(path).read_text()
        if (now := to(was)) != was:
            Path(path).write_text(now)
            print(f"  {path}")
    kept, now = Path(contract_path(version)), Path("testdata/contract/next.json").read_text()
    if not kept.exists() or kept.read_text() != now:
        kept.write_text(now)
        print(f"  {kept}")
    notes = Path(notes_path(version))
    if not notes.exists():
        notes.write_text(draft(version, last_before("HEAD", out)))
        print(f"  {notes}")
    git("add", "--", *ours)
    if git("diff", "--cached", "--name-only"):
        git("commit", "--quiet", "-m", f"Murdock {version}")
        print(f"committed {git('rev-parse', '--short', 'HEAD')}")
    print("\nNext:")
    if DRAFT in notes.read_text():
        print(f"  1. Edit {notes}: what a user notices, a bullet each. Commit it.")
    else:
        print(f"  1. Read {notes} once more.")
    print("  2. Fixes go on this branch too: commit, then `scripts/release.sh cut` again. Main gets them from `ship`.")
    print("  3. `scripts/release.sh ship` checks it all and says what would go out.")


def back_to_main(version):
    """What main should do next, or nothing when it has it all. Main moves here only where that makes no
    new commit: one nobody has checked is not pushed to it."""
    git("fetch", "--quiet", "origin", "main")
    if git("merge-base", "--is-ancestor", "HEAD", "origin/main", ok=True) is None:
        if git("merge-base", "--is-ancestor", "origin/main", "HEAD", ok=True) is None:
            return f"main went on meanwhile. {merge(version)}"
        push("HEAD:refs/heads/main")
    print(f"main has {version}")
    return None


def last_published(files):
    """The version that was published last and when, or nothing when none was. No answer is a refusal."""
    asked = gh("release", "list", "--repo", files, "--limit", "100", "--json", "tagName,isDraft,publishedAt")
    if asked is None:
        raise Refused(f"GitHub does not say when the last release at {files} was published, so this could be a second one today: try again when it answers")
    return max(
        (
            (datetime.strptime(r["publishedAt"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc), r["tagName"][1:])
            for r in json.loads(asked or "[]")
            if not r["isDraft"] and r["tagName"].startswith("v") and VERSION.match(r["tagName"][1:])
        ),
        default=None,
    )


def fixes(version, bad, out):
    """Whether `cut --from` made this branch: a patch of `bad` whose first commit after it is the cut's own."""
    if bad not in out or parts(version)[:2] != parts(bad)[:2]:
        return False
    since = git("log", "--first-parent", "--reverse", "--format=%s", f"{out[bad]}..HEAD").splitlines()
    return since[:1] == [f"Murdock {version}"]


def one_a_day(version, out, files):
    last = last_published(files)
    if not last:
        return
    at, bad = last
    if datetime.now(timezone.utc) >= at + APART or fixes(version, bad, out):
        return
    # A `release/0.2.1` that is no fix is in the way of the number `cut --from` takes by itself.
    major, minor, patch = parts(version)
    free = f"{major}.{minor}.{patch + 1} " if (major, minor) == parts(bad)[:2] else ""
    # Up to the next whole minute: at the time it says, it goes.
    when = (at + APART + timedelta(seconds=59)).astimezone()
    raise Refused(
        f"v{bad} was published less than 24 hours ago, and at most one release goes out a day. The next one may go from {when:%d %b %H:%M %Z}.\n"
        f"If v{bad} is bad, `scripts/release.sh cut {free}--from v{bad}` makes a fix to it, and that one does not wait"
    )


def ship(args):
    yes = "--yes" in args
    if [a for a in args if a != "--yes"]:
        raise Refused("want: ship [--yes]")
    branch, version = git("branch", "--show-current"), version_here()
    if branch != f"release/{version}":
        raise Refused(f"this is {branch or 'no branch'}, not release/{version}: `scripts/release.sh cut` makes or finds it")
    fetch()
    mirrors_agree()
    tag, head = f"v{version}", git("rev-parse", "HEAD")
    out = released()
    tagged = out.get(version)
    if tagged and tagged != head:
        raise Refused(
            f"{tag} is tagged already, at another commit. Published, a version never changes: cut a higher one.\n"
            f"If nobody could get it yet: `git push --delete origin {tag}`, and this again"
        )
    if not tagged:
        follows(version, "HEAD", out)
    files = check(["--ci"])
    if not tagged:
        one_a_day(version, out, files)
    proven(head)
    if not yes:
        print(f"\n`scripts/release.sh ship --yes` then\n  tags {head[:7]} as {tag} and pushes it with {branch}")
        print("  starts CI, which builds and signs it into a draft release: nobody gets it yet")
        print(f"  takes {branch} to main, or says how when main went on meanwhile")
        sys.exit(NEEDS_YES)
    if not tagged:
        # One that is only here is from a push that did not go through: it moves.
        git("tag", "--force", "-a", tag, "-m", f"Murdock {version}")
        push(f"HEAD:refs/heads/{branch}", f"refs/tags/{tag}")
    print(f"{tag} is pushed")
    left = back_to_main(version)
    print("\nNext:")
    print(f"  1. When CI has made the draft, try its files on a machine, then publish it: {drafts()}")
    if left:
        print(f"  2. {left}\n     Until then nothing else is cut or shipped.")


def proven(head):
    """`scripts/check.sh`, once for each commit."""
    mark = Path(git("rev-parse", "--git-dir")) / "murdock-release-checked"
    if mark.exists() and mark.read_text().strip() == head:
        print("  ok       scripts/check.sh passed on this commit")
        return
    print("scripts/check.sh, which takes a while…", flush=True)
    run("scripts/check.sh", show=True)
    mark.write_text(head + "\n")


def slug(url):
    """OWNER/REPO of a GitHub address, or nothing."""
    m = re.search(r"github\.com[:/]([^/\s]+/[^/\s]+?)(?:\.git)?/?$", url)
    return m and m[1]


def drafts():
    here = slug(origins()[0])
    there = gh("variable", "get", "RELEASES_REPO", "--repo", here) or here if here else None
    return f"https://github.com/{there}/releases" if there else "the host's releases"


def gh(*args):
    try:
        return run("gh", *args, ok=True)
    except FileNotFoundError:
        return None


# ---- what a release needs ----------------------------------------------------------------------

# On GitHub, under Settings › Secrets and variables › Actions. The workflow's first job is given
# HAS_<name>=true for each that is there, never what it says.
SECRETS = {
    "MURDOCK_SIGN_KEY": "the whole text of murdock.key",
    "MURDOCK_SIGN_PASSWORD": "that key's password",
    "RELEASES_TOKEN": "a token with Contents: write on the repository the files go to",
}
VARIABLES = {"MURDOCK_NOTARY_PROFILE": "murdock-notary"}
# In release/release.toml, with where docs/release.md says how to get each.
SETTINGS = {
    "manifest_url": "where installed copies ask, for good (docs/release.md, 6)",
    "files_url": "where a version's files are (docs/release.md, 6)",
    "public_key": "cargo run -p murdock-release -- keygen DIR (docs/release.md, 4)",
    "team_id": "the Apple team's ten characters (docs/release.md, 3)",
}
# What a green run of the workflow has proven. Not Cargo.toml, which every release changes.
PIPELINE = [
    ".github/workflows/release.yml", "scripts/release*.sh", "scripts/ci-linux-deps.sh", "scripts/ci-page-deps.sh",
    "scripts/rust.sh", "rust-toolchain.toml", "scripts/icon.sh", "crates/release",
    "AppBundleInfo.plist", "release", ":(exclude)release/notes", ":(exclude)release/flow.py", ":(exclude)release/test_*.py",
]


class Look:
    """One `ok | missing | -` row each."""

    def __init__(self):
        self.missing = 0

    def need(self, have, name, want):
        print(f"  ok       {name}" if have else f"  missing  {name}: {want}")
        self.missing += not have

    def later(self, what):
        print(f"  -        {what}")

    def done(self, but=""):
        if self.missing:
            print(f"{self.missing} missing{but}")
            sys.exit(1)


def setting(name):
    """The environment's, or the one in release.toml: `setting` in scripts/release-env.sh."""
    if given := os.environ.get(f"MURDOCK_{name.upper()}"):
        return given
    found = re.search(rf'^{name} = "(.*)"', Path("release/release.toml").read_text(), re.M)
    return found[1] if found else ""


def the_version(look, version, kept):
    notes = Path(os.environ.get("MURDOCK_NOTES_DIR") or "release/notes") / f"{version}.md"
    text = notes.read_text() if notes.exists() else ""
    look.need(text.strip() and DRAFT not in text, notes, "what a user notices, a bullet each, with the draft's comment deleted")
    if kept:
        now, then = Path("testdata/contract/next.json"), Path(contract_path(version))
        same = then.exists() and then.read_text() == now.read_text()
        look.need(same, then, f"the phone contract as it is now, which `scripts/release.sh cut {version}` keeps")
    look.need(Path("LICENSE").exists(), "LICENSE", "the crates say MIT")


def the_settings(look, files):
    for name, want in SETTINGS.items():
        look.need(setting(name), name, f"{want}, in release/release.toml")
    if not setting("repository"):
        look.later("repository is empty: the app has no Report a problem and no crash reports")
    # Both are compiled in or signed, so a wrong one is found by every installed copy at once.
    for name, want in [
        ("manifest_url", f"https://github.com/{files}/releases/latest/download/manifest.json"),
        ("files_url", f"https://github.com/{files}/releases/download/v{{version}}"),
    ]:
        if "github.com/" in setting(name):
            look.need(setting(name) == want, f"{name} is where the workflow puts it", f"it should be {want}")
        elif setting(name):
            look.later(f"{name} is not GitHub's: it has to lead to {want}")


def the_host(look, here, files, has, real=True):
    """`has` says whether a secret or variable of that name is set. A rehearsal is not `real`: nobody downloads it."""
    where = f"at https://github.com/{here}/settings/secrets/actions (docs/release.md, 7)"
    for name, what in SECRETS.items():
        if name == "RELEASES_TOKEN" and files == here:
            continue
        look.need(has(name), f"secret {name}", f"{what}, {where}")
    for name, what in VARIABLES.items():
        look.need(has(name), f"variable {name}", f"{what}, under Variables {where}")
    about = gh("repo", "view", files, "--json", "visibility,isEmpty")
    about = json.loads(about) if about else {}
    if real or about.get("visibility") == "PUBLIC":
        look.need(about.get("visibility") == "PUBLIC", f"{files} is public", "its files are fetched with no login: make it public, or set the variable RELEASES_REPO to a public repository for them")
    else:
        look.later(f"{files} is private: enough for a rehearsal, not for a release")
    look.need(not about.get("isEmpty"), f"{files} has a commit", "GitHub publishes no release of an empty repository: add a README")


def rehearsed(look, here):
    branch = git("branch", "--show-current") or "main"
    runs = gh("run", "list", "--repo", here, "--workflow", "release.yml", "--status", "success", "--limit", "20", "--json", "headSha")
    same = (git("diff", "--quiet", r["headSha"], "HEAD", "--", *PIPELINE, ok=True) is not None for r in json.loads(runs or "[]"))
    look.need(any(same), "the workflow as it is now has gone through once", f"rehearse it, `git push origin HEAD && gh workflow run release.yml --repo {here} --ref {branch}`: it ends in a draft that is for nobody")


def check(args):
    version, look = version_here(), Look()
    print(f"Murdock {version} at {git('rev-parse', '--short=7', 'HEAD')}")
    left = dirty(new=True)  # a file nobody added builds here and nowhere else
    look.need(not left, "nothing uncommitted", f"commit first, or ignore it: {', '.join(left[:3])}")
    the_version(look, version, kept=True)
    asked = run(sys.executable, "scripts/licences.py", "undecided").splitlines()
    look.need(not asked, "every licence that asks more has the owner's answer", "in ASKED, scripts/licences.py:" + "".join(f"\n             {a}" for a in asked))
    here = slug(origins()[0])
    asked = here and gh("variable", "list", "--repo", here, "--json", "name,value")
    variables = {v["name"]: v["value"] for v in json.loads(asked or "[]")}
    files = variables.get("RELEASES_REPO", here or "OWNER/REPO")
    print("What every build is given, release/release.toml")
    the_settings(look, files)
    print("GitHub, which builds it")
    if not here:
        look.need(False, "a GitHub repository as origin", 'docs/release.md, "Move the repository"')
    elif asked is None or (secrets := gh("secret", "list", "--repo", here, "--json", "name")) is None:
        look.need(False, f"to see what is set on {here}", "`gh auth login`, as somebody who administers it")
    else:
        set_there = {*variables, *(s["name"] for s in json.loads(secrets))}
        the_host(look, here, files, set_there.__contains__)
        online = gh("api", f"repos/{here}/actions/runners", "--jq", '[.runners[] | select(.status == "online") | .labels[].name] | join(" ")')
        look.need("macOS" in (online or "").split(), "the Mac that builds is online", f"its runner is off between releases, on it: cd ~/actions-runner && ./svc.sh start (https://github.com/{here}/settings/actions/runners)")
        rehearsed(look, here)
    if "--ci" not in args:
        print("This machine, to build by hand")
        this_machine(look)
    look.done()
    return files


def this_machine(look):
    env = os.environ.get
    if not (env("MURDOCK_SIGN_KEY") or env("MURDOCK_SIGN_KEY_FILE")):
        look.later("MURDOCK_SIGN_KEY_FILE is not set: only `manifest` needs it")
    look.need(shutil.which("cmake"), "cmake", "the system's package of it")
    if sys.platform != "darwin":
        look.later("the macOS build, its signature and notarization need a Mac")
        return
    signs = run("security", "find-identity", "-v", "-p", "codesigning", ok=True) or ""
    team = setting("team_id") or "none"
    look.need(re.search(rf"Developer ID Application: .*\({team}\)", signs), "a Developer ID Application certificate", "in the keychain (docs/release.md, 3)")
    look.need(env("MURDOCK_NOTARY_PROFILE") or env("MURDOCK_NOTARY_KEY_FILE"), "MURDOCK_NOTARY_PROFILE", "xcrun notarytool store-credentials (docs/release.md, 3)")
    new = [p for p in ["python3.14", "python3.13", "python3.12", "python3.11"] if shutil.which(p)]
    look.need(new or sys.version_info >= (3, 11), "Python 3.11 or later", "it makes the disk image: brew install python")
    look.need(int(run("sw_vers", "-productVersion").split(".")[0]) >= 14, "macOS 14 or later", "the disk image is made with its diskutil")
    targets = run("rustup", "target", "list", "--installed", ok=True) or ""
    for arch in (env("MURDOCK_MAC_ARCHS") or "aarch64 x86_64").split():
        look.need(f"{arch}-apple-darwin" in targets.split(), f"rust target {arch}", f"rustup target add {arch}-apple-darwin")


def gate(args):
    """Everything that would stop the workflow after an hour of building."""
    tag, version, look = args[0] if args and args[0] else None, version_here(), Look()
    here = os.environ["GITHUB_REPOSITORY"]
    files = os.environ.get("RELEASES_REPO") or here
    if tag:
        look.need(tag == f"v{version}", f"tag {tag}", f"Cargo.toml says {version}")
    the_version(look, version, kept=tag)
    the_settings(look, files)
    the_host(look, here, files, lambda name: os.environ.get(f"HAS_{name}") == "true", real=bool(tag))
    look.done(": nothing was built")


def main(argv):
    command, args = (argv[0] if argv else ""), argv[1:]
    try:
        if "--help" in args or "-h" in args:
            print(__doc__.strip())
        elif command == "cut":
            cut(args)
        elif command == "ship":
            ship(args)
        elif command == "check":
            check(args)
        elif command == "gate":
            gate(args)
        else:
            print(__doc__.strip())
            sys.exit(2)
    except Refused as e:
        print(f"error: {e}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main(sys.argv[1:])
