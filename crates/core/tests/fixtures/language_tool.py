"""Stands in for a language's own tool: `const NAME = …` declares a name in a `.ts` file, and that is all it knows.
As the real one it reads the disk once and hears of changes, and takes the text it is handed over that of the disk.

language_tool.py FOLDER: in FOLDER it reads `does`, what it does with the next question, and writes `ran`, a line for
each start, and `told`, what it was told and what it has around it.
"""
import json, os, re, subprocess, sys, time
from urllib.parse import quote, unquote

folder = sys.argv[1]
inn, out = sys.stdin.buffer, sys.stdout.buffer
later, disk, handed = [], {}, {}
ALL = ["one", "two", "three"]
told = {"env": dict(os.environ), "cwd": os.getcwd(), "args": sys.argv[2:]}


def note(name, text):
    with open(os.path.join(folder, name), "a") as f:
        f.write(text + "\n")


OTHER = """
import os, subprocess, sys, time
folder, *does = sys.argv[1:]
with open(os.path.join(folder, "others"), "a") as f:
    f.write(f"{os.getpid()}\\n")
if does[0] != "last":
    subprocess.Popen([sys.executable, "-c", sys.orig_argv[2], folder, "last"], start_new_session=True)
if does[0] == "grows":
    much = bytearray(os.urandom(1024)) * (200 * 1024)
# Elsewhere one whose parent has ended is known only where it was seen before.
time.sleep(60 if does[0] != "leaves" else 0 if sys.platform == "linux" else 4)
"""


def start_others(does):
    """A program with a session of its own, as Gradle's daemon has, and one below it with another."""
    none = subprocess.DEVNULL
    command = [sys.executable, "-c", OTHER, folder, does]
    subprocess.Popen(command, start_new_session=True, stdin=none, stdout=none, stderr=none)


def say(message):
    body = json.dumps({"jsonrpc": "2.0", **message}).encode()
    out.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
    out.flush()


def hear():
    return later.pop(0) if later else listen()


def listen():
    length = 0
    while True:
        line = inn.readline()
        if not line:
            sys.exit()
        if line == b"\r\n":
            return json.loads(inn.read(length))
        if line.lower().startswith(b"content-length:"):
            length = int(line.split(b":")[1])


def path_of(uri):
    return unquote(uri[len("file://"):])


def read(path):
    try:
        with open(path, newline="") as f:
            disk[path] = f.read().removeprefix("\ufeff")
    except OSError:
        disk.pop(path, None)


def place(path, line, start, name):
    at = {"start": {"line": line, "character": start}, "end": {"line": line, "character": start + len(name)}}
    return {"uri": "file://" + quote(path), "range": at}


def lines(text):
    return re.split("\r\n|\r|\n", text)


def name_at(path, line, character):
    said = lines({**disk, **handed}.get(path, ""))
    # In UTF-16 units, as it is asked.
    line_said = said[line] if line < len(said) else ""
    at = len(line_said.encode("utf-16-le")[: 2 * character].decode("utf-16-le"))
    return next((m.group() for m in re.finditer(r"\w+", line_said) if m.start() <= at < m.end()), None)


def other(name):
    """What `name` is an alias of."""
    return ALL[(ALL.index(name) + 1) % len(ALL)] if name in ALL else name


def declared(path, name):
    texts = {**disk, **handed}
    if name is None:
        return []
    found = []
    for path_there, text in sorted(texts.items()):
        for n, one in enumerate(lines(text)):
            if m := re.search(rf"\bconst ({name})\b", one):
                found.append(place(path_there, n, len(one[: m.start(1)].encode("utf-16-le")) // 2, name))
    # As the real one: a name it cannot follow leads to the line that imports it.
    return found or imported(path, name)


def imported(path, name):
    said = enumerate(lines({**disk, **handed}.get(path, "")))
    return [place(path, n, one.index(name), name) for n, one in said if one.startswith("import") and name in one]


def moved(there):
    """A place on another line of its file, as an older text has it."""
    path, line = path_of(there["uri"]), there["range"]["start"]["line"]
    for n, one in enumerate(lines({**disk, **handed}[path])):
        if n != line and (m := re.search(r"\bconst (\w+)", one)):
            return place(path, n, len(one[: m.start(1)].encode("utf-16-le")) // 2, m.group(1))


def wait_for(ask_id):
    while (m := listen()).get("id") != ask_id or "method" in m:
        later.append(m)
    return m.get("result")


note("ran", str(os.getpid()))
been_read = overtaken = takes_it_in = False
while True:
    m = hear()
    method, params, ask = m.get("method"), m.get("params"), m.get("id")
    if method == "initialize":
        root = path_of(params["rootUri"])
        for top, folders, files in os.walk(root):
            folders[:] = [f for f in folders if f != ".git" and not os.path.exists(os.path.join(top, f, ".git"))]
            for f in files:
                if f.endswith((".ts", ".py")):
                    read(os.path.join(top, f))
        told["init"] = params.get("initializationOptions")
        does = open(os.path.join(folder, "does")).read().strip()
        if does == "refuses":
            say({"id": ask, "error": {"code": -1, "message": "not today"}})
            continue
        say({"id": ask, "result": {"capabilities": {"definitionProvider": does != "is a linter"}}})
    elif method == "initialized":
        say({"id": "settings", "method": "workspace/configuration", "params": {"items": [{"section": "tool.types"}, {"section": "other"}]}})
        told["settings"] = wait_for("settings")
        note("told", json.dumps(told))
    elif method in ("textDocument/didOpen", "textDocument/didChange"):
        text = params["textDocument"].get("text")
        handed[path_of(params["textDocument"]["uri"])] = params["contentChanges"][0]["text"] if text is None else text
    elif method == "textDocument/didClose":
        handed.pop(path_of(params["textDocument"]["uri"]), None)
    elif method == "workspace/didChangeWatchedFiles":
        for change in params["changes"]:
            read(path_of(change["uri"]))
    elif method == "textDocument/definition":
        does = open(os.path.join(folder, "does")).read().strip()
        path, at = path_of(params["textDocument"]["uri"]), params["position"]
        name = name_at(path, at["line"], at["character"])
        right = declared(path, other(name) if does == "knows another name" else name)
        clicked = {"uri": params["textDocument"]["uri"], "range": {"start": at, "end": at}}
        if does == "dies":
            sys.exit(3)
        elif does == "dies with words":
            sys.stderr.write("reading\nError: no such version\nbye\n")
            sys.exit(3)
        elif does == "never answers":
            continue
        elif does == "says garbage":
            out.write(b"panic: at the disco\n\nContent-Length: 7\r\n\r\nnothing")
            out.flush()
        elif does == "says too much":
            out.write(b"Content-Length: 99999999999\r\n\r\n{")
            out.flush()
        elif does == "grows":
            much = bytearray(os.urandom(1024)) * (200 * 1024)
            continue
        elif does.startswith("starts one that "):
            start_others(does.split()[-1])
            say({"id": ask, "result": right})
        elif does == "refuses to say":
            say({"id": ask, "error": {"code": -32603, "message": "it broke"}})
        elif does == "wants to be asked again" and not overtaken:
            overtaken = True
            say({"id": ask, "error": {"code": -32801, "message": "content modified"}})
        elif does == "logs an error":
            say({"method": "window/logMessage", "params": {"type": 1, "message": "no metadata"}})
            say({"id": ask, "result": None})
        elif does == "reads and says nothing" and not been_read:
            been_read = True
            say({"id": ask, "result": None})
        elif does == "finds nothing":
            say({"id": ask, "result": None})
        elif does == "lies":
            say({"id": ask, "result": [
                clicked,
                place(path + ".gone.ts", 0, 0, "x"),
                place(path, 9999, 0, "x"),
                place(path, 0, 9999, "x"),
                place(os.path.join(folder, "does"), 0, 0, "x"),
                {"uri": "untitled:1", "range": {"start": at, "end": at}},
                {"nonsense": True},
            ]})
        elif does == "answers out of turn":
            say({"id": ask + 1000, "result": [place(path, 0, 0, "import")]})
            say({"id": ask - 1, "result": [place(path, 0, 0, "import")]})
            say({"method": "window/logMessage", "params": {"type": 3, "message": "hm"}})
            say({"id": "mine", "method": "workspace/applyEdit", "params": {"edit": {}}})
            assert wait_for("mine") == {"applied": False}
            say({"id": ask, "result": right})
        elif does == "complains":
            # As Go's: it begins, and that never ends.
            say({"method": "window/showMessage", "params": {"type": 1, "message": "it is broken"}})
            begins = {"kind": "begin", "title": "Trouble", "message": "it needs 1.2 https://me:hush@x.example"}
            say({"method": "$/progress", "params": {"token": "t", "value": begins}})
            say({"id": ask, "result": None})
        elif does == "is over it":
            say({"method": "$/progress", "params": {"token": "t", "value": {"kind": "end"}}})
            say({"id": ask, "result": None})
        elif does == "complains once":
            say({"method": "window/showMessage", "params": {"type": 1, "message": "it is broken"}})
            say({"id": ask, "result": None})
        elif does == "answers late":
            # Late by the click and not by a clock: it waits until it is to do something else.
            began = time.time()
            while open(os.path.join(folder, "does")).read() == does and time.time() - began < 30:
                time.sleep(0.005)
            say({"id": ask, "result": right})
        elif does == "reads first" and not been_read:
            been_read = True
            say({"id": "p", "method": "window/workDoneProgress/create", "params": {"token": "t"}})
            say({"method": "$/progress", "params": {"token": "t", "value": {"kind": "begin", "title": "reading"}}})
            say({"id": ask, "result": [clicked, *imported(path, name)]})
            time.sleep(0.05)
            say({"method": "$/progress", "params": {"token": "t", "value": {"kind": "end"}}})
            # C#'s takes in what it read after it said that it has.
            takes_it_in = True
        elif does == "reads first" and takes_it_in:
            takes_it_in = False
            say({"id": ask, "result": imported(path, name)})
        elif does == "is of an older text":
            # It is handed the text that is asked about.
            say({"id": ask, "result": [p if path_of(p["uri"]) == path else moved(p) for p in right]})
        elif does == "is overtaken" and not overtaken:
            overtaken = True
            for p in right:
                with open(path_of(p["uri"]), "r+") as f:
                    text = f.read()
                    f.seek(0)
                    f.write("// new\n" + text)
            say({"id": ask, "result": right})
        else:
            links = [{"targetUri": p["uri"], "targetRange": p["range"], "targetSelectionRange": p["range"]} for p in right]
            say({"id": ask, "result": links if does == "answers with links" else right})
    elif method == "textDocument/hover":
        does = open(os.path.join(folder, "does")).read().strip()
        path, at = path_of(params["textDocument"]["uri"]), params["position"]
        name = name_at(path, at["line"], at["character"])
        named = other(name) if does == "knows another name" else name
        # Its type may have the name of anything.
        say({"id": ask, "result": {"contents": {"kind": "plaintext", "value": f"(alias) const {named}: {' | '.join(ALL)}"}}})
