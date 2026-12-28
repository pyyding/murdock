//! A language of the fetched list, from nothing to a coloured file and a click. One made up here, of parsers this
//! repository holds, in a home of its own: these are one test, since a process has one home.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use murdock_core::git::Git;
use murdock_core::intel::click::{Click, Patience, Pressed};
use murdock_core::intel::index::Index;
use murdock_core::intel::listed::{self, Latest};
use murdock_core::intel::ready::{self, At, Net, Pace, Picked, Shelf, State, Told, Wanted};
use murdock_core::intel::{Lang, lang, pack, pack_source as source, peek};
use sha2::{Digest as _, Sha256};

const SEED: &str = "0101010101010101010101010101010101010101010101010101010101010101";

fn packs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

/// The site: a list of one template language, which is read by Go's parser and has Python and XML inside.
struct Site {
    list: Vec<u8>,
    asked: Mutex<Vec<String>>,
}

impl Site {
    fn new() -> Site {
        let go = std::fs::read(packs().join("go/parser.wasm")).unwrap();
        let sha: String = Sha256::digest(&go).iter().map(|b| format!("{b:02x}")).collect();
        let manifest = format!(
            "format = 1\nname = \"page\"\nversion = \"1\"\ngrammar = \"go\"\nparser_sha256 = \"{sha}\"\n\
             extensions = [\"page.html\"]\nindexed = true\n[conventions]\nfamily = \"python\"\n"
        );
        let colours = std::fs::read_to_string(packs().join("go/highlights.scm")).unwrap();
        let list = serde_json::json!({ "format": 1, "languages": [{
            "title": "A page", "release": 1, "inside": ["python", "xml"],
            "pack": { "pack.toml": manifest, "highlights.scm": colours },
        }] });
        Site { list: serde_json::to_vec(&list).unwrap(), asked: Mutex::default() }
    }

    fn asked(&self) -> Vec<String> {
        let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
        asked.sort();
        asked
    }
}

impl Net for Site {
    fn get(&self, url: &str) -> Result<Option<Vec<u8>>> {
        self.asked.lock().unwrap().push(url.to_string());
        let parser = |name: &str| Some(std::fs::read(packs().join(name).join("parser.wasm")).unwrap());
        Ok(match url.rsplit('/').next().unwrap() {
            "latest.toml" => Some(toml::to_string(&Latest::sign(1, &self.list, SEED)?)?.into_bytes()),
            "languages.json" => Some(self.list.clone()),
            "tree-sitter-page.wasm" => parser("go"),
            "tree-sitter-python.wasm" => parser("python"),
            "tree-sitter-xml.wasm" => parser("xml"),
            _ => None,
        })
    }

    fn reaches(&self) -> bool {
        true
    }

    fn files(&self, _: &str, _: &Path) -> Result<Vec<String>> {
        unreachable!("there is only a clone")
    }
}

fn clone(at: &Path) {
    let files = [
        (
            "views/order.page.html",
            "package p\n\nfunc view() { order_total(1) }\n\nfunc again() { order_total(2) }\n",
        ),
        ("app/secret_helpers.py", "class Helper:\n    def order_total(self, order):\n        return order\n"),
    ];
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git").arg("-C").arg(at).args(args).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    git(&["init", "-q"]);
    for (path, text) in files {
        std::fs::create_dir_all(at.join(path).parent().unwrap()).unwrap();
        std::fs::write(at.join(path), text).unwrap();
    }
    git(&["add", "-A"]);
}

#[test]
fn a_language_of_the_list_reads_its_files() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test of this process, which has read none of them and started no thread.
    unsafe {
        std::env::set_var("HOME", home.path());
        std::env::set_var(pack::BY_DOWNLOAD, "1");
        let public = "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c";
        std::env::set_var(listed::SITE_ENV, format!("somebody/languages {public}"));
    }
    let project = tempfile::tempdir().unwrap();
    clone(project.path());
    let path = "views/order.page.html";
    let shelf = Shelf::here().unwrap().with_tools(Vec::new());
    let site = Site::new();
    let mut wanted = Wanted {
        repositories: vec![Picked { name: "acme/shop".into(), at: At::Clone(project.path().into()) }],
        ..Wanted::default()
    };
    let told = Mutex::new(Vec::new());
    let catch_up = |wanted: &Wanted| {
        ready::catch_up(wanted, &shelf, &site, Pace::WhenDue, &|t| told.lock().unwrap().push(t));
        site.asked()
    };

    assert!(catch_up(&wanted).is_empty(), "nothing is asked for where nothing is fetched by itself");
    assert_eq!(Lang::of_path(path).unwrap().name(), "html", "what reads it without the list");

    wanted.auto = true;
    let of = |rest: &str| format!("https://github.com/somebody/languages/releases/download/packs-1/{rest}");
    let own = |name: &str| {
        let e = source::known(name).unwrap();
        format!("https://github.com/{}/releases/download/{}/{}", e.repo, e.release, e.wasm)
    };
    let mut right = vec![
        "https://raw.githubusercontent.com/somebody/languages/main/packs/lists/latest.toml".to_string(),
        of("languages.json"),
        of("tree-sitter-page.wasm"),
        own("python"),
        own("xml"), // No file of the project is in it.
    ];
    right.sort();
    assert_eq!(catch_up(&wanted), right, "the list and the parsers, and nothing about who asks");
    assert!(told.lock().unwrap().iter().any(|t| matches!(t, Told::Listed)));
    lang::reload();
    assert_eq!(Lang::of_path(path).unwrap().name(), "page", "the closer claim");
    let stands = ready::read(&wanted, &shelf);
    assert_eq!(stands.of("page").map(|l| &l.state), Some(&State::Here));
    assert_eq!(ready::written("page"), "A page");

    // One of that name from its makers goes on by their releases, and the list has one version only.
    let installed = |version: &str| {
        [("page".to_string(), version.to_string(), Some("https://github.com/x/y".to_string()))]
    };
    source::updates(&installed("0.3.0"), &|url| site.get(url));
    assert!(site.asked().iter().any(|url| url.contains("/x/y/")));
    assert!(source::updates(&installed("1"), &|url| site.get(url)).is_empty() && site.asked().is_empty());
    let older = source::Ask { what: "page".into(), rev: Some("0".into()), ..Default::default() };
    let said = source::fetch(&older, &|url| site.get(url)).err().unwrap().to_string();
    assert!(said.contains("at version 1") && site.asked().is_empty(), "{said}");

    assert!(catch_up(&wanted).is_empty(), "asked once a day");
    for file in std::fs::read_dir(pack::installed_dir().unwrap()).unwrap().flatten() {
        if file.file_name().to_string_lossy().starts_with("list-") {
            std::fs::remove_file(file.path()).unwrap();
        }
    }
    listed::reload();
    assert_eq!(catch_up(&wanted).len(), 2, "and at once where it was lost");

    // What a person took away is not fetched again until they add it.
    let dir = pack::installed_dir().unwrap();
    pack::remove("page@1", &dir).unwrap();
    lang::reload();
    assert!(catch_up(&wanted).is_empty());
    let state = ready::read(&wanted, &shelf).of("page").unwrap().state.clone();
    assert!(matches!(&state, State::KeptOut { why } if why.contains("packs add page")), "{state:?}");
    let ask = source::Ask { what: "page".into(), ..Default::default() };
    pack::install(&source::fetch(&ask, &|url| site.get(url)).unwrap().pack, &dir).unwrap();
    lang::reload();
    assert_eq!(site.asked(), [of("tree-sitter-page.wasm")]);
    assert_eq!(Lang::of_path(path).unwrap().name(), "page");

    // A name in the page is one of the language inside it, before the page's own lines.
    let git = Git::open(project.path()).unwrap();
    let index = Index::build(&git).unwrap();
    let pressed = Pressed::named("order_total", Some(path)).at(&git, 3, None);
    let patience = Patience { with: Default::default(), without: Default::default() };
    let found = Click::asking(|_| None, git, pressed, patience).whole(&index).found;
    assert_eq!((found[0].path.as_str(), found[0].line), ("app/secret_helpers.py", 2), "{found:#?}");

    // A click in a file whose language did not come yet says so.
    std::fs::write(project.path().join("a.yaml"), "name: nowhere\n").unwrap();
    let git = Git::open(project.path()).unwrap();
    let index = Index::build(&git).unwrap();
    let nothing = peek::peek(&git, &index, "nowhere", Some("a.yaml"), None, None, 8).nothing.unwrap();
    assert!(nothing.contains("does not have YAML yet"), "{nothing}");
}
