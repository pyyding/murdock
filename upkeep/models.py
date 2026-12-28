"""The Claude models this repository names, held against the ones Claude Code offers today.

Claude Code keeps the list it draws `/model` from under ~/.claude/cache/model-catalog/ and
fetches it again whenever it runs. A model moves to the newest of its own family, never to another.
"""

import json
import re
import time
from pathlib import Path

ID = re.compile(r"claude-(opus|sonnet|haiku|fable)-(\d{1,2}(?:-\d{1,2})?)(?:-(\d{8}))?(?![\w-]|\.\d)")
EFFORT = re.compile(r'effort"?\s*=\s*"(\w+)"')


def version(text):
    return tuple(int(n) for n in text.split("-"))


def catalog(directory, max_age_days, now=None):
    """The freshest list of models: {id: effort levels}."""
    best = None
    for file in Path(directory).expanduser().glob("*.json"):
        try:
            told = json.loads(file.read_text())
            models = told["catalog"]["config"]["models"]
            # The badges file beside each list has the ids and nothing about them.
            models = {m["id"]: [e["id"] for e in m["thinking"].get("effort_options", [])] for m in models if "thinking" in m}
        except (ValueError, KeyError, TypeError):
            continue
        if models and (best is None or told["fetchedAt"] > best[0]):
            best = (told["fetchedAt"], models)
    if best is None:
        raise SystemExit(f"no model list in {directory}: run `claude` once on this machine")
    age = (now or time.time()) - best[0] / 1000
    if age > max_age_days * 86400:
        raise SystemExit(f"the model list in {directory} is {age / 86400:.0f} days old: run `claude` once to fetch it again")
    return best[1]


def newest(models):
    """{family: its newest id}. The undated name wins over a dated one of the same version."""
    out = {}
    for id in models:
        found = ID.fullmatch(id)
        if not found:
            continue
        rank = (version(found[2]), found[3] is None)
        if found[1] not in out or rank > out[found[1]][0]:
            out[found[1]] = (rank, id)
    return {family: id for family, (_, id) in out.items()}


def moved(path, text, latest, models):
    """`text` with its pins moved, and what moved: a dict per line changed."""
    lines, moves = text.split("\n"), []
    for at, line in enumerate(lines):
        def swap(found):
            to = latest.get(found[1])
            # Never back: a list that has not heard of a newer model is behind, not right.
            if to is None or to == found[0] or version(found[2]) > version(ID.fullmatch(to)[2]):
                return found[0]
            near = EFFORT.search("\n".join(lines[at : at + 3]))
            move = {"file": path, "line": at + 1, "from": found[0], "to": to}
            if near and near[1] not in models[to]:
                move["effort"] = f"{to} has no effort {near[1]!r}; it takes {', '.join(models[to]) or 'none'}"
            moves.append(move)
            return to

        lines[at] = ID.sub(swap, line)
    return "\n".join(lines), moves


def files(root, pins):
    return sorted({p for pin in pins for p in Path(root).glob(pin) if p.is_file()})


def update(root, pins, models, write):
    latest, all = newest(models), []
    for file in files(root, pins):
        text = file.read_text()
        new, moves = moved(str(file.relative_to(root)), text, latest, models)
        all += moves
        if write and new != text:
            file.write_text(new)
    return all
