//! Law: a registry is told a library's name by itself only where the lock file and every setting mean the public one: then
//! at its own host, over https, for that name and version, and held to the lock file's hash. Where the lock file does not
//! say whose a name is, where it begins like the project's own, and where a setting or the person's shell could not be read,
//! a person is asked. A docs link stands exactly where the name may be told. No sign-in of
//! a setting is ever repeated. What an archive holds is written inside the library's own folder or nowhere: a path that
//! leads out refuses all of it, links and hidden files are left out, and bytes that are not those of the lock file's hash
//! leave nothing. No more is kept than may be, the ones nobody read for the longest time go first, and of several that want
//! the same library at once one fetches it for all.
//!
//! Source: decided 2026-12-26: private names must not leak, and an archive is a stranger's; its safety review
//! the same day; `docs/code-intelligence.md`, "A library that is not here".
//! Domain: projects of seven registries whose lock file says the public registry, another, none, git or a folder, with a
//! hash, none, or one that does not read, and any of the settings that name another place, in the project, above it, the
//! person's home, this app's environment, a new terminal's, or a `.env`, each also as a file that is not to be read; a shell
//! that said something, nothing, or was not asked; archives of
//! Cargo's and Go's kind with files, links, hidden files, the same name twice, a file where another has a folder, and paths
//! that lead out in each way there is, with one byte changed or cut off; shelves with other limits. Held apart: the web
//! itself, and where it sends one on to (`intel_library_fetch.rs`); the yes itself, and what one click fetches
//! (`oracle_intel_library_click.rs`); limits on size (`deps/library.rs`).
//! Reference: what was put in; for the settings, a table of which of them send a name elsewhere, and which name another
//! place at all.
//! Production path: `deps::library::in_lock` and `Shelf::fetch`, behind the card, `intel peek` and no
//! page that opens.
//! Prove it rejects: `the_check_sees_a_file_outside`.

mod oracle;
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use murdock_core::intel::deps::library::{Shelf, Want, in_lock};
use murdock_core::intel::deps::{Ctx, Spec, spec};
use murdock_core::intel::exact::Shell;
use proptest::prelude::*;
use sha2::{Digest, Sha256};
use support::tool::{put, tar_gz_of};

fn spec_of(name: &str) -> Spec {
    spec::load(None).0.into_iter().find(|s| s.file.name == name).unwrap()
}

fn ctx(dir: &Path) -> Ctx {
    Ctx {
        root: dir.join("repo"),
        from_dir: dir.join("repo/packages/a"),
        home: Some(dir.join("home")),
        machine: dir.join("machine"),
        env: BTreeMap::from([
            ("CARGO_HOME".into(), dir.join("home/.cargo").display().to_string()),
            ("GOROOT".into(), dir.join("go").display().to_string()),
        ]),
        shell: Default::default(),
        cache: dir.join("cache"),
    }
}

/// Where a lock file says the library is from.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Says {
    Public,
    Other,
    Nothing,
    Git,
}
use Says::*;

/// The hash that a lock file has of it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sum {
    Good,
    Gone,
    /// Cut short.
    Odd,
}

impl Sum {
    fn bytes(self, whole: usize) -> Option<Vec<u8>> {
        match self {
            Sum::Good => Some(vec![0xab; whole]),
            Sum::Odd => Some(vec![0xab; whole - 1]),
            Sum::Gone => None,
        }
    }

    fn hex(self, whole: usize) -> Option<String> {
        Some(self.bytes(whole)?.iter().map(|b| format!("{b:02x}")).collect())
    }

    fn base64(self, whole: usize) -> Option<String> {
        Some(base64::engine::general_purpose::STANDARD.encode(self.bytes(whole)?))
    }
}

/// `text` with the hash written in at `{}`, or nothing where there is none.
fn with(text: &str, sum: Option<String>) -> String {
    sum.map(|sum| text.replace("{}", &sum)).unwrap_or_default()
}

type Files = [(&'static str, String); 2];

/// One ecosystem: what its lock file says, and the settings that send a name elsewhere.
struct Project {
    spec: &'static str,
    /// Its lock file, and one more. None where it cannot say that.
    lock: fn(&str, Says, Sum) -> Option<Files>,
    /// Each library in it has a hash.
    has_every_hash: bool,
    /// A plain name, one of an owner that publishes for everybody, one of an owner nobody knows, and one of the project's own.
    names: [&'static str; 4],
    /// Which of them are whoever's who runs the registry.
    known: [bool; 4],
    own: (&'static str, &'static str),
    host: &'static str,
    /// The file or the variable, what it says, and which of the names it sends elsewhere.
    settings: &'static [(&'static str, &'static str, [bool; 4])],
}

const ALL: [bool; 4] = [true; 4];
const NONE: [bool; 4] = [false; 4];
const UNUSED: (&str, String) = ("unused.lock", String::new());

const PROJECTS: [Project; 7] = [
    Project {
        spec: "node",
        lock: |name, says, sum| {
            let base = name.rsplit('/').next().unwrap();
            let at = match says {
                Public => format!(", \"resolved\": \"https://registry.npmjs.org/{name}/-/{base}-1.2.3.tgz\""),
                Other => format!(
                    ", \"resolved\": \"https://bob:hunter2@npm.corp.example/{name}/-/{base}-1.2.3.tgz\""
                ),
                Nothing => String::new(),
                Git => ", \"resolved\": \"git+ssh://git@github.com/a/b.git#1\"".into(),
            };
            let sum = with(", \"integrity\": \"sha512-{}\"", sum.base64(64));
            let text =
                format!("{{\"packages\": {{\"node_modules/{name}\": {{\"version\": \"1.2.3\"{at}{sum}}}}}}}");
            Some([("package-lock.json", text), UNUSED])
        },
        has_every_hash: true,
        names: ["left-pad", "@types/left", "@nobody/left", "@acme-inc/left"],
        known: NONE,
        own: ("package.json", "{\n  \"name\": \"@acme/shop\"\n}\n"),
        host: "registry.npmjs.org",
        settings: &[
            (".npmrc", "registry=https://registry.npmjs.org/\n", NONE),
            (".npmrc", "registry=https://bob:hunter2@npm.corp.example/\n", ALL),
            (".npmrc", "registry=${NPM_HOME}\n", ALL),
            (".npmrc", "@types:registry=https://npm.corp.example/\n", [false, true, false, false]),
            ("packages/a/.npmrc", "registry = http://registry.npmjs.org/\n", ALL),
            ("~/.npmrc", "registry=\"https://npm.corp.example/\"\n", ALL),
            ("$npm_config_registry", "https://bob:hunter2@npm.corp.example", ALL),
            ("$NPM_CONFIG_REGISTRY", "https://registry.npmjs.org", NONE),
            ("../.npmrc", "registry=https://npm.corp.example/\n", ALL),
            ("../../.npmrc", "@nobody:registry=https://npm.corp.example/\n", [false, false, true, false]),
            ("~/.npmrc", "//npm.corp.example/:_authToken=hunter2\n", NONE),
            ("~/.npmrc", "//registry.npmjs.org/:_authToken=hunter2\n", NONE),
            ("~/Library/Preferences/pnpm/rc", "registry=https://npm.corp.example/\n", ALL),
            (
                ".yarnrc.yml",
                "npmScopes:\n  corp:\n    npmRegistryServer: \"https://npm.corp.example\"\n",
                NONE,
            ),
            (
                "../.yarnrc.yml",
                "npmScopes:\n  nobody:\n    npmRegistryServer: \"https://npm.corp.example\"\n",
                [false, false, true, false],
            ),
            (
                "~/.yarnrc.yml",
                "npmScopes: # ours\r\n    corp:\r\n        npmAlwaysAuth: true\r\n\r\n    nobody: # and theirs\r\n        npmRegistryServer: \"https://npm.corp.example\" # inside\r\n",
                [false, false, true, false],
            ),
            (
                "packages/a/.yarnrc.yml",
                "npmScopes: { types: { npmRegistryServer: \"https://npm.corp.example\" } }\n",
                [false, true, false, false],
            ),
            ("pnpm-workspace.yaml", "registries:\n  default: https://npm.corp.example/\n", ALL),
        ],
    },
    Project {
        spec: "go",
        lock: |name, says, sum| {
            let more = match says {
                Public | Other => return None,
                Nothing => String::new(),
                Git => format!("replace {name} => ../left\n"),
            };
            let sum = with(&format!("{name} v1.2.3 h1:{{}}\n"), sum.base64(32));
            let text = format!("module go.acme.dev/shop\n\nrequire {name} v1.2.3\n{more}");
            Some([("go.mod", text), ("go.sum", format!("{name} v1.2.3/go.mod h1:aa=\n{sum}"))])
        },
        has_every_hash: true,
        names: ["golang.org/x", "github.com/spf13/cobra", "go.nobody.example/left", "github.com/acme/left"],
        known: [true, false, false, false],
        own: ("unused", ""),
        host: "proxy.golang.org",
        settings: &[
            ("$GOPROXY", "https://proxy.golang.org,direct", NONE),
            ("$GOPROXY", "https://bob:hunter2@goproxy.corp.example,https://proxy.golang.org", ALL),
            ("$GOPROXY", "direct", ALL),
            ("$GOPRIVATE", "*.corp.example,github.com/spf13", [false, true, false, false]),
            ("~/.config/go/env", "GOPRIVATE=github.com/s*/cobra\n", [false, true, false, false]),
            ("~/.config/go/env", "GOPROXY=https://goproxy.corp.example\n", ALL),
            (".github/workflows/test.yml", "env:\n  GOPRIVATE: golang.org/*\n", [true, false, false, false]),
            ("Makefile", "export GONOSUMDB := github.com/other\n", NONE),
            ("Makefile", "export GOPRIVATE := $(ORG)/*\n", ALL),
            (".gitlab-ci.yml", "variables:\n  GOPRIVATE: ${{ vars.PRIVATE }}\n", ALL),
            ("Dockerfile", "ENV GOPROXY=https://goproxy.corp.example,direct\n", ALL),
        ],
    },
    Project {
        spec: "rust",
        lock: |name, says, sum| {
            let source = match says {
                Public => "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
                Other => "source = \"registry+https://bob:hunter2@crates.corp.example/index\"\n",
                Git => "source = \"git+https://github.com/a/b#1\"\n",
                Nothing => return None,
            };
            let sum = with("checksum = \"{}\"\n", sum.hex(32));
            let text = format!("[[package]]\nname = \"{name}\"\nversion = \"1.2.3\"\n{source}{sum}");
            Some([("Cargo.lock", text), UNUSED])
        },
        has_every_hash: true,
        names: ["left", "left-pad", "z", "zz"],
        known: NONE,
        own: ("unused", ""),
        host: "static.crates.io",
        settings: &[
            (".cargo/config.toml", "[net]\noffline = true\n", NONE),
            (".cargo/config.toml", "[source.crates-io]\nreplace-with = \"corp\"\n", ALL),
            ("~/.cargo/config.toml", "source.crates-io.replace-with = \"corp\"\n", ALL),
            ("$CARGO_SOURCE_CRATES_IO_REPLACE_WITH", "corp", ALL),
        ],
    },
    Project {
        spec: "python",
        lock: |name, says, sum| {
            let source = match says {
                Public => "{ registry = \"https://pypi.org/simple\" }",
                Other => "{ registry = \"https://bob:hunter2@pypi.corp.example/simple\" }",
                Git => "{ git = \"https://github.com/a/b\" }",
                Nothing => return None,
            };
            let sum = with(", hash = \"sha256:{}\"", sum.hex(32));
            let file = format!("https://files.pythonhosted.org/packages/a/b/{name}-1.2.3-py3-none-any.whl");
            let text = format!(
                "revision = 3\n[[package]]\nname = \"{name}\"\nversion = \"1.2.3\"\nsource = {source}\nwheels = [{{ url = \"{file}\"{sum} }}]\n"
            );
            Some([("uv.lock", text), UNUSED])
        },
        has_every_hash: true,
        names: ["left", "leftpad", "z", "zz"],
        known: NONE,
        own: ("unused", ""),
        host: "files.pythonhosted.org",
        settings: &[
            ("$UV_INDEX_URL", "https://bob:hunter2@pypi.corp.example/simple", ALL),
            ("$PIP_INDEX_URL", "https://pypi.org/simple", NONE),
            ("~/.config/pip/pip.conf", "[global]\nindex-url = https://pypi.corp.example/simple\n", ALL),
            (
                "pyproject.toml",
                "[tool.uv]\ndev = true\nindex-url = \"https://pypi.corp.example/simple\"\n",
                ALL,
            ),
            (
                "pyproject.toml",
                "[[tool.uv.index]]\nname = \"corp\"\nurl = \"https://pypi.corp.example\"\ndefault = true\n",
                ALL,
            ),
            (
                "pyproject.toml",
                "[[tool.uv.index]]\nname = \"corp\"\nurl = \"https://pypi.corp.example\"\nexplicit = true\n",
                NONE,
            ),
        ],
    },
    Project {
        spec: "ruby",
        lock: |name, says, sum| {
            let (section, remote) = match says {
                Public => ("GEM", "https://rubygems.org/"),
                Other => ("GEM", "https://bob:hunter2@gems.corp.example/"),
                Git => ("GIT", "https://github.com/a/b"),
                Nothing => return None,
            };
            let sum = with(&format!("\nCHECKSUMS\n  {name} (1.2.3) sha256={{}}\n"), sum.hex(32));
            let text = format!("{section}\n  remote: {remote}\n  specs:\n    {name} (1.2.3)\n{sum}");
            Some([("Gemfile.lock", text), UNUSED])
        },
        has_every_hash: false,
        names: ["left", "left-pad", "z", "zz"],
        known: NONE,
        own: ("unused", ""),
        host: "rubygems.org",
        settings: &[
            (
                ".bundle/config",
                "---\nBUNDLE_MIRROR__HTTPS://RUBYGEMS__ORG/: \"https://bob:hunter2@gems.corp.example\"\n",
                ALL,
            ),
            ("~/.bundle/config", "---\nBUNDLE_PATH: \"vendor\"\n", NONE),
            ("$BUNDLE_MIRROR__ALL", "https://gems.corp.example", ALL),
        ],
    },
    Project {
        spec: "php",
        lock: |name, says, sum| {
            let from = match says {
                Public => ", \"notification-url\": \"https://packagist.org/downloads/\"",
                Other => ", \"notification-url\": \"https://bob:hunter2@repo.corp.example/downloads/\"",
                Git | Nothing => "",
            };
            let sum = with(", \"shasum\": \"{}\"", sum.hex(20));
            let dist = format!("https://api.github.com/repos/{name}-1.2.3/zipball/{}", "ab".repeat(20));
            let dist = format!("{{\"type\": \"zip\", \"url\": \"{dist}\"{sum}}}");
            let one = format!("{{\"name\": \"{name}\", \"version\": \"1.2.3\", \"dist\": {dist}{from}}}");
            (says != Nothing).then(|| [("composer.lock", format!("{{\"packages\": [{one}]}}")), UNUSED])
        },
        has_every_hash: false,
        names: ["symfony/console", "laravel/framework", "nobody/left", "acme-inc/left"],
        known: NONE,
        own: ("composer.json", "{\n  \"name\": \"acme/shop\"\n}\n"),
        host: "codeload.github.com",
        settings: &[
            // Another repository beside Packagist, which the lock file tells from it.
            (
                "packages/a/composer.json",
                "{\"repositories\": [{\"type\": \"composer\", \"url\": \"https://packages.drupal.org/8\"}]}",
                NONE,
            ),
            ("packages/a/composer.json", "{\"repositories\": {\"packagist.org\": false}}", ALL),
            (
                "~/.composer/config.json",
                "{\"repositories\": {\"packagist\": {\"type\": \"composer\", \"url\": \"https://bob:hunter2@corp.example\"}}}",
                ALL,
            ),
        ],
    },
    Project {
        spec: "elixir",
        lock: |name, says, sum| {
            let sum = with(", \"{}\"", sum.hex(32));
            let one = match says {
                Public => format!("{{:hex, :{name}, \"1.2.3\", \"aa\", [:mix], [], \"hexpm\"{sum}}}"),
                Other => format!("{{:hex, :{name}, \"1.2.3\", \"aa\", [:mix], [], \"hexpm:corp\"{sum}}}"),
                Git => "{:git, \"https://github.com/a/b.git\", \"1\", []}".to_string(),
                Nothing => return None,
            };
            Some([("mix.lock", format!("%{{\n  \"{name}\": {one},\n}}\n")), UNUSED])
        },
        has_every_hash: false,
        names: ["left", "left_pad", "z", "zz"],
        known: NONE,
        own: ("unused", ""),
        host: "repo.hex.pm",
        settings: &[("$HEX_MIRROR", "https://bob:hunter2@hex.corp.example", ALL)],
    },
];

/// How it stands with a name.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stands {
    Told,
    /// After a person's yes.
    Asked,
    Kept,
}
use Stands::*;

/// Where a setting is, and whether it can be read there. A variable is this app's, a new terminal's, or in a `.env` or an `.envrc`. A file
/// is itself, or a link to one that lies elsewhere.
#[derive(Debug, Clone, Copy)]
struct Put {
    setting: usize,
    place: u8,
}

impl Put {
    fn is_variable(&self, project: &Project) -> bool {
        project.settings[self.setting].0.starts_with('$')
    }

    /// Links are the checkout's own to forbid. A person's settings may be links.
    fn is_unread(&self, project: &Project) -> bool {
        let file = project.settings[self.setting].0;
        self.place == 0 && !file.starts_with(['$', '~']) && !file.starts_with("../")
    }
}

/// How the public registry stands to the name `ix`, by the table and by nothing else.
fn stands(project: &Project, ix: usize, says: Says, settings: &[Put], is_silent: bool) -> Stands {
    let has_owners = project.names[2].contains(['/', '@']);
    let read =
        || settings.iter().filter(|put| !put.is_unread(project)).map(|put| project.settings[put.setting]);
    let names_another = |text: &str| text.contains("corp.example") || text.contains('$');
    match says {
        Other | Git => Kept,
        _ if read().any(|(_, _, sends)| sends[ix]) => Kept,
        _ if is_silent || settings.iter().any(|put| put.is_unread(project)) => Asked,
        // It begins like the project's own.
        _ if has_owners && ix == 3 => Asked,
        Nothing if has_owners && ix > 0 && !project.known[ix] => Asked,
        Nothing if !project.known[ix] && read().any(|(_, text, _)| names_another(text)) => Asked,
        Public | Nothing => Told,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 2, ..oracle::config() })]

    #[test]
    fn a_name_that_may_be_private_is_told_to_nobody(
        project in 0..PROJECTS.len(), ix in 0..4usize,
        says in prop::sample::select(vec![Public, Public, Nothing, Nothing, Other, Git]),
        sum in prop::sample::select(vec![Sum::Good, Sum::Good, Sum::Good, Sum::Gone, Sum::Odd]),
        settings in prop::collection::vec((any::<prop::sample::Index>(), 0..5u8), 0..3), shell in 0..3u8,
    ) {
        let project = &PROJECTS[project];
        let name = project.names[ix];
        let Some(files) = (project.lock)(name, says, sum) else { return Ok(()) };
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("all/of/it");
        let mut ctx = ctx(&base);
        for (file, text) in files.into_iter().chain([(project.own.0, project.own.1.to_string())]) {
            put(ctx.root.join(file), text);
        }
        let mut chosen: Vec<Put> = Vec::new();
        for (ix, place) in &settings {
            let setting = ix.index(project.settings.len());
            // Of two for one file only the first is there.
            let name = |ix: usize| project.settings[ix].0;
            if chosen.iter().all(|was| !name(was.setting).eq_ignore_ascii_case(name(setting))) {
                chosen.push(Put { setting, place: *place });
            }
        }
        let mut terminal = ctx.env.clone();
        let (mut says_so, mut script) = (String::new(), String::new());
        for one in &chosen {
            let (file, says, _) = project.settings[one.setting];
            let file = match (file.strip_prefix('$'), file.strip_prefix("~/")) {
                (Some(name), _) => {
                    match one.place {
                        0 | 3 => _ = ctx.env.insert(name.into(), says.into()),
                        1 => _ = terminal.insert(name.into(), says.into()),
                        2 => says_so += &format!("# of mine\nexport {name}=\"{says}\"\n"),
                        _ => script += &format!("[ -n \"$CI\" ] || export A=1 {name}='{says}'; B=2 run\n"),
                    }
                    continue;
                }
                (_, Some(file)) => base.join("home").join(file),
                _ => ctx.root.join(file),
            };
            match one.place {
                0 => {
                    let away = base.join(format!("elsewhere/{}", one.setting));
                    put(away.clone(), says);
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    std::os::unix::fs::symlink(away, file).unwrap();
                }
                _ => put(file, says),
            }
        }
        if !says_so.is_empty() {
            put(ctx.root.join(".env"), says_so);
        }
        if !script.is_empty() {
            put(ctx.root.join(".envrc"), script);
        }
        let is_in_the_terminal = chosen.iter().any(|one| one.is_variable(project) && one.place == 1);
        ctx.shell = match shell {
            _ if is_in_the_terminal => Shell::Said(terminal),
            0 => Shell::NotAsked,
            1 => Shell::Silent,
            _ => Shell::Said(terminal),
        };
        let lock = in_lock(&ctx, &spec_of(project.spec), name, None).unwrap();
        let expected = stands(project, ix, says, &chosen, ctx.shell == Shell::Silent);
        // One that is not as its tool writes it is not fetched, whoever may be told of it.
        let is_whole = sum == Sum::Good || sum == Sum::Gone && !project.has_every_hash;
        let is = match (&lock.want, &lock.asks, &lock.not_asked) {
            (Some(_), None, None) => Told,
            (Some(_), Some(_), None) => Asked,
            (None, None, Some(_)) => Kept,
            odd => return Err(TestCaseError::fail(format!("{odd:?}"))),
        };
        prop_assert_eq!(is, if is_whole { expected } else { Kept }, "{:?}", &lock);
        prop_assert_eq!(&lock.package, name);
        // Before the shell was asked, no link tells what the lock file does not say.
        prop_assert_eq!(lock.may_be_told, expected == Told && (says == Public || ctx.shell != Shell::NotAsked));
        let said = [lock.not_asked.clone(), lock.question()].into_iter().flatten().collect::<String>();
        prop_assert!(!said.contains("hunter2") && !said.contains("bob") && !said.contains('\n'), "{said}");
        if let Some(want) = lock.want {
            let address = want.address.strip_prefix(&format!("https://{}/", project.host));
            let address = address.unwrap_or_default();
            prop_assert!(address.contains("1.2.3") && address.contains(name.rsplit('/').next().unwrap()), "{}", want.address);
            prop_assert_eq!(&want.hosts, &[project.host.to_string()]);
            prop_assert_eq!(want.hash.is_some(), sum == Sum::Good);
            prop_assert!(lock.version.unwrap().trim_start_matches('v') == "1.2.3");
            prop_assert!(lock.asks.is_none() || said.starts_with(project.host), "{said}");
        }
    }
}

/// What lies in an archive.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    File(&'static str, u8),
    /// To somewhere outside.
    Link(&'static str),
    Hard(&'static str),
    Folder(&'static str),
}

/// Files that a library may have, those of no interest, and the ways out.
const PLAIN: [&str; 6] = ["src/lib.rs", "src/a/b.rs", "src/a", "b.rs", "src/a.rs/c.rs", "./src/d.rs"];
const LEFT_OUT: [&str; 6] =
    ["README.md", ".hidden.rs", "src/.git/x.rs", "src/c:d.rs", "x.rs.exe", "src/new\nline.rs"];
const OUT: [&str; 6] = [
    "../../out.rs",
    "src/../../../out.rs",
    "/out.rs",
    "..\\out.rs",
    "src/a/../../../../out.rs",
    "C:\\out.rs",
];

fn an_item() -> impl Strategy<Value = Item> {
    prop_oneof![
        6 => (prop::sample::select(PLAIN.to_vec()), any::<u8>()).prop_map(|(p, b)| Item::File(p, b)),
        2 => (prop::sample::select(LEFT_OUT.to_vec()), any::<u8>()).prop_map(|(p, b)| Item::File(p, b)),
        1 => (prop::sample::select(OUT.to_vec()), any::<u8>()).prop_map(|(p, b)| Item::File(p, b)),
        1 => prop::sample::select(PLAIN.to_vec()).prop_map(Item::Link),
        1 => prop::sample::select(PLAIN.to_vec()).prop_map(Item::Hard),
        1 => prop::sample::select(PLAIN.to_vec()).prop_map(Item::Folder),
    ]
}

fn text_of(byte: u8) -> String {
    format!("fn f() {{ {byte} }}\n")
}

/// All of it is below `top`, and what leads out does so from there or from the root.
fn at(top: &str, path: &str) -> String {
    if path.starts_with(['/', '\\', 'C']) { path.to_string() } else { format!("{top}/{path}") }
}

fn tar_gz(top: &str, items: &[Item]) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    for item in items {
        let mut header = tar::Header::new_gnu();
        let (path, kind, text) = match item {
            Item::File(path, byte) => (path, tar::EntryType::Regular, text_of(*byte)),
            Item::Link(path) => (path, tar::EntryType::Symlink, String::new()),
            Item::Hard(path) => (path, tar::EntryType::Link, String::new()),
            Item::Folder(path) => (path, tar::EntryType::Directory, String::new()),
        };
        // By hand: the writer takes no path that leads out.
        let name = at(top, path);
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        if matches!(item, Item::Link(_) | Item::Hard(_)) {
            let to = b"../../../../../canary";
            header.as_old_mut().linkname[..to.len()].copy_from_slice(to);
        }
        header.set_entry_type(kind);
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, text.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

/// A zip with nothing packed, and Go's hash of it.
fn zip(top: &str, items: &[Item]) -> (Vec<u8>, [u8; 32]) {
    let (mut out, mut central, mut lines) = (Vec::new(), Vec::new(), BTreeMap::new());
    let mut count = 0u16;
    for item in items {
        // Outside, a link is a file whose mode says so, with the target as its text.
        let (path, text, mode) = match item {
            Item::File(path, byte) => (path.to_string(), text_of(*byte), 0o100_644u32),
            Item::Link(path) | Item::Hard(path) => (path.to_string(), "../../canary".into(), 0o120_777),
            Item::Folder(path) => (format!("{path}/"), String::new(), 0o040_755),
        };
        let (name, from) = (at(top, &path), out.len() as u32);
        let sizes = [0u32, text.len() as u32, text.len() as u32].map(u32::to_le_bytes).concat();
        out.extend([&0x0403_4b50u32.to_le_bytes()[..], &[20, 0, 0, 0, 0, 0, 0, 0, 0, 0], &sizes].concat());
        out.extend([(name.len() as u16).to_le_bytes(), [0, 0]].concat());
        out.extend([name.as_bytes(), text.as_bytes()].concat());
        central.extend(
            [&0x0201_4b50u32.to_le_bytes()[..], &[20, 3, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0], &sizes].concat(),
        );
        central.extend([&(name.len() as u16).to_le_bytes()[..], &[0; 8]].concat());
        central.extend([(mode << 16).to_le_bytes(), from.to_le_bytes()].concat());
        central.extend(name.as_bytes());
        if !name.ends_with('/') {
            let sum: String = Sha256::digest(&text).iter().map(|b| format!("{b:02x}")).collect();
            lines.insert(name, sum);
        }
        count += 1;
    }
    let end =
        [&0x0605_4b50u32.to_le_bytes()[..], &[0; 4], &count.to_le_bytes(), &count.to_le_bytes()].concat();
    let end = [
        end,
        (central.len() as u32).to_le_bytes().to_vec(),
        (out.len() as u32).to_le_bytes().to_vec(),
        vec![0, 0],
    ]
    .concat();
    let all: String = lines.iter().map(|(name, sum)| format!("{sum}  {name}\n")).collect();
    out.extend([central, end].concat());
    (out, Sha256::digest(all).into())
}

/// Every file below `at` but those of the shelf.
fn beside_the_shelf(at: &Path) -> BTreeMap<PathBuf, String> {
    let mut all = BTreeMap::new();
    let mut todo = vec![at.to_path_buf()];
    while let Some(folder) = todo.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let (path, kind) = (entry.path(), entry.file_type().unwrap());
            if path.ends_with("cache/libraries") {
                continue;
            }
            match kind.is_dir() {
                true => todo.push(path),
                false => _ = all.insert(path.clone(), std::fs::read_to_string(&path).unwrap_or_default()),
            }
        }
    }
    all
}

/// The files of a library's folder, or `None` where it is not there. A link in it is told as one.
fn kept(code: &Path) -> Option<BTreeMap<String, String>> {
    code.is_dir().then(|| {
        let links = |path: &Path| path.symlink_metadata().is_ok_and(|m| m.is_symlink());
        let all = beside_the_shelf(code).into_iter();
        all.map(|(path, text)| {
            let name = path.strip_prefix(code).unwrap().to_string_lossy().into_owned();
            (name, if links(&path) { "a link".to_string() } else { text })
        })
        .collect()
    })
}

/// What is kept of `items`: the first of each name, and nothing below a file. `None`: one of them leads out.
fn expected(items: &[Item]) -> Option<BTreeMap<String, String>> {
    let mut all: BTreeMap<String, String> = BTreeMap::new();
    for item in items {
        let Item::File(path, byte) = item else { continue };
        if OUT.contains(path) {
            return None;
        }
        let path = path.trim_start_matches("./");
        let is_in_the_way = |was: &String| {
            was == path || path.starts_with(&format!("{was}/")) || was.starts_with(&format!("{path}/"))
        };
        if LEFT_OUT.contains(&path) || !path.ends_with(".rs") || all.keys().any(is_in_the_way) {
            continue;
        }
        all.insert(path.to_string(), text_of(*byte));
    }
    Some(all)
}

/// The library `left` 1.2.3 of a project in Rust, whose archive has this hash.
fn a_crate(ctx: &Ctx, name: &str, bytes: &[u8]) -> Want {
    let sum: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    let text = format!(
        "[[package]]\nname = \"{name}\"\nversion = \"1.2.3\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{sum}\"\n"
    );
    put(ctx.root.join("Cargo.lock"), text);
    *in_lock(ctx, &spec_of("rust"), name, None).unwrap().want.unwrap()
}

/// The same of a project in Go. Its files end in `.rs` here too, so it keeps none but those of a spec that does.
fn a_module(ctx: &Ctx, sum: [u8; 32]) -> Want {
    put(ctx.root.join("go.mod"), "module own\n\nrequire github.com/a/left v1.2.3\n");
    let sum = base64::engine::general_purpose::STANDARD.encode(sum);
    put(ctx.root.join("go.sum"), format!("github.com/a/left v1.2.3 h1:{sum}\n"));
    let mut spec = spec_of("go");
    spec.file.extensions = vec!["rs".into()];
    *in_lock(ctx, &spec, "github.com/a/left", None).unwrap().want.unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 2, ..oracle::config() })]

    #[test]
    fn an_archive_writes_in_its_own_folder_or_nowhere(
        items in prop::collection::vec(an_item(), 0..7), is_go in any::<bool>(), harm in 0..6u8, spot in any::<prop::sample::Index>(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        put(dir.path().join("canary/lib.rs"), "alive");
        // A zip's path is taken as it stands.
        let items: Vec<Item> = items.into_iter().filter(|i| !is_go || !matches!(i, Item::File(p, _) if p.starts_with("./"))).collect();
        let (mut bytes, want) = match is_go {
            true => {
                let (bytes, sum) = zip("github.com/a/left@v1.2.3", &items);
                (bytes, a_module(&ctx, sum))
            }
            false => {
                let bytes = tar_gz("left-1.2.3", &items);
                let want = a_crate(&ctx, "left", &bytes);
                (bytes, want)
            }
        };
        let whole = bytes.clone();
        match harm {
            0 => { let at = spot.index(bytes.len()); bytes[at] ^= 1; }
            1 => bytes.truncate(spot.index(bytes.len())),
            _ => {}
        }
        let was = beside_the_shelf(dir.path());
        let shelf = Shelf::of(&ctx);
        let done = shelf.fetch(&want, &|_, _, _| Ok(bytes.clone()));
        prop_assert_eq!(beside_the_shelf(dir.path()), was, "something lies outside");
        let is = kept(&shelf.code(&want));
        prop_assert_eq!(done.is_ok(), is.is_some());
        let all = expected(&items);
        if whole == bytes {
            // Go's own hash takes no line break in a name, and two of one name are no module.
            let is_odd = is_go && done.is_err();
            prop_assert!(is == all || is_odd && is.is_none(), "{:?}\n{is:?}\n{all:?}", done.err());
            let names: Vec<String> = items.iter().filter_map(|i| match i { Item::File(p, _) | Item::Link(p) | Item::Hard(p) => Some(p.to_string()), Item::Folder(_) => None }).collect();
            let is_twice = names.iter().enumerate().any(|(ix, n)| names[..ix].contains(n));
            let is_broken = names.iter().any(|n| n.contains('\n'));
            prop_assert!(!is_odd || all.is_none() || is_twice || is_broken, "{:?}", items);
        } else if !is_go {
            prop_assert!(is.is_none(), "it is not what the lock file says");
        } else if let Some(is) = is {
            // Go's hash is of the files and not of what lies between them.
            prop_assert_eq!(Some(is), all);
        }
        // Whatever it left, the next one starts anew.
        let left = std::fs::read_dir(ctx.cache.join("libraries").join(if is_go { "go" } else { "rust" })).unwrap();
        let left: Vec<String> = left.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(".part-")).collect();
        prop_assert!(left.is_empty(), "{left:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: oracle::config().cases / 8, ..oracle::config() })]

    #[test]
    fn the_longest_unread_go_first(
        sizes in prop::collection::vec((1..40u64, 0..5u64), 1..8), most in 0..120u64,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        let shelf = Shelf::of(&ctx).with_limits(most * 10, Duration::from_secs(60));
        let mut all: Vec<(u64, u64, PathBuf)> = Vec::new();
        for (ix, (size, age)) in sizes.iter().enumerate() {
            // No two of one age, and those of the first group are all read within the minute.
            let age = (age * 100 + ix as u64) * 7;
            let text = "x".repeat(*size as usize * 10);
            let bytes = tar_gz_of("left-1.2.3/lib.rs", &text);
            let want = a_crate(&ctx, &format!("left{ix}"), &bytes);
            let roomy = Shelf::of(&ctx);
            roomy.fetch(&want, &|_, _, _| Ok(bytes.clone())).unwrap();
            let used = roomy.code(&want).with_file_name("used");
            let at = SystemTime::now() - Duration::from_secs(age);
            std::fs::File::options().write(true).open(used).unwrap().set_modified(at).unwrap();
            all.push((age, size * 10, roomy.code(&want)));
        }
        shelf.tidy();
        // The oldest go until the rest fits, and none that was read within the minute.
        all.sort_by_key(|(age, ..)| std::cmp::Reverse(*age));
        let mut left: u64 = all.iter().map(|(_, size, _)| size).sum();
        for (age, size, code) in &all {
            let goes = left > most * 10 && *age >= 60;
            prop_assert_eq!(code.is_dir(), !goes, "{} {} of {}", age, size, left);
            if goes {
                left -= size;
            }
        }
    }
}

#[test]
fn of_several_at_once_one_fetches_it_for_all() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ctx(dir.path());
    let bytes = tar_gz("left-1.2.3", &[Item::File("src/lib.rs", 1)]);
    let want = a_crate(&ctx, "left", &bytes);
    let asked = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..8 {
            murdock_core::work::spawn_scoped(s, "fetches", || {
                let get = |_: &str, _: &[String], _: u64| {
                    asked.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(30));
                    Ok(bytes.clone())
                };
                let shelf = Shelf::of(&ctx);
                shelf.fetch(&want, &get).unwrap();
                assert_eq!(kept(&shelf.code(&want)).unwrap().len(), 1);
            });
        }
    });
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn the_check_sees_a_file_outside() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path().join("cache/libraries/rust/left/code/lib.rs"), "in it");
    let was = beside_the_shelf(dir.path());
    assert!(was.is_empty());
    put(dir.path().join("out.rs"), "out");
    assert_ne!(beside_the_shelf(dir.path()), was);
    assert_eq!(expected(&[Item::File("../../out.rs", 1)]), None);
}
