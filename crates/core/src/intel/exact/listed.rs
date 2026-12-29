//! The languages' own tools that a person may have already. Which they are, for which language and how each is started
//! is `listed.toml`, made of a public list by `scripts/packs-lists.py --tools`: nobody here picked one or tried them all.
//! Such a tool goes before the one of this app, as it came with the person's toolchain and fits what they build with.
//!
//! It is taken from the folders of `PATH` alone, and never from a checkout or an editor's folder, links followed.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

use super::setup::{self, Env, checkouts};
use super::tool::{Server, never_installs, servers};

/// Its first word on how it reads a project may take minutes, but not to say that it started.
const SLOWEST: u64 = 600;
/// What nobody measured gets no more than the largest of ours needs for a middling project.
const MOST_MEMORY_MB: u64 = 4096;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    languages: BTreeMap<String, Language>,
    tools: BTreeMap<String, Tool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Language {
    /// The protocol's name for it.
    called: String,
    /// The first that is there is asked.
    tools: Vec<String>,
    /// A folder with one of these is a project of its own: names, or `*.ending`.
    #[serde(default)]
    roots: Vec<String>,
    #[serde(default)]
    also: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tool {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    settings: Option<String>,
    #[serde(default)]
    settles_secs: Option<u64>,
}

fn all() -> &'static File {
    static ALL: OnceLock<File> = OnceLock::new();
    ALL.get_or_init(|| {
        toml::from_str(include_str!("listed.toml")).unwrap_or_else(|e| {
            tracing::error!(target: "murdock::intel", "listed.toml: {e:#}");
            File { languages: BTreeMap::new(), tools: BTreeMap::new() }
        })
    })
}

/// Every tool of the list that reads the language, the one to ask first being first. That one is there is not said.
pub fn of(language: &str) -> Vec<Server> {
    let Some(its) = all().languages.get(language) else { return Vec::new() };
    its.tools.iter().filter_map(|name| Some(server(language, name, all().tools.get(name)?))).collect()
}

/// Every tool of the list, for what they left on this computer.
pub(super) fn every() -> Vec<Server> {
    all().tools.iter().map(|(name, tool)| server("", name, tool)).collect()
}

/// What a person calls the language.
pub(super) fn title(language: &str) -> String {
    let ours = servers().iter().find(|ours| ours.languages.contains_key(language));
    ours.map_or_else(|| crate::intel::ready::written(language), |ours| ours.title.clone())
}

/// One that runs reads all its languages, so but for its title it is the same for each.
fn server(language: &str, name: &str, tool: &Tool) -> Server {
    let mut server = match servers().iter().find_map(|ours| Some((ours, ours.own.get(name)?))) {
        // What keeps ours from writing in the project keeps theirs from it too.
        Some((ours, own)) => {
            let ours = ours.clone();
            let (args, init, settings) = match own.other {
                true => (tool.args.clone(), tool.settings.clone(), tool.settings.clone()),
                false => (ours.args, ours.init, ours.settings),
            };
            Server {
                fetch: BTreeMap::new(),
                parts: Vec::new(),
                build: None,
                leaves: Vec::new(),
                program: tool.program.clone(),
                args: own.args.clone().unwrap_or(args),
                init: own.init.clone().or(init),
                settings: own.settings.clone().or(settings),
                measured: ours.measured && !own.other,
                most_memory_mb: ours.most_memory_mb.max(MOST_MEMORY_MB),
                slowest_secs: Some(ours.slowest_secs.unwrap_or(SLOWEST)),
                ..ours
            }
        }
        None => Server {
            args: tool.args.clone(),
            init: tool.settings.clone(),
            settings: tool.settings.clone(),
            most_memory_mb: MOST_MEMORY_MB,
            slowest_secs: Some(SLOWEST),
            ..Server::nothing(&tool.program)
        },
    };
    let ours_of = |language: &str| servers().iter().find_map(|ours| ours.languages.get(language));
    for (language, its) in all().languages.iter().filter(|(_, its)| its.tools.iter().any(|tool| tool == name))
    {
        let called = ours_of(language).unwrap_or(&its.called);
        server.languages.entry(language.clone()).or_insert_with(|| called.clone());
        for (ending, called) in &its.also {
            server.also.entry(ending.clone()).or_insert_with(|| called.clone());
        }
    }
    server.name = format!("listed-{name}");
    server.title = title(language);
    server.version = "theirs".into();
    server.as_person = true;
    server.listed = true;
    server.settles_secs = tool.settles_secs;
    never_installs(&mut server);
    server
}

/// Where programs of the person's may be.
pub struct Programs {
    path: Vec<PathBuf>,
    root: PathBuf,
    /// Read off the disk once a program is found, as most are not there.
    checkouts: OnceLock<Vec<PathBuf>>,
    #[cfg(test)]
    looked: std::sync::Mutex<std::collections::BTreeSet<PathBuf>>,
}

impl Programs {
    /// As this app knows them without asking anybody, for the project at `root`.
    pub fn known(root: &Path) -> Programs {
        Programs::of(&crate::login_path::known(), root)
    }

    /// The same, those of `env` first.
    pub(super) fn with(env: &Env, root: &Path) -> Programs {
        let mut all = Programs::known(root);
        let theirs = env.get(std::ffi::OsStr::new("PATH")).map(std::env::split_paths);
        all.path = theirs.into_iter().flatten().chain(all.path).collect();
        all
    }

    pub(in crate::intel) fn of(path: &std::ffi::OsStr, root: &Path) -> Programs {
        Programs {
            path: std::env::split_paths(path).collect(),
            root: root.into(),
            checkouts: OnceLock::new(),
            #[cfg(test)]
            looked: Default::default(),
        }
    }

    /// Where the program `name` is. **Nothing is opened or started**: it is only looked whether there is such a file.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        let folders = self.path.iter().filter(|folder| folder.is_absolute());
        folders.map(|folder| folder.join(name)).find(|at| {
            #[cfg(test)]
            self.looked.lock().unwrap().insert(at.clone());
            setup::can_run(at)
                && !is_an_editors(at)
                && at.canonicalize().is_ok_and(|to| !is_an_editors(&to))
                && !setup::is_in(at, self.checkouts.get_or_init(|| checkouts(&self.root)))
        })
    }

    /// What the tool needs of the person's own and is not there, as it is told.
    pub(super) fn misses(&self, server: &Server) -> Option<String> {
        let needs = server.needs.as_ref()?;
        self.find(&needs.program).is_none().then(|| setup::not_here(&needs.title))
    }

    /// The tools of the list for `language` that are there, the one to ask first being first. Nothing is started for that.
    pub fn there(&self, language: &str) -> Vec<Server> {
        let mut all = of(language);
        all.retain(|server| self.find(&server.program).is_some());
        all
    }
}

/// What editors fetch for themselves is no tool the person chose, and goes or changes with the editor. Their folders in the
/// home, those they have where programs keep their data, and the ones they are.
fn is_an_editors(at: &Path) -> bool {
    const HOME: [&str; 9] = [
        ".vscode",
        ".vscode-server",
        ".vscode-insiders",
        ".vscode-oss",
        ".cursor",
        ".cursor-server",
        ".windsurf",
        ".windsurf-server",
        ".zed_server",
    ];
    const DATA: [&str; 7] = [".config", "share", "state", ".cache", "Application Support", "Caches", ".var"];
    const EDITORS: [&str; 12] = [
        "zed",
        "nvim",
        "helix",
        "code",
        "code - insiders",
        "code - oss",
        "vscodium",
        "cursor",
        "windsurf",
        "jetbrains",
        "sublime text",
        "visual studio code",
    ];
    let names: Vec<String> = at
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let is_editor = |name: &str| EDITORS.contains(&name.to_lowercase().as_str());
    names.iter().any(|name| HOME.contains(&name.as_str()) || name.strip_suffix(".app").is_some_and(is_editor))
        || names.windows(2).any(|two| DATA.contains(&two[0].as_str()) && is_editor(&two[1]))
}

/// The folder a tool is started in for a file at `path` of the checkout at `root`: the outermost one above the file with
/// something that says a project of the language is there, since those further in are parts of it. None: the checkout.
pub(super) fn folder_for(language: &str, root: &Path, path: &str) -> PathBuf {
    let roots = all().languages.get(language).map(|its| its.roots.as_slice()).unwrap_or_default();
    let mut folders: Vec<&Path> = Path::new(path).ancestors().skip(1).collect();
    folders.reverse();
    let is_one = |folder: &&Path| roots.iter().any(|name| has(&root.join(folder), name));
    folders
        .into_iter()
        .find(is_one)
        .filter(|at| !at.as_os_str().is_empty())
        .map_or(root.into(), |at| root.join(at))
}

fn has(folder: &Path, name: &str) -> bool {
    match name.strip_prefix('*') {
        Some(ending) => std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(ending)),
        None => folder.join(name).exists(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every place that is looked at is a folder of `PATH` with a name on the list for the language in it, or a toolchain.
    #[test]
    fn only_the_names_for_that_language_are_looked_for() {
        let toolchains = ["go", "cargo", "java", "dotnet"];
        for (language, its) in &all().languages {
            let programs = Programs::of("/no/such/a:bin::/no/such/b".as_ref(), Path::new("/no/such/project"));
            let ours = servers().iter().filter(|ours| ours.languages.contains_key(language)).cloned();
            assert!(programs.there(language).is_empty());
            of(language).iter().chain(&ours.collect::<Vec<_>>()).for_each(|tool| drop(programs.misses(tool)));
            let names: Vec<&str> = its.tools.iter().map(|tool| all().tools[tool].program.as_str()).collect();
            let looks = programs.looked.into_inner().unwrap();
            assert!(
                names.iter().all(|name| looks.contains(&Path::new("/no/such/b").join(name))),
                "{language}"
            );
            for at in looks {
                let (folder, name) = (at.parent().unwrap(), at.file_name().unwrap().to_str().unwrap());
                assert!([Path::new("/no/such/a"), Path::new("/no/such/b")].contains(&folder), "{at:?}");
                assert!(names.contains(&name) || toolchains.contains(&name), "{language}: {at:?}");
            }
        }
    }

    #[test]
    fn every_row_can_be_used() {
        let file = all();
        assert!(file.languages.len() > 100, "{}", file.languages.len());
        for (language, its) in &file.languages {
            let all = of(language);
            assert_eq!(all.len(), its.tools.len(), "{language}: a tool with no row");
            for tool in all {
                let is_name = !tool.program.contains(['/', '\\']) && !tool.program.is_empty();
                assert!(is_name && tool.listed && tool.as_person && tool.fetch.is_empty(), "{tool:?}");
                assert_eq!(tool.env["GOTOOLCHAIN"], "local", "it installs no version");
                for said in [&tool.init, &tool.settings].into_iter().flatten() {
                    serde_json::from_str::<serde_json::Value>(said).unwrap();
                }
            }
        }
        // Ours is told not to write `Cargo.lock`, and so is theirs.
        assert!(of("rust")[0].init.as_ref().unwrap().contains("--locked"));
        assert!(of("go")[0].needs.is_some());
        let java = &of("java")[0];
        assert!(
            java.args.iter().any(|arg| arg.ends_with("generatesMetadataFilesAtProjectRoot=false")),
            "{java:?}"
        );
        assert!(java.reads.is_some() && java.from_disk);
        assert!(of("csharp")[0].files.contains_key("elsewhere.props"));
        let types = &of("typescript")[0];
        assert!(
            types.init.as_ref().unwrap().contains("disableAutomaticTypingAcquisition") && !types.measured
        );
        for ours in servers() {
            for name in ours.own.keys() {
                assert!(file.tools.contains_key(name), "{name} is on no list");
            }
        }
        // Whichever language is asked about first starts it for all.
        for (one, other) in [("gomod", "go"), ("c", "cpp"), ("tsx", "javascript")] {
            let [one, other] =
                [one, other].map(|of_it| Server { title: String::new(), ..of(of_it).remove(0) });
            assert_eq!(format!("{one:?}"), format!("{other:?}"));
        }
        let clangd = &of("c")[0];
        assert!(clangd.languages.contains_key("cpp"), "one that runs reads both: {:?}", clangd.languages);
    }

    #[test]
    fn an_editors_folder_is_told_from_a_persons() {
        let theirs = [
            "/home/me/.local/bin/gopls",
            "/home/me/code/bin/gopls",
            "/Users/me/Code/bin/gopls",
            "/usr/share/dotnet/x",
            "/Applications/Xcode.app/Contents/Developer/usr/bin/sourcekit-lsp",
            "/opt/homebrew/bin/zls",
            "/home/me/zed/bin/x",
        ];
        let editors = [
            "/home/me/.local/share/zed/languages/gopls/gopls",
            "/home/me/.vscode/extensions/x/bin/ty",
            "/home/me/.local/share/nvim/mason/bin/gopls",
            "/Users/me/Library/Application Support/Zed/languages/x",
            "/Users/me/Library/Application Support/Code/User/x",
            "/home/me/.vscode-server/bin/remote-cli/x",
            "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/x",
        ];
        assert_eq!(theirs.map(|at| is_an_editors(Path::new(at))), [false; 7]);
        assert_eq!(editors.map(|at| is_an_editors(Path::new(at))), [true; 7]);
    }

    #[test]
    fn a_tool_starts_where_its_project_does() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for file in
            ["back/svc/Cargo.toml", "java/pom.xml", "java/one/pom.xml", "net/x/App.csproj", "web/a.py"]
        {
            std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            std::fs::write(root.join(file), "").unwrap();
        }
        let at = |language: &str, path: &str| {
            folder_for(language, root, path).strip_prefix(root).unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(at("rust", "back/svc/src/main.rs"), "back/svc");
        assert_eq!(at("java", "java/one/src/A.java"), "java", "a module is a part of the whole");
        assert_eq!(at("csharp", "net/x/deep/A.cs"), "net/x");
        assert_eq!(at("python", "web/a.py"), "", "nothing says where");
        assert_eq!(at("bash", "back/svc/x.sh"), "", "its tools need no such file");
    }
}
