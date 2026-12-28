"""Before a shell command of Claude's (.claude/settings.json): one that opens the app's window outside a made-up home is
refused. That window comes up on the person's screen, with their settings and their repositories.

It reads the command's text and runs nothing. A script that starts the app is not seen, as every way to open the window
unseen is one (`just up`, scripts/headless.sh, scripts/sandbox.sh, the verify-murdock tool). Codex is not covered: it
has no such hook.
"""

import json
import os
import re
import sys

NAME = "murdock"
# What opens a window: no argument, a link, or one of these.
OPENS = {"lab", "open"}
# They run the command that follows, after options of which some take a value.
RUNNERS = {
    "command": "", "env": "uSC", "exec": "a", "nice": "n", "nohup": "", "setsid": "", "stdbuf": "ioe", "strace": "eopsP",
    "sudo": "ugCDhpRTU", "systemd-run": "pEMHu", "time": "fo", "timeout": "ks",
}
RUNNER_VALUES = {
    "--chdir", "--group", "--kill-after", "--property", "--setenv", "--signal", "--slice", "--unit", "--unset", "--user", "--working-directory",
}
# They hand a link to the app.
OPENERS = {"gio", "handlr", "open", "xdg-open"}
SHELLS = {"sh", "bash", "dash", "zsh"}
OPENING = {"!", "{", "do", "elif", "else", "if", "then", "until", "while"}
CARGO_VALUES = {
    "--bin", "--color", "--config", "--example", "--features", "--jobs", "--manifest-path", "--message-format", "--package",
    "--profile", "--target", "--target-dir", "-F", "-Z", "-j", "-p",
}
ASSIGNS = re.compile(r"([A-Za-z_]\w*)=(.*)", re.S)
VARIABLE = re.compile(r"\0?\$(?:(\w+)|\{(\w+)\})")


def inner(text, at):
    """The end of the `$(…)` whose text starts at `at`."""
    depth, quote = 1, None
    while at < len(text):
        c = text[at]
        if c == "\\" and quote != "'":
            at += 1
        elif quote:
            quote = None if c == quote else quote
        elif c in "'\"":
            quote = c
        elif c in "()":
            depth += 1 if c == "(" else -1
            if not depth:
                return at
        at += 1
    return at


def commands(text):
    """Every simple command in `text`, as (its words, what it is given on stdin), those in `$(…)` too. A variable
    outside quotes has a `\0` before it, as its value may be several words."""
    found, words, word, waiting = [], [], None, []
    at, quote, redirects, open_, cases = 0, None, False, 0, 0

    def end_word():
        nonlocal word, redirects
        if word is not None and not redirects:
            words.append(word)
        if word is not None:
            word, redirects = None, False

    def end():
        nonlocal words, cases
        end_word()
        if words:
            cases += (words[0] == "case") - (words[0] == "esac")
            found.append([words, None])
        words = []

    while at < len(text):
        c = text[at]
        if c == "\\" and quote != "'":
            if text[at + 1 : at + 2] != "\n":
                word = (word or "") + text[at + 1 : at + 2]
            at += 2
            continue
        if quote != "'" and (c == "`" or text.startswith("$(", at)):
            start = at + (1 if c == "`" else 2)
            stop = text.find("`", start) if c == "`" else inner(text, start)
            stop = len(text) if stop < 0 else stop
            found += commands(text[start:stop])
            word = (word or "") + text[at : stop + 1]
            at = stop + 1
            continue
        if quote:
            if c == quote:
                quote = None
            else:
                word += c
        elif c in "'\"":
            quote, word = c, word or ""
        elif c == "#" and word is None:
            at = text.find("\n", at)
            if at < 0:
                break
            continue
        elif heredoc := re.match(r"<<(-?)\s*(['\"]?)([\w.-]+)\2", text[at:]) if not text.startswith("<<<", at) else None:
            end_word()
            waiting.append((heredoc[3], len(found)))
            at += heredoc.end()
            continue
        elif c in "<>" or c == "&" and text.startswith("&>", at):
            if word is not None and not word.isdigit():
                end_word()
            word = None
            if text.startswith(("<(", ">("), at):
                stop = inner(text, at + 2)
                found += commands(text[at + 2 : stop])
                word = text[at : stop + 1]
                end_word()
                at = stop + 1
                continue
            at += re.match(r"&?[<>]+[&|]?", text[at:]).end()
            redirects = True
            continue
        elif c == "(" and word and word.endswith("="):
            at = inner(text, at + 1)  # The items of an array.
        elif cases and text.startswith(";;", at):
            end()
            stop = re.compile(r";;&?\s*(?:esac\b|[^)]*\))?").match(text, at)  # The next pattern.
            if stop[0].endswith("esac"):
                cases -= 1
            at = stop.end()
            continue
        elif c in "();&|\n":
            if c == "(" and (words or word is not None):
                words, word = [], None  # The name of a function.
            elif c == ")" and not open_:
                cases += words[:1] == ["case"]
                words, word = [], None  # A pattern of `case`.
            open_ = max(0, open_ + {"(": 1, ")": -1}.get(c, 0))
            end()
            if c == "\n":
                for name, of in waiting:
                    body = re.compile(rf"(.*?)^\t*{re.escape(name)}$", re.S | re.M).match(text, at + 1)
                    stop = body.end() if body else len(text)
                    if of < len(found):
                        found[of][1] = body[1] if body else text[at + 1 :]
                    at = stop
                waiting = []
        elif c in " \t":
            end_word()
        else:
            word = (word or "") + ("\0$" if c == "$" else c)
        at += 1
    end()
    return found


def past_options(words, values):
    """`words` from the first that is no option, nor the value of one."""
    at = 0
    while at < len(words) and words[at].startswith("-") and words[at] != "--":
        letter = words[at][-1] if not words[at].startswith("--") else ""
        at += 2 if words[at] in values or words[at] in RUNNER_VALUES or letter and letter in values else 1
    return words[at + (words[at : at + 1] == ["--"]) :]


def cargo_runs(words, at):
    """What `cargo run …` in the folder `at` gives the app, or None where it runs something else."""
    words = past_options([w for w in words if not w.startswith("+")], CARGO_VALUES)
    if words[:1] not in (["run"], ["r"]):
        return None
    given = past_options(words[1:], CARGO_VALUES)
    options = " ".join(words[1 : len(words) - len(given)]).replace("=", " ")
    if re.search(r"(^| )(-p|--package|--bin|--example)", options):
        return given if re.search(rf"(-p|--package|--bin) ?{NAME}( |$)", options) else None
    at = (re.findall(r"--manifest-path (\S+)/Cargo.toml", options) or [at])[-1]
    return given if at.rstrip("/").endswith("crates/desktop") else None


def opens(text, known=None):
    """The first command of `text` that would open the window, or None."""
    known = known if known is not None else {}

    def filled(word):
        def value(v):
            is_ = known.get(v[1] or v[2], v[0].lstrip("\0"))
            return re.sub(r"\s+", "\0", is_) if v[0][0] == "\0" and not ASSIGNS.fullmatch(word) else is_

        return [w for w in VARIABLE.sub(value, word).split("\0") if w] or [""]

    for words, stdin in commands(text):
        words = [f for w in words for f in filled(w)]
        while words:
            first = os.path.basename(words[0])
            if said := ASSIGNS.fullmatch(words[0]):
                known[said[1]] = said[2]
                words = words[1:]
            elif first in OPENING or first == "export":
                words = words[1:]
            elif first in RUNNERS:
                if first == "command" and words[1:2] in (["-v"], ["-V"]):
                    break
                words = past_options(words[1:], RUNNERS[first])
                words = words[1:] if first == "timeout" else words
            else:
                break
        if not words:
            continue
        first, given = os.path.basename(words[0]), words[1:]
        if first == "cd":
            known["PWD"] = (given or [""])[-1]
            continue
        if first in OPENERS and any(w.startswith(f"{NAME}://") for w in given):
            return " ".join(words)
        if first in SHELLS or first == "eval":
            script = " ".join(given) if first == "eval" else stdin
            for n, option in enumerate(given):
                if first in SHELLS and re.fullmatch(r"-\w*c", option):
                    script = (given[n + 1 : n + 2] or [None])[0]
                    break
            if script and (found := opens(script, dict(known))):
                return found
            continue
        if first == "cargo":
            given = cargo_runs(given, known.get("PWD", ""))
        elif first.lower() != NAME:
            continue
        if given is None or {"-h", "--help"} & {*given}:
            continue
        if not given or given[0] in OPENS or given[0].startswith(f"{NAME}://"):
            return " ".join(words)
    return None


if __name__ == "__main__":
    found = opens(json.load(sys.stdin)["tool_input"].get("command") or "")
    if found:
        print(
            f"refused: `{found}` opens the app on the person's screen, with their settings and repositories."
            " To see it unseen, in a made-up home on the fake host: .claude/skills/verify-murdock/scripts/vm launch,"
            " then `vm up`, `vm open` and `vm shot`; or scripts/sandbox.sh DIR just up. The command line works as ever:"
            f" cargo run -q -p {NAME} -- COMMAND.",
            file=sys.stderr,
        )
        sys.exit(2)
