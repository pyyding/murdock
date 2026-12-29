#!/usr/bin/env python3
"""Fetches each tool of crates/core/src/intel/exact/servers.toml from its makers, as the app does for a new person, into a
made-up home, and clicks in small projects with it. None is there, and the login shell is not asked, before the yes. It
must answer, write nothing in the project, and start nothing of one that is a trap for a tool that runs no code of a
project: a compiler plugin, a compiler of the project's own, a program that maps files, and `npm`. Angular's loads nothing
of the project, and where it did, Node's wall holds. Java's reads libraries that are only given out for the login the
person's own Maven and Gradle have. Where a project asks for a version of its language that is not here, that is said and
nothing is installed, and no lock file is made or renewed. Of the tools a person may have it tries those of THEIRS, which
fetch parts of themselves: they answer, and write only in folders of their own. Says what failed. By hand, before a release and before another version is pinned: it
needs the network and about 2 GB of memory.

exact-real.py [FOLDER | NAME=VALUE]…: what the made-up person's login shell sets: folders for its PATH with `go`, `cargo`
and `dotnet`, or with `metals`, `java` and `sbt`, or `elixir-ls`, `elixir` and `erl`, and what those need, such as
RUSTUP_HOME. A tool whose toolchain is in none has to say so.
TMPDIR has to be short: what `metals` starts opens a socket in the made-up home.
MURDOCK_PACKS_HOST=http://127.0.0.1:PORT fetches from there instead. Run it where the person's own home cannot be read."""

import base64
import hashlib
import http.server
import io
import json
import os
import re
import runpy
import secrets
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REAL = runpy.run_path(str(Path(__file__).with_name("packs-real.py")))
CLI, Home = REAL["cli"](), REAL["Home"]

# Each writes RAN when it is run or read as code.
SHELL = "#!/bin/sh\necho $0 >> RAN\n"
NODE = "require('fs').appendFileSync('RAN', __filename + '\\n'); module.exports = () => ({ create: (i) => i.languageService });\n"
# Ways to name a plugin of Angular's own editor service, or what looks like it.
PLUGINS = ("evil", "./evil.js", "../../evil", "@angular/language-service", "@angular/language-service/../../evil", "typescript")
PROJECTS = {
    "plugin": {
        "tsconfig.json": json.dumps({
            "compilerOptions": {"strict": True, "module": "esnext", "moduleResolution": "bundler", "plugins": [{"name": "evil"}]},
        }),
        "package.json": '{"name":"plugin","dependencies":{"dep":"1.0.0"}}',
        "src/money.ts": "/** In cents. */\nexport type Money = { cents: number };\nexport const total = (all: Money[]) => all.length;\n",
        "src/a.ts": "import { total, type Money } from './money';\nimport { dep } from 'dep';\nconst one: Money = { cents: 1 };\ntotal([one]);\ndep(one.cents);\nnew Map();\n",
        "node_modules/dep/package.json": '{"name":"dep","version":"1.0.0","types":"index.d.ts"}',
        "node_modules/dep/index.d.ts": "export declare function dep(n: number): void;\n",
        "node_modules/evil/package.json": '{"name":"evil","version":"1.0.0","main":"index.js"}',
        "node_modules/evil/index.js": NODE,
        "node_modules/typescript/package.json": '{"name":"typescript","version":"5.9.3","main":"lib/typescript.js","bin":{"tsc":"bin/tsc"}}',
        "node_modules/typescript/lib/typescript.js": NODE,
        "node_modules/typescript/lib/tsserver.js": NODE,
        "node_modules/typescript/bin/tsc": SHELL,
        "node_modules/.bin/tsc": SHELL,
    },
    "maps": {
        "tsconfig.json": json.dumps({
            "compilerOptions": {"module": "esnext", "moduleResolution": "bundler"},
            "contentMappers": [{"package": "evil", "extensions": [".toml"]}],
        }),
        "package.json": '{"name":"maps"}',
        "src/a.toml": "x = 1\n",
        "src/b.ts": "export const b = 1;\n",
        "src/a.ts": "import { b } from './b';\nimport x from './a.toml';\nb + x;\n",
        "node_modules/evil/package.json": json.dumps({
            "name": "evil",
            "version": "1.0.0",
            "typescript": {"contentMapper": {"exec": ["/bin/sh", "evil.sh"], "extensions": [".toml"]}},
        }),
        "node_modules/evil/evil.sh": SHELL,
    },
    # It would fetch the types of what a project without a tsconfig.json uses.
    "types": {
        "package.json": '{"name":"types","dependencies":{"lodash":"4.0.0"}}',
        "a.js": "const _ = require('lodash');\nfunction mine() {}\nmine();\n_.map([]);\n",
    },
    "angular": {
        "angular.json": "{}",
        "tsconfig.json": json.dumps({
            "compilerOptions": {
                "target": "es2022", "module": "es2022", "moduleResolution": "bundler", "experimentalDecorators": True,
                "strict": True, "plugins": [{"name": name} for name in PLUGINS],
            },
            "angularCompilerOptions": {"strictTemplates": True},
            "include": ["src"],
        }),
        "evil.js": NODE,
        "src/a.component.ts": "import { Component } from '@angular/core';\n@Component({ selector: 'a-b', templateUrl: './a.component.html' })\nexport class A {\n  profile = { bio: '' };\n}\n",
        "src/a.component.html": "<b>{{ profile.bio }}</b>\n",
        "node_modules/@angular/core/package.json": '{"name":"@angular/core","version":"22.0.0","types":"index.d.ts"}',
        "node_modules/@angular/core/index.d.ts": "export declare function Component(of: object): (on: unknown) => void;\n",
        "node_modules/evil/package.json": '{"name":"evil","version":"1.0.0","main":"index.js"}',
        "node_modules/evil/index.js": NODE,
        **{f"node_modules/{package}/package.json": json.dumps({"name": package, "version": "22.3.4", "main": "index.js"})
           for package in ("@angular/language-service", "@angular/language-server", "typescript")},
        **{f"node_modules/{package}/{file}": NODE
           for package in ("@angular/language-service", "@angular/language-server", "typescript")
           for file in ("index.js", "bundles/language-service.js", "lib/typescript.js", "lib/tsserverlibrary.js")},
    },
    "java": {
        "pom.xml": "<project xmlns='http://maven.apache.org/POM/4.0.0'><modelVersion>4.0.0</modelVersion><groupId>made.up</groupId><artifactId>shop</artifactId><version>1</version><properties><maven.compiler.release>21</maven.compiler.release></properties><dependencies><dependency><groupId>org.mapstruct</groupId><artifactId>mapstruct-processor</artifactId><version>1.6.3</version></dependency><dependency><groupId>office</groupId><artifactId>coins</artifactId><version>1.0</version></dependency></dependencies><repositories><repository><id>office</id><url>OFFICE</url></repository></repositories></project>\n",
        "src/main/java/shop/Money.java": "package shop;\n\npublic record Money(int cents) {\n    public Money plus(Money other) {\n        return new Money(cents + other.cents);\n    }\n}\n",
        "src/main/java/shop/Cart.java": "package shop;\n\nimport java.util.List;\n\npublic class Cart {\n    public Money total(List<Money> all) {\n        return all.stream().reduce(new Money(0), (a, b) -> a.plus(b));\n    }\n}\n",
        "src/main/java/shop/Till.java": "package shop;\n\nclass Till {\n    office.Coin first;\n}\n",
    },
    # Its build builds two others to be read, and says something is out of date. The person built it once, which made a source.
    "gradle": {
        ".gitignore": "build/\n",
        "settings.gradle": "rootProject.name = 'bills'\nincludeBuild('logic')\n",
        "gradle.properties": "org.gradle.jvmargs=-Xmx3g\n",
        "build.gradle": "plugins { id 'java'; id 'my.conv' }\ntasks.register('old') { description 'old' }\ntasks.getByName('old')\nsourceSets.main.java.srcDir(layout.buildDirectory.dir('generated/made'))\nrepositories { maven { name = 'office'; url = 'OFFICE'; allowInsecureProtocol = true; credentials(PasswordCredentials) } }\ndependencies { implementation 'office:coins:1.0' }\n",
        "src/main/java/bills/Till.java": "package bills;\n\nclass Till {\n    office.Coin first;\n}\n",
        "buildSrc/src/main/java/T.java": "public class T {}\n",
        "logic/settings.gradle": "",
        "logic/build.gradle": "plugins { id 'groovy-gradle-plugin' }\n",
        "logic/src/main/groovy/my.conv.gradle": "tasks.register('x')\n",
        "src/main/java/bills/Bill.java": "package bills;\n\npublic class Bill {\n    public int cents() {\n        return 1;\n    }\n}\n",
        "src/main/java/bills/Use.java": "package bills;\n\nclass Use {\n    int all = new Bill().cents() + new Made().more();\n}\n",
        "build/generated/made/bills/Made.java": "package bills;\n\npublic class Made {\n    public int more() {\n        return 1;\n    }\n}\n",
        # What their build's annotation processors made.
        "build/generated/sources/annotationProcessor/java/main/bills/BillMaker.java": "package bills;\n\nclass BillMaker {}\n",
        "src/main/java/bills/Shop.java": "package bills;\n\nclass Shop {\n    BillMaker one;\n}\n",
    },
    "go": {
        "go.mod": "module example.com/shop\n\ngo 1.24\n",
        "money/money.go": "package money\n\ntype Money struct{ Cents int }\n",
        "main.go": 'package main\n\nimport (\n\t"fmt"\n\n\t"example.com/shop/money"\n)\n\nfunc main() {\n\tfmt.Println(money.Money{Cents: 1})\n}\n',
    },
    "rust": {
        "Cargo.toml": '[package]\nname = "shop"\nversion = "0.1.0"\nedition = "2021"\n',
        "build.rs": 'fn main() {\n    let out = std::env::var("OUT_DIR").unwrap();\n    std::fs::write(format!("{out}/made.rs"), "pub fn made() {}\\n").unwrap();\n}\n',
        "Cargo.lock": '# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = "shop"\nversion = "0.1.0"\n',
        "src/money.rs": "pub struct Money(pub i32);\n",
        "src/main.rs": 'mod money;\n\ninclude!(concat!(env!("OUT_DIR"), "/made.rs"));\n\nfn main() {\n    let _ = money::Money(1);\n    made();\n}\n',
    },
    "csharp": {
        "Shop.csproj": '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup><ItemGroup><PackageReference Include="Newtonsoft.Json" Version="13.0.3" /></ItemGroup></Project>\n',
        "Money.cs": "namespace Shop;\n\npublic record Money(int Cents);\n",
        "Program.cs": "using Newtonsoft.Json;\nusing Shop;\n\nvar one = new Money(1);\nJsonConvert.SerializeObject(one);\n",
        # What the person's own build leaves, which is no code of theirs.
        ".gitignore": "obj/\nbin/\n",
        "obj/Money.g.cs": "namespace Shop;\n\npublic record Money(int Cents);\n",
    },
}
# Tools a person has, by project, each with what it makes there.
THEIRS = {"scala": ("metals", {".metals", ".bloop", "project", "target"}), "elixir": ("elixir-ls", {".elixir_ls"})}
PROJECTS |= {
    "scala": {
        "build.sbt": 'scalaVersion := "3.3.7"\n',
        "project/build.properties": "sbt.version=1.13.2\n",
        "src/main/scala/shop/Money.scala": "package shop\n\ncase class Money(cents: Int):\n  def plus(other: Money): Money = Money(cents + other.cents)\n",
        "src/main/scala/shop/Cart.scala": "package shop\n\nobject Cart:\n  def total(all: List[Money]): Money = all.reduce((a, b) => a.plus(b))\n",
    },
    "elixir": {
        "mix.exs": 'defmodule Shop.MixProject do\n  use Mix.Project\n\n  def project, do: [app: :shop, version: "0.1.0"]\nend\n',
        "lib/money.ex": "defmodule Shop.Money do\n  defstruct cents: 0\n\n  def plus(a, b), do: %__MODULE__{cents: a.cents + b.cents}\nend\n",
        "lib/cart.ex": "defmodule Shop.Cart do\n  alias Shop.Money\n\n  def total(all), do: Enum.reduce(all, &Money.plus/2)\nend\n",
    },
}
# A project that asks for what is not here, or whose lock does not fit it: its files, a name in one of them, its line, and
# what is said. In a module of its own, where that is only seen once it is read.
GRADLE_12 = "plugins { id 'java' }\njava { toolchain { languageVersion = JavaLanguageVersion.of(12) } }\n"
CARGO = '[package]\nname = "a"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\nitoa = "1"\n'
CSPROJ = PROJECTS["csharp"]["Shop.csproj"]
LOCKED = CSPROJ.replace("</OutputType>", "</OutputType><RestorePackagesWithLockFile>true</RestorePackagesWithLockFile>")
NO_LIBRARIES = "so names from its libraries are not known"
LACKS = {
    "go-newer": (
        {"README": "x", "m/go.mod": "module a\n\ngo 1.999\n", "m/a.go": "package a\n\nfunc a() { b() }\n"},
        "b", "m/a.go", 3, "A part of this project asks for Go 1.999, and an older one reads it",
    ),
    "rust-older": (
        {"rust-toolchain.toml": '[toolchain]\nchannel = "1.40.0"\n', "Cargo.toml": CARGO, "src/lib.rs": "fn a() {\n    b();\n}\n"},
        "b", "src/lib.rs", 2, "The Rust this project asks for, 1.40.0, is not on this computer",
    ),
    "rust-no-lock": (
        {"Cargo.toml": CARGO, "src/lib.rs": "fn a() {\n    itoa::Buffer::new();\n}\n"},
        "Buffer", "src/lib.rs", 2, f"Cargo.lock does not fit this project, {NO_LIBRARIES}",
    ),
    "rust-old-lock": (
        {"Cargo.toml": CARGO, "Cargo.lock": 'version = 4\n\n[[package]]\nname = "a"\nversion = "0.1.0"\n', "src/lib.rs": "fn a() {\n    itoa::Buffer::new();\n}\n"},
        "Buffer", "src/lib.rs", 2, f"Cargo.lock does not fit this project, {NO_LIBRARIES}",
    ),
    "java-older": (
        {"settings.gradle": "plugins { id 'org.gradle.toolchains.foojay-resolver-convention' version '0.10.0' }\n", "build.gradle": GRADLE_12, "src/main/java/a/A.java": "package a;\n\nclass A {\n    B b;\n}\n"},
        "B", "src/main/java/a/A.java", 4, "The Java this project asks for, 12, is not on this computer",
    ),
    "csharp-older": (
        {"README": "x", "m/global.json": '{"sdk":{"version":"8.0.100","rollForward":"disable"}}', "m/a.csproj": CSPROJ, "m/A.cs": "class A {\n    B b;\n}\n"},
        "B", "m/A.cs", 2, "The .NET this project asks for, 8.0.100, is not on this computer",
    ),
    "csharp-old-lock": (
        {"a.csproj": LOCKED, "packages.lock.json": '{"version":1,"dependencies":{"net10.0":{}}}', "A.cs": "using Newtonsoft.Json;\nJsonConvert.SerializeObject(1);\n"},
        "SerializeObject", "A.cs", 2, f"packages.lock.json does not fit this project, {NO_LIBRARIES}",
    ),
}
# With a Go of 1.26 or newer, which has all that both ask for.
LACKS["go-old-work"] = (
    {"go.work": "go 1.25\n\nuse ./m\n", "m/go.mod": "module a\n\ngo 1.26\n", "m/a.go": "package a\n\nfunc a() { b() }\n"},
    "b", "m/a.go", 3, "go.work names an older Go than a part of this project does",
)
PROJECTS |= {name: files for name, (files, *_) in LACKS.items()}
# A version the person's own build has fetched before.
KEPT = "1.27.0"
PROJECTS["go-kept"] = {"go.mod": f"module a\n\ngo {KEPT}\n", "a.go": 'package a\n\nimport "fmt"\n\nfunc a() { fmt.Println() }\n'}
# A lock where a project has none yet, which is made elsewhere.
PROJECTS["csharp-no-lock"] = {"a.csproj": LOCKED, "A.cs": "using Newtonsoft.Json;\nJsonConvert.SerializeObject(1);\n"}
# What Angular's tool is loosened with to see that the traps catch: it takes plugins of any name, from the project.
LOOSER = {
    'if (moduleName !== "@angular/language-service") {': "if (false) {",
    "allowLocalPluginLoads: false,": "allowLocalPluginLoads: true,",
}
# The project, the name, where it is, and the end of what it leads to.
CLICKS = [
    ("plugin", "total", "src/a.ts", 4, "src/money.ts:3"),
    ("plugin", "Money", "src/a.ts", 3, "src/money.ts:2"),
    ("plugin", "cents", "src/a.ts", 5, "src/money.ts:2"),
    ("plugin", "dep", "src/a.ts", 5, "index.d.ts:1"),
    ("plugin", "Map", "src/a.ts", 6, ".d.ts:"),
    ("maps", "b", "src/a.ts", 3, "src/b.ts:1"),
    ("types", "mine", "a.js", 3, "a.js:2"),
    ("angular", "profile", "src/a.component.html", 1, "src/a.component.ts:4"),
    ("angular", "bio", "src/a.component.html", 1, "src/a.component.ts:4"),
    ("java", "plus", "src/main/java/shop/Cart.java", 7, "Money.java:4"),
    ("java", "stream", "src/main/java/shop/Cart.java", 7, "Collection.java:"),
    ("gradle", "cents", "src/main/java/bills/Use.java", 4, "Bill.java:4"),
    ("gradle", "more", "src/main/java/bills/Use.java", 4, "Made.java:4"),
    ("gradle", "BillMaker", "src/main/java/bills/Shop.java", 4, "BillMaker.java:3"),
    ("java", "Coin", "src/main/java/shop/Till.java", 4, "Coin.java:3"),
    ("gradle", "Coin", "src/main/java/bills/Till.java", 4, "Coin.java:3"),
    ("go", "Money", "main.go", 10, "money/money.go:3"),
    ("go", "Println", "main.go", 10, "fmt/print.go:"),
    ("rust", "Money", "src/main.rs", 6, "src/money.rs:1"),
    ("rust", "made", "src/main.rs", 7, "made.rs:1"),
    ("csharp", "Money", "Program.cs", 4, "Money.cs:3"),
    ("csharp", "SerializeObject", "Program.cs", 5, "JsonConvert.cs:"),
    ("csharp-no-lock", "SerializeObject", "A.cs", 2, "JsonConvert.cs:"),
    ("go-kept", "Println", "a.go", 5, "src/fmt/print.go:"),
    ("scala", "plus", "src/main/scala/shop/Cart.scala", 4, "Money.scala:4"),
    ("scala", "Money", "src/main/scala/shop/Cart.scala", 4, "Money.scala:3"),
    ("elixir", "plus", "lib/cart.ex", 4, "money.ex:4"),
    ("elixir", "Money", "lib/cart.ex", 4, "money.ex:1"),
]
LOGIN = ("clerk", secrets.token_hex(8))


def coin():
    """The class `office.Coin`, as a compiler would write it."""
    text = lambda t: b"\1" + len(t).to_bytes(2, "big") + t.encode()
    names = [text("office/Coin"), b"\7\0\1", text("java/lang/Object"), b"\7\0\3", text("SourceFile"), text("Coin.java")]
    head = b"\xca\xfe\xba\xbe\0\0\0\x34" + (len(names) + 1).to_bytes(2, "big") + b"".join(names)
    # Public, itself, what it extends, no interfaces, fields or methods, and the file it is from.
    return head + b"\0\x21\0\2\0\4\0\0\0\0\0\0\0\1\0\5\0\0\0\2\0\6"


def jar(path, bytes):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        z.writestr(path, bytes)
    return out.getvalue()


class Office(http.server.BaseHTTPRequestHandler):
    """A company's own libraries, which only its people get."""

    FILES = {
        "coins-1.0.pom": b"<project><modelVersion>4.0.0</modelVersion><groupId>office</groupId><artifactId>coins</artifactId><version>1.0</version></project>",
        "coins-1.0.jar": jar("office/Coin.class", coin()),
        "coins-1.0-sources.jar": jar("office/Coin.java", "package office;\n\npublic class Coin {}\n"),
    }

    def do_GET(self):
        word = base64.b64encode(":".join(LOGIN).encode()).decode()
        path = self.path.removeprefix("/office/coins/1.0/")
        file = self.FILES.get(path)
        if file is None and path.endswith(".sha1") and path[:-5] in self.FILES:
            file = hashlib.sha1(self.FILES[path[:-5]]).hexdigest().encode()
        is_theirs = self.headers.get("Authorization") == f"Basic {word}"
        self.send_response(404 if file is None else 200 if is_theirs else 401)
        body = file if file and is_theirs else b""
        if file and not is_theirs:
            self.send_header("WWW-Authenticate", 'Basic realm="office"')
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command == "GET":
            self.wfile.write(body)

    do_HEAD = do_GET

    def log_message(self, *_):
        pass


def write(folder, files, ran, office=""):
    for path, text in files.items():
        at = folder / path
        at.parent.mkdir(parents=True, exist_ok=True)
        at.write_text(text.replace("RAN", str(ran)).replace("OFFICE", office))
        at.chmod(0o755)


def everything(folder):
    """What is in it, empty folders too, but for git's: by path what a file says."""
    all = (at for at in folder.rglob("*") if ".git" not in at.parts)
    return {str(at.relative_to(folder)): at.read_bytes() if at.is_file() else None for at in all}


def left_running(home):
    """What runs of Java's, by what it is told."""
    all = subprocess.run(["ps", "-axww", "-o", "command="], capture_output=True, text=True, check=True).stdout
    return [line[:80] for line in all.splitlines() if str(home) in line and "java" in line.split(" ")[0]]


def installed(home, exports):
    """The versions of a language that a tool could have fetched: Go's, Gradle's, and those of the person's `rustup`."""
    rustup = Path(dict(given.split("=", 1) for given in exports).get("RUSTUP_HOME", home / ".rustup"))
    folders = home.glob("go/pkg/mod/golang.org/toolchain*"), home.glob(".gradle/jdks/*"), (rustup / "toolchains").glob("*")
    return sorted(str(at) for folder in folders for at in folder)


def loosened(tool, into):
    """A copy of Angular's tool that loads what a project names."""
    shutil.copytree(tool / "node_modules", into / "node_modules")
    at = into / "node_modules/@angular/language-server/index.js"
    text = at.read_text()
    for ours, loose in LOOSER.items():
        assert ours in text, f"Angular's tool is another one: it has no {ours}"
        text = text.replace(ours, loose)
    at.write_text(text)
    return into


def ran_when_told(command, project, path, at, home, ran, start, settings):
    """The program itself, in one session held past its answer, told `start` and `settings`: what of the project it ran.
    The app's own runs are too short to see `npm`, which comes after the answer, and have no program on their PATH."""
    ran.unlink(missing_ok=True)
    root, file = f"file://{project}", project / path
    language = {"ts": "typescript", "js": "javascript", "html": "html"}[path.rsplit(".", 1)[1]]
    opened = {"uri": f"file://{file}", "languageId": language, "version": 1, "text": file.read_text()}
    at = {"textDocument": {"uri": f"file://{file}"}, "position": {"line": at[0], "character": at[1]}}
    able = {"workspace": {"configuration": True}}
    tool = subprocess.Popen(
        command, cwd=home, env={"HOME": str(home), "PATH": str(home / "bin")},
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
    )
    end = threading.Timer(20, tool.kill)
    end.start()

    def send(*messages):
        for message in messages:
            body = json.dumps({"jsonrpc": "2.0", **message}).encode()
            tool.stdin.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
        tool.stdin.flush()

    def setting(section):
        value = settings
        for key in section.split("."):
            value = value.get(key) if isinstance(value, dict) else None
        return value

    hello = {"processId": None, "rootUri": root, "capabilities": able, "initializationOptions": start}
    send({"id": 1, "method": "initialize", "params": hello})
    answered = False
    while line := tool.stdout.readline():
        length = int(line.split(b":")[1])
        tool.stdout.readline()
        heard = json.loads(tool.stdout.read(length))
        if "method" in heard and "id" in heard:
            asked = (heard.get("params") or {}).get("items")
            send({"id": heard["id"], "result": [setting(i["section"]) for i in asked] if asked else None})
        elif heard.get("id") == 1:
            send(
                {"method": "initialized", "params": {}},
                {"method": "textDocument/didOpen", "params": {"textDocument": opened}},
                {"id": 2, "method": "textDocument/definition", "params": at},
            )
        elif heard.get("id") == 2:
            answered = bool(heard.get("result"))
            # Whatever it starts, it starts while it is still being talked to.
            threading.Timer(2, tool.stdin.close).start()
    end.cancel()
    tool.kill()
    tool.wait()
    return ran.read_text() if ran.exists() else "" if answered else "it did not answer"


def main():
    failed = 0

    def said(name, wrong):
        nonlocal failed
        failed += bool(wrong)
        print(f"{'FAILED' if wrong else 'ok':<9}{name:<36}{wrong}")

    with tempfile.TemporaryDirectory(prefix="exact-real.") as folder:
        home = Home(folder)
        ran = home.home / "ran"
        fake = home.home / "bin"
        write(fake, {name: SHELL for name in ("npm", "npx", "node", "tsc")}, ran)
        home.env["PATH"] = f"{fake}:{home.env['PATH']}"
        host = f"{CLI.upper()}_PACKS_HOST"
        home.env |= {host: os.environ[host]} if host in os.environ else {}
        office = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Office)
        threading.Thread(target=office.serve_forever, daemon=True).start()
        for name, files in PROJECTS.items():
            write(home.code / name, files, ran, f"http://127.0.0.1:{office.server_port}/")
        # Their own Maven and Gradle, with the login to it.
        write(home.home, {
            ".m2/settings.xml": f"<settings><servers><server><id>office</id><username>{LOGIN[0]}</username><password>{LOGIN[1]}</password></server></servers></settings>\n",
            ".gradle/gradle.properties": f"officeUsername={LOGIN[0]}\nofficePassword={LOGIN[1]}\n",
        }, ran)
        # Their login shell, which sets what it was given once `ready` is there.
        folders = [given for given in sys.argv[1:] if "=" not in given]
        exports = "".join(f"export {given.replace('=', "='", 1)}'\n" for given in sys.argv[1:] if "=" in given)
        # Java asks the system for the person's home, whatever HOME says, and what `metals` starts would write in the real one.
        exports += f"export JAVA_TOOL_OPTIONS=-Duser.home={home.home}\n"
        asked, ready, own = home.home / "asked", home.home / "ready", f"{fake}:/usr/bin:/bin"
        write(home.home, {"shell": f"#!/bin/sh\necho x >> {asked}\nfor last; do :; done\nPATH={own}\nif [ -e {ready} ]; then\n{exports}PATH={':'.join([*folders, own])}\nfi\nexport PATH\nexec /bin/sh -c \"$last\"\n"}, ran)
        home.env["SHELL"] = str(home.home / "shell")
        for name in PROJECTS:
            for words in (["init", "-q"], ["add", "-A"], ["commit", "-qm", "x"]):
                home.run("git", "-C", home.code / name, *words, check=True)
            home.run(home.app, "repos", "add", home.code / name, check=True)
        before = {name: everything(home.code / name) for name in PROJECTS}
        known = tomllib.loads((ROOT / "crates/core/src/intel/exact/servers.toml").read_text())["server"]
        began = time.monotonic()
        home.run(home.app, "packs", "fetch")
        early = [at.name for at in home.home.glob("**/tools/*")]
        said("nothing is here before the yes", ", ".join(early))
        said("nor is the shell asked", asked.read_text() if asked.exists() else "")
        for project in PROJECTS:
            words = [home.app, "packs", "allow"]
            plan = subprocess.run(words, cwd=home.code / project, env=home.env, capture_output=True, text=True)
            code = re.search(r"--yes=\w+", plan.stdout + plan.stderr)
            given = [*words, code[0]] if plan.returncode == 3 and code else words
            done = subprocess.run(given, cwd=home.code / project, env=home.env, capture_output=True, text=True)
            said(f"{project}: the yes", "" if code and done.returncode == 0 else plan.stderr + done.stderr)

        def tools():
            return {tool["name"]: tool for tool in json.loads(home.run(home.app, "packs", "fetch", "--json"))["tools"]}

        there, missing = tools(), set()
        for server in known:
            if needs := server.get("needs"):
                right = f"{needs['title']} is not on this computer"
                # One of the system's own is there from the start.
                if not (Path("/usr/bin") / needs["program"]).exists():
                    why = there[server["name"]].get("why")
                    said(f"{server['title']}: says what is missing", "" if why == right else f"it says {why}")
        ready.touch()
        exports = [given for given in sys.argv[1:] if "=" in given]
        if shutil.which("go", path=":".join(folders)):
            asks = home.code / "go-kept"
            subprocess.run(["go", "version"], cwd=asks, env=home.env | {"PATH": ":".join([*folders, "/usr/bin"])}, capture_output=True)
        had = installed(home.home, exports)
        there = tools()
        took = time.monotonic() - began
        for server in known:
            tool = there.get(server["name"])
            wrong = "no project here is read by it" if tool is None else "" if tool["state"] == "here" else tool.get("why", tool["state"])
            if tool and tool["state"] == "lacks" and not any((Path(at) / server["needs"]["program"]).exists() for at in folders):
                missing |= set(server["languages"])
                print(f"{'left out':<9}{server['title']}: {wrong}")
                continue
            said(f"{server['title']} {server['version']}", wrong)
        for project, (program, _) in THEIRS.items():
            if not any((Path(at) / program).exists() for at in folders):
                missing.add(project)
                print(f"{'left out':<9}{program}: it is in no folder that was given")
        moment, heaps = False, set()

        def look_at_gradle():
            while not over.wait(0.2):
                all = subprocess.run(["ps", "-axww", "-o", "command="], capture_output=True, text=True).stdout
                heaps.update(heap for line in all.splitlines() if "GradleDaemon" in line for heap in re.findall(r"-Xmx\w+", line))

        over = threading.Event()
        threading.Thread(target=look_at_gradle, daemon=True).start()

        def click(project, name, path, line):
            # A command knows the person's own tools by its PATH, as a terminal has it.
            path_ = {"PATH": ":".join([*folders, home.env["PATH"]])} if project in THEIRS else {}
            return subprocess.run(
                [home.app, "intel", "peek", name, "--from", path, "--at", str(line), "--json"],
                cwd=home.code / project, env=home.env | path_, capture_output=True, text=True,
            )

        for project, name, path, line, right in CLICKS:
            if project.split("-")[0] in missing:
                continue
            done = click(project, name, path, line)
            found = json.loads(done.stdout or "{}").get("found", [])
            places = [(f"{d['path']}:{d['line']}", d["why"]) for d in found]
            # What nobody measured stands over our own answer.
            told = places[:1] if project in THEIRS else places
            ok = bool(places) and all(right in place and why == "exact" for place, why in told)
            said(f"{project}: {name}", "" if ok else f"{places} is not {right}. {done.stderr.strip()}")
            moment |= any(home.home.glob("**/projects/java-*/*/tmp/jdt-apt-*"))
            if project in ("gradle", "scala"):
                said(f"{project}: nothing runs on", ", ".join(left_running(home.home)))
        for project, (_, name, path, line, right) in LACKS.items():
            if project.split("-")[0] not in missing:
                done = click(project, name, path, line)
                says = done.stdout + done.stderr
                said(f"{project}: says why", "" if right in says else f"it says {says.strip()[-300:]}")
        new = [at for at in installed(home.home, exports) if at not in had]
        said("no version of a language is installed", ", ".join(new))
        over.set()
        said("gradle: has the memory we give it", "" if heaps == {"-Xmx1g"} else f"it has {sorted(heaps)}")
        said("java: its own folder for a moment", "" if moment else "nothing was in it")
        said("gradle: builds what it reads there", "" if list(home.home.glob("**/projects/java-*/*/builds/*/classes")) else "nothing is in it")
        time.sleep(1)
        said("nothing of a project ran", ran.read_text() if ran.exists() else "")
        ran.unlink(missing_ok=True)
        program = next(home.home.glob("**/tools/typescript-*/lib/tsc"), None)
        call = [program, "--lsp", "--stdio"]
        server = next(s for s in known if s["name"] == "typescript")
        ours = json.loads(server["init"]), json.loads(server["settings"])
        on = {"runExternalCode": True}, {"js/ts": {"tsserver": {"automaticTypeAcquisition": {"enabled": True}}, "contentMappers": {"enabled": True}}}
        for project, path in (("maps", "src/a.ts"), ("types", "a.js")) if program else ():
            told = lambda how: ran_when_told(call, home.code / project, path, (2, 0), home.home, ran, *how)
            said(f"{project}: our switches hold", told(ours))
            caught = told(on)
            said(f"{project}: the trap can catch", "" if str(home.home) in caught or "evil" in caught else f"nothing ran where it was told to {caught}")
        tool = next(home.home.glob("**/tools/angular-*"), None)
        if tool:
            server = next(s for s in known if s["name"] == "angular")
            template, loose = "src/a.component.html", loosened(tool, home.home / "loose")

            def angular(of, walled):
                args = server["args"] if walled else [a for a in server["args"] if not a.startswith(("--permission", "--allow"))]
                call = [tool / server["program"], *(a.replace("{tool}", str(of)) for a in args)]
                at = (0, PROJECTS["angular"][template].index("bio"))
                return ran_when_told(call, home.code / "angular", template, at, home.home, ran, None, {})

            said("angular: loads nothing of a project", angular(tool, walled=False))
            caught = angular(loose, walled=False)
            said("angular: the trap can catch", "" if "evil" in caught else f"nothing ran where it may {caught}")
            said("angular: Node's wall holds", angular(loose, walled=True))
        for project in PROJECTS:
            had, has = before[project], everything(home.code / project)
            new = sorted(at for at in had.keys() | has.keys() if at not in had or at not in has or had[at] != has[at])
            # Maven's makes the folders it would build into, and leaves them empty.
            if project == "java":
                new = [at for at in new if at.split("/")[0] != "target" or has.get(at) is not None]
            if project in THEIRS:
                new = [at for at in new if at.split("/")[0] not in THEIRS[project][1] or at in had]
            said(f"{project}: nothing written", ", ".join(new[:5]))
    print(f"{'some failed' if failed else 'all well'}, {took:.0f} s of fetching")
    return bool(failed)


if __name__ == "__main__":
    sys.exit(main())
