//! Law: what is read of a library in a lock file is what was locked: its version, where it is from and its hash. One that
//! is there in two versions with nothing that says which is meant is said to be there in both, and one that is not there is
//! nobody's. A lock file that is cut off or garbled gives no version that does not stand in it.
//!
//! Source: decided 2026-12-26: one without a version that is sure says so and never guesses;
//! `docs/code-intelligence.md`, "A library that is not here".
//! Domain: the nine kinds of lock file as their own tools write them, in the older and the newer shapes; libraries of the
//! public registry, of another, of git and of a folder, some in two versions, some whose name begins with another's; a
//! file in the project's root or in one of its packages; any cut, and any line taken out or doubled. Held apart: what a
//! tool writes that is not here, which eight real projects were read for by hand.
//! Reference: the list the file was written from.
//! Production path: `deps::lock::find`, behind every click on a library's name.
//! Prove it rejects: `the_check_sees_a_wrong_version`.

mod oracle;

use base64::Engine as _;
use murdock_core::intel::deps::lock::{Asked, Found, From, Hash, Kind, find};
use proptest::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Origin {
    Public,
    Other,
    Git,
    Here,
}
use Origin::*;

#[derive(Debug, Clone, PartialEq)]
struct Lib {
    name: usize,
    version: String,
    origin: Origin,
    sum: u8,
    is_hashed: bool,
}

/// Where the code asks from, and which of two versions its package says it needs.
const FOLDER: &str = "packages/a";

/// Every shape a kind is written in, with four names, the first of which begins the second.
const SHAPES: [(Kind, usize, [&str; 4]); 15] = [
    (Kind::Npm, 1, ["left", "left-pad", "@acme/left", "zod"]),
    (Kind::Npm, 3, ["left", "left-pad", "@acme/left", "zod"]),
    (Kind::Pnpm, 6, ["left", "left-pad", "@acme/left", "zod"]),
    (Kind::Pnpm, 9, ["left", "left-pad", "@acme/left", "zod"]),
    (Kind::Pnpm, 13, ["left", "left-pad", "@acme/left", "zod"]),
    (Kind::Yarn, 1, ["left", "left-pad", "@acme/left", "zod"]),
    (Kind::Yarn, 4, ["left", "left-pad", "@acme/left", "zod"]),
    (Kind::Cargo, 0, ["serde", "serde-json", "zip_too", "z"]),
    (Kind::Go, 0, ["example.com/a", "example.com/a/v2", "github.com/acme/Left", "gopkg.in/yaml.v3"]),
    (Kind::Python, 0, ["flask", "flask-login", "zope.interface", "z"]),
    (Kind::Python, 1, ["flask", "flask-login", "zope.interface", "z"]),
    (Kind::Bundler, 0, ["rails", "rails-html-sanitizer", "z", "json_too"]),
    (Kind::Composer, 0, ["acme/left", "acme/left-pad", "z/z", "laravel/framework"]),
    (Kind::Hex, 0, ["phoenix", "phoenix_live_view", "z", "ecto"]),
    (Kind::Hex, 1, ["phoenix", "phoenix_live_view", "z", "ecto"]),
];

/// Whether this kind of file can hold one name twice.
fn holds_two(kind: Kind) -> bool {
    matches!(kind, Kind::Npm | Kind::Pnpm | Kind::Yarn | Kind::Cargo | Kind::Python)
}

/// Whether what the file says of `lib` includes where it is from, or its hash.
fn says_from(kind: Kind, shape: usize) -> bool {
    !(kind == Kind::Pnpm || kind == Kind::Go || (kind, shape) == (Kind::Yarn, 4))
}

fn says_hash(kind: Kind, shape: usize) -> bool {
    (kind, shape) != (Kind::Yarn, 4)
}

fn hex(byte: u8, len: usize) -> String {
    format!("{byte:02x}").repeat(len)
}

fn sri(lib: &Lib) -> String {
    format!("sha512-{}", base64::engine::general_purpose::STANDARD.encode([lib.sum; 64]))
}

fn tgz(name: &str, lib: &Lib) -> String {
    let base = name.rsplit('/').next().unwrap();
    match lib.origin {
        Public => format!("https://registry.npmjs.org/{name}/-/{base}-{}.tgz", lib.version),
        Other => format!("https://npm.acme.dev/repo/{name}/-/{base}-{}.tgz", lib.version),
        Git => format!("git+ssh://git@github.com/{base}.git#{}", hex(lib.sum, 20)),
        Here => format!("file:../{base}"),
    }
}

/// The lock file, and the other files of the project it is read with. `wants` says which of two versions `FOLDER` needs.
fn write(
    kind: Kind,
    shape: usize,
    names: &[&str; 4],
    libs: &[Lib],
    wants: usize,
) -> (String, Vec<(String, String)>) {
    let mut out = String::new();
    let mut beside = Vec::new();
    // The first of a name lies at the top, and the second below the package that needs it.
    let nth = |ix: usize| libs[..ix].iter().filter(|l| l.name == libs[ix].name).count();
    let chosen: Vec<(usize, &Lib)> = (0..4)
        .filter_map(|name| {
            let of_it: Vec<&Lib> = libs.iter().filter(|l| l.name == name).collect();
            Some((name, *of_it.get(wants.min(of_it.len().checked_sub(1)?))?))
        })
        .collect();
    let list = |of: &dyn Fn(usize, &Lib) -> String, by: &str| {
        libs.iter().enumerate().map(|(ix, l)| of(ix, l)).collect::<Vec<_>>().join(by)
    };
    let integrity =
        |l: &Lib| if l.is_hashed { format!(", \"integrity\": \"{}\"", sri(l)) } else { String::new() };
    match (kind, shape) {
        (Kind::Npm, 1) => {
            let one = |_: usize, l: &Lib| {
                let (name, at) = (names[l.name], tgz(names[l.name], l));
                match l.origin {
                    Git | Here => format!("\"{name}\": {{\"version\": \"{at}\"}}"),
                    _ => format!(
                        "\"{name}\": {{\"version\": \"{}\", \"resolved\": \"{at}\"{}}}",
                        l.version,
                        integrity(l)
                    ),
                }
            };
            out = format!("{{\"lockfileVersion\": 1, \"dependencies\": {{{}}}}}", list(&one, ",\n"));
        }
        (Kind::Npm, _) => {
            let one = |ix: usize, l: &Lib| {
                let name = names[l.name];
                let at = if nth(ix) == 0 { String::new() } else { format!("{FOLDER}/") };
                match l.origin {
                    Here => {
                        format!("\"{at}node_modules/{name}\": {{\"resolved\": \"libs/x\", \"link\": true}}")
                    }
                    _ => format!(
                        "\"{at}node_modules/{name}\": {{\"version\": \"{}\", \"resolved\": \"{}\"{}}}",
                        l.version,
                        tgz(name, l),
                        integrity(l)
                    ),
                }
            };
            out = format!(
                "{{\"lockfileVersion\": 3, \"packages\": {{\"\": {{\"name\": \"own\"}},\n{}}}}}",
                list(&one, ",\n")
            );
        }
        (Kind::Pnpm, _) => {
            let id = |l: &Lib| match l.origin {
                Here => "link:../left".to_string(),
                _ => l.version.clone(),
            };
            let resolution = |l: &Lib| match l.origin {
                Public => format!("{{integrity: {}}}", sri(l)),
                Other => format!("{{integrity: {}, tarball: {}}}", sri(l), tgz(names[l.name], l)),
                _ => format!("{{tarball: https://codeload.github.com/a/b/tar.gz/{}}}", hex(l.sum, 20)),
            };
            let packages = || libs.iter().filter(|l| l.origin != Here);
            if shape == 13 {
                let deps: Vec<String> = chosen
                    .iter()
                    .map(|(n, l)| {
                        format!("\"{}\": {{\"specifier\": \"^1\", \"version\": \"{}\",}}", names[*n], id(l))
                    })
                    .collect();
                let all: Vec<String> = packages()
                    .map(|l| {
                        format!(
                            "\"{}@{}\": {{\"resolution\": {}}}",
                            names[l.name],
                            l.version,
                            match l.origin {
                                Public => format!("{{\"integrity\": \"{}\"}}", sri(l)),
                                Other => format!(
                                    "{{\"integrity\": \"{}\", \"tarball\": \"{}\"}}",
                                    sri(l),
                                    tgz(names[l.name], l)
                                ),
                                _ => format!(
                                    "{{\"tarball\": \"https://codeload.github.com/a/b/tar.gz/{}\"}}",
                                    hex(l.sum, 20)
                                ),
                            }
                        )
                    })
                    .collect();
                out = format!(
                    "---\nlockfileVersion: '9.0'\npackages:\n\n---\n{{\"lockfileVersion\": \"13.0\", \"projects\": {{\"{FOLDER}\": {{\"dependencies\": {{{},}},}},}}, \"packages\": {{{},}},}}\n",
                    deps.join(", "),
                    all.join(",\n")
                );
            } else {
                out += &format!(
                    "lockfileVersion: '{shape}.0'\n\nimporters:\n\n  {FOLDER}:\n    dependencies:\n"
                );
                for (n, l) in &chosen {
                    out += &format!(
                        "      '{}':\n        specifier: ^1\n        version: {}\n",
                        names[*n],
                        id(l)
                    );
                }
                out += "\npackages:\n";
                for l in packages() {
                    let slash = if shape == 6 { "/" } else { "" };
                    out += &format!(
                        "\n  '{slash}{}@{}':\n    resolution: {}\n    engines: {{node: '>=4'}}\n",
                        names[l.name],
                        l.version,
                        resolution(l)
                    );
                }
            }
        }
        (Kind::Yarn, _) => {
            let range = |l: &Lib| {
                if l.origin == Here { "file:../left".to_string() } else { format!("^{}", l.version) }
            };
            let needs: Vec<String> =
                chosen.iter().map(|(n, l)| format!("\"{}\": \"{}\"", names[*n], range(l))).collect();
            beside.push((
                format!("{FOLDER}/package.json"),
                format!("{{\"dependencies\": {{{}}}}}", needs.join(", ")),
            ));
            for l in libs {
                let name = names[l.name];
                if shape == 1 {
                    out += &format!(
                        "\n\"{name}@{}\", \"{name}@>=0 <9{}\":\n  version \"{}\"\n",
                        range(l),
                        l.version,
                        l.version
                    );
                    if l.origin != Here {
                        out += &format!("  resolved \"{}\"\n", tgz(name, l));
                    }
                    if l.is_hashed && l.origin != Here {
                        out += &format!("  integrity {}\n", sri(l));
                    }
                } else {
                    let (range, how) = match l.origin {
                        Public | Other => (format!("npm:^{}", l.version), format!("npm:{}", l.version)),
                        Git => (format!("^{}", l.version), "https://github.com/a/b.git#commit=1".to_string()),
                        Here => ("file:../left".to_string(), "file:../left#../left::hash=1".to_string()),
                    };
                    out += &format!(
                        "\n\"{name}@{range}\":\n  version: {}\n  resolution: \"{name}@{how}\"\n  checksum: 10c0/{}\n  languageName: node\n",
                        l.version,
                        hex(l.sum, 64)
                    );
                }
            }
        }
        (Kind::Cargo, _) => {
            let needs: Vec<String> =
                chosen.iter().map(|(n, l)| format!(" \"{} {}\",\n", names[*n], l.version)).collect();
            out = format!(
                "version = 4\n\n[[package]]\nname = \"own\"\nversion = \"0.0.0\"\ndependencies = [\n{}]\n",
                needs.concat()
            );
            beside.push((format!("{FOLDER}/Cargo.toml"), "[package]\nname = \"own\"\n".to_string()));
            for l in libs {
                out += &format!("\n[[package]]\nname = \"{}\"\nversion = \"{}\"\n", names[l.name], l.version);
                out += &match l.origin {
                    Public => {
                        "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n".to_string()
                    }
                    Other => "source = \"sparse+https://crates.acme.dev/index/\"\n".to_string(),
                    Git => format!("source = \"git+https://github.com/a/b?rev=1#{}\"\n", hex(l.sum, 20)),
                    Here => String::new(),
                };
                if l.is_hashed && matches!(l.origin, Public | Other) {
                    out += &format!("checksum = \"{}\"\n", hex(l.sum, 32));
                }
            }
        }
        (Kind::Go, _) => {
            out = "module acme.dev/own\n\ngo 1.24\n\nrequire (\n".to_string();
            let mut sums = String::new();
            for l in libs {
                out += &format!("\t{} v{} // indirect\n", names[l.name], l.version);
                if l.is_hashed {
                    let sum = |byte| base64::engine::general_purpose::STANDARD.encode([byte; 32]);
                    sums += &format!(
                        "{0} v{1}/go.mod h1:{2}\n{0} v{1} h1:{3}\n",
                        names[l.name],
                        l.version,
                        sum(!l.sum),
                        sum(l.sum)
                    );
                }
            }
            out += ")\n";
            for l in libs {
                match l.origin {
                    Here => out += &format!("\nreplace {} => ../left\n", names[l.name]),
                    Git => {
                        out += &format!(
                            "\nreplace {} v{} => github.com/fork/left v9.9.9\n",
                            names[l.name], l.version
                        )
                    }
                    _ => {}
                }
            }
            beside.push(("go.sum".to_string(), sums));
        }
        (Kind::Python, _) => {
            if shape == 0 {
                out = "version = 1\nrevision = 3\nrequires-python = \">=3.12\"\n".to_string();
            }
            for l in libs {
                let name = names[l.name];
                let file = format!("{}-{}-py3-none-any.whl", name.replace('-', "_"), l.version);
                let sum = if l.is_hashed {
                    format!(", hash = \"sha256:{}\"", hex(l.sum, 32))
                } else {
                    String::new()
                };
                out += &format!("\n[[package]]\nname = \"{name}\"\nversion = \"{}\"\n", l.version);
                if shape == 0 {
                    out += &match l.origin {
                        Public => "source = { registry = \"https://pypi.org/simple\" }\n".to_string(),
                        Other => "source = { registry = \"https://pypi.acme.dev/simple\" }\n".to_string(),
                        Git => format!(
                            "source = {{ git = \"https://github.com/a/b?rev=1#{}\" }}\n",
                            hex(l.sum, 20)
                        ),
                        Here => "source = { editable = \"libs/left\" }\n".to_string(),
                    };
                    out += &format!(
                        "wheels = [\n    {{ url = \"https://files.pythonhosted.org/packages/aa/bb/{file}\"{sum}, size = 9 }},\n]\n"
                    );
                } else {
                    out += &format!("files = [\n    {{file = \"{file}\"{sum}}},\n]\n");
                    out += match l.origin {
                        Public => "",
                        Other => {
                            "\n[package.source]\ntype = \"legacy\"\nurl = \"https://pypi.acme.dev/simple\"\nreference = \"acme\"\n"
                        }
                        Git => {
                            "\n[package.source]\ntype = \"git\"\nurl = \"https://github.com/a/b.git\"\nreference = \"main\"\n"
                        }
                        Here => "\n[package.source]\ntype = \"directory\"\nurl = \"libs/left\"\n",
                    };
                }
            }
        }
        (Kind::Bundler, _) => {
            for (section, origin, remote) in [
                ("GIT", Git, "https://github.com/a/b.git"),
                ("PATH", Here, "libs/left"),
                ("GEM", Public, "https://rubygems.org/"),
                ("GEM", Other, "https://gems.acme.dev/"),
            ] {
                out += &format!("{section}\n  remote: {remote}\n  specs:\n");
                for l in libs.iter().filter(|l| l.origin == origin) {
                    out += &format!("    {} ({})\n      z (>= 0.1)\n", names[l.name], l.version);
                }
                out += "\n";
            }
            out += "PLATFORMS\n  ruby\n\nDEPENDENCIES\n  rails (~> 1)\n\nCHECKSUMS\n";
            for l in libs {
                let sum = if l.is_hashed { format!(" sha256={}", hex(l.sum, 32)) } else { String::new() };
                out += &format!("  {} ({}){sum}\n", names[l.name], l.version);
            }
            out += "\nBUNDLED WITH\n   2.6.0\n";
        }
        (Kind::Composer, _) => {
            let one = |ix: usize, l: &Lib| {
                let (name, sum) = (names[l.name], if l.is_hashed { hex(l.sum, 20) } else { String::new() });
                let dist = match l.origin {
                    Here => "{\"type\": \"path\", \"url\": \"libs/left\", \"reference\": \"1\"}".to_string(),
                    Git => "{\"type\": \"zip\", \"url\": \"https://gitlab.acme.dev/a.zip\"}".to_string(),
                    _ => format!(
                        "{{\"type\": \"zip\", \"url\": \"https://api.github.com/repos/{name}/zipball/{}\", \"shasum\": \"{sum}\"}}",
                        hex(l.sum, if l.sum.is_multiple_of(2) { 20 } else { 32 })
                    ),
                };
                let from = match l.origin {
                    Public => ", \"notification-url\": \"https://packagist.org/downloads/\"",
                    Other => ", \"notification-url\": \"https://repo.acme.dev/downloads/\"",
                    _ => "",
                };
                format!(
                    "{{\"name\": \"{name}\", \"version\": \"{}\", \"dist\": {dist}, \"autoload\": {{\"psr-4\": {{\"N{ix}\\\\\": \"src/\"}}}}{from}}}",
                    l.version
                )
            };
            out = format!("{{\"packages\": [{}], \"packages-dev\": []}}", list(&one, ",\n"));
        }
        (Kind::Hex, _) => {
            out = "%{\n".to_string();
            for l in libs {
                let name = names[l.name];
                let sum = if l.is_hashed && shape == 0 {
                    format!(", \"{}\"", hex(l.sum, 32))
                } else {
                    String::new()
                };
                let from = if l.origin == Other { "hexpm:acme" } else { "hexpm" };
                out += &match l.origin {
                    Git => format!(
                        "  \"{name}\": {{:git, \"https://github.com/a/b.git\", \"{}\", []}},\n",
                        hex(l.sum, 20)
                    ),
                    Here => String::new(),
                    _ => format!(
                        "  \"{name}\": {{:hex, :{name}, \"{}\", \"{}\", [:mix], [{{:z, \"~> 1.0\", [hex: :z, repo: \"hexpm\", optional: false]}}], \"{from}\"{sum}}},\n",
                        l.version,
                        hex(!l.sum, 32)
                    ),
                };
            }
            out += "}\n";
        }
    }
    (out, beside)
}

/// What of `found` is not what was locked, for the name `name` asked in `FOLDER`.
fn wrong(kind: Kind, shape: usize, libs: &[Lib], name: usize, wants: usize, found: &Found) -> Option<String> {
    // `a/v2` is a folder of the module `a` where it is no module of its own.
    let is_there = |name: usize| libs.iter().any(|l| l.name == name);
    let name = if kind == Kind::Go && name == 1 && !is_there(1) { 0 } else { name };
    // A folder's is not in mix.lock at all, and a member of the project in no lock file by that name.
    let of_it: Vec<&Lib> =
        libs.iter().filter(|l| l.name == name && !(kind == Kind::Hex && l.origin == Here)).collect();
    // uv and poetry say nothing of who needs which.
    let is_unsaid = kind == Kind::Python && of_it.len() > 1;
    let want = match of_it.len() {
        0 => return (*found != Found::Nobody).then(|| "somebody, and it is not there".to_string()),
        _ if is_unsaid => None,
        n => Some(of_it[wants.min(n - 1)]),
    };
    match (want, found) {
        (None, Found::Several(_, versions)) => {
            let mut all: Vec<&String> = of_it.iter().map(|l| &l.version).collect();
            all.sort();
            all.dedup();
            (versions.iter().collect::<Vec<_>>() != all).then(|| format!("{versions:?}, and not {all:?}"))
        }
        (Some(lib), Found::One(is)) => {
            let from = match (&is.from, lib.origin) {
                (From::Private(_), Git | Here) => true,
                (From::Registry(at), Public) => !at.contains("acme.dev") && says_from(kind, shape),
                (From::Registry(at), Other) => at.contains("acme"),
                (From::Unsaid, Public | Other) => !says_from(kind, shape),
                _ => false,
            };
            if !from {
                return Some(format!("from {:?}, and it is {:?}", is.from, lib.origin));
            }
            if matches!(is.from, From::Private(_)) {
                return None;
            }
            if is.version.trim_start_matches('v') != lib.version {
                return Some(format!("version {}, and it is {}", is.version, lib.version));
            }
            if is.files.iter().any(|f| f.hash == Some(Hash::Unread)) {
                return Some("its hash does not read".to_string());
            }
            let byte = |hash: &Hash| match hash {
                Hash::Unread => 0,
                Hash::Sha1(b) | Hash::Sha256(b) | Hash::Sha512(b) | Hash::GoFiles(b) => b[0],
            };
            let sum = is.files.first().and_then(|f| f.hash.as_ref()).map(byte);
            let always = kind == Kind::Pnpm;
            let never = !says_hash(kind, shape) || (kind, shape) == (Kind::Hex, 1);
            let real = ((lib.is_hashed || always) && !never).then_some(lib.sum);
            (sum != real).then(|| format!("hash {sum:?}, and it is {real:?}"))
        }
        (want, found) => Some(format!("{found:?}, and it is {want:?}")),
    }
}

fn ask(kind: Kind, text: &str, beside: &[(String, String)], name: &str) -> Found {
    let read = |file: &str| beside.iter().find(|(f, _)| f == file).map(|(_, text)| text.clone());
    find(kind, text, &Asked { name, folder: FOLDER, by: None, read: &read })
}

fn a_lib() -> impl Strategy<Value = Lib> {
    let origin = prop_oneof![4 => Just(Public), 1 => Just(Other), 1 => Just(Git), 1 => Just(Here)];
    (0..4usize, (0..3u8, 0..12u8, 0..3u8), origin, any::<u8>(), any::<bool>()).prop_map(
        |(name, (a, b, c), origin, sum, is_hashed)| Lib {
            name,
            version: format!("{a}.{b}.{c}"),
            origin,
            sum,
            is_hashed,
        },
    )
}

/// A project: the shape of its lock file, what is locked, and which of two its package needs.
fn a_project() -> impl Strategy<Value = (usize, Vec<Lib>, usize)> {
    (0..SHAPES.len(), prop::collection::vec(a_lib(), 0..7), 0..2usize).prop_map(|(shape, all, wants)| {
        let (kind, number, _) = SHAPES[shape];
        let most = if holds_two(kind) && (kind, number) != (Kind::Npm, 1) { 2 } else { 1 };
        let mut libs: Vec<Lib> = Vec::new();
        for lib in all {
            let same: Vec<&Lib> = libs.iter().filter(|l| l.name == lib.name).collect();
            // Two of one name are two versions, and only a registry has two.
            let fits = same.is_empty() || lib.origin == Public && same.iter().all(|l| l.origin == Public);
            if same.len() < most && fits && same.iter().all(|l| l.version != lib.version) {
                libs.push(lib);
            }
        }
        (shape, libs, wants)
    })
}

proptest! {
    #![proptest_config(oracle::config())]

    #[test]
    fn what_is_read_is_what_was_locked((shape, libs, wants) in a_project()) {
        let (kind, number, names) = SHAPES[shape];
        let (text, beside) = write(kind, number, &names, &libs, wants);
        // npm's first of a name lies at the top, and its second where the package is.
        let wants = if kind == Kind::Npm { 1 } else { wants };
        for (name, called) in names.iter().enumerate() {
            let found = ask(kind, &text, &beside, called);
            let is_wrong = wrong(kind, number, &libs, name, wants, &found);
            prop_assert!(is_wrong.is_none(), "{kind:?} {called}: {}\n{text}", is_wrong.unwrap_or_default());
        }
    }

    #[test]
    fn a_garbled_one_makes_nothing_up((shape, libs, wants) in a_project(), cut in any::<prop::sample::Index>(), line in any::<prop::sample::Index>(), how in 0..3u8) {
        let (kind, number, names) = SHAPES[shape];
        let (text, beside) = write(kind, number, &names, &libs, wants);
        let mut lines: Vec<&str> = text.split('\n').collect();
        let at = line.index(lines.len());
        let garbled = match how {
            0 => text[..text.floor_char_boundary(cut.index(text.len() + 1))].to_string(),
            1 => { lines.remove(at); lines.join("\n") }
            _ => { lines.insert(at, lines[at]); lines.join("\n") }
        };
        for name in names {
            let versions = match ask(kind, &garbled, &beside, name) {
                Found::One(is) => vec![is.version],
                Found::Several(_, versions) => versions,
                Found::Nobody => Vec::new(),
            };
            for version in versions {
                prop_assert!(garbled.contains(&version), "{kind:?} {name} at {version}\n{garbled}");
            }
        }
    }
}

#[test]
fn the_check_sees_a_wrong_version() {
    let lib =
        |version: &str| Lib { name: 0, version: version.into(), origin: Public, sum: 7, is_hashed: true };
    let (kind, number, names) = SHAPES[7];
    let (text, beside) = write(kind, number, &names, &[lib("1.0.0")], 0);
    let found = ask(kind, &text, &beside, names[0]);
    assert_eq!(wrong(kind, number, &[lib("1.0.0")], 0, 0, &found), None);
    assert!(wrong(kind, number, &[lib("1.0.1")], 0, 0, &found).is_some());
    let other = Lib { sum: 8, ..lib("1.0.0") };
    assert!(wrong(kind, number, &[other], 0, 0, &found).is_some());
    let private = Lib { origin: Other, ..lib("1.0.0") };
    assert!(wrong(kind, number, &[private], 0, 0, &found).is_some());
    assert!(wrong(kind, number, &[], 0, 0, &found).is_some());
}
