use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use murdock_core::config::Ui;

pub struct Editor {
    pub id: &'static str,
    pub name: &'static str,
    pub command: &'static str,
}

/// `{column}` counts from 1. `{column0}` counts from 0, as JetBrains' launcher does, though its line is from 1.
pub static EDITORS: &[Editor] = &[
    Editor { id: "zed", name: "Zed", command: "zed {path}:{line}:{column}" },
    Editor { id: "cursor", name: "Cursor", command: "cursor --goto {path}:{line}:{column}" },
    Editor { id: "vscode", name: "VS Code", command: "code --goto {path}:{line}:{column}" },
    Editor { id: "intellij", name: "IntelliJ IDEA", command: "idea --line {line} --column {column0} {path}" },
    Editor { id: "webstorm", name: "WebStorm", command: "webstorm --line {line} --column {column0} {path}" },
    Editor { id: "custom", name: "Custom command", command: "" },
];

static PICKED: AtomicUsize = AtomicUsize::new(0);
static CUSTOM: Mutex<String> = Mutex::new(String::new());

pub fn pick(id: &str) {
    if let Some(ix) = EDITORS.iter().position(|e| e.id == id) {
        PICKED.store(ix, Ordering::Relaxed);
    } else {
        tracing::warn!(target: "murdock::ui", "unknown editor {id:?}, keeping {}", picked().id);
    }
}

pub fn picked() -> &'static Editor {
    &EDITORS[PICKED.load(Ordering::Relaxed).min(EDITORS.len() - 1)]
}

pub fn custom() -> String {
    CUSTOM.lock().expect("editor command").clone()
}

pub fn set_custom(command: &str) {
    *CUSTOM.lock().expect("editor command") = command.trim().to_string();
}

pub fn load(ui: &Ui) {
    if let Some(command) = &ui.editor_command {
        set_custom(command);
    }
    if let Some(id) = &ui.editor {
        pick(id);
    }
}

/// What a command says of the column, left out where none is known.
const COLUMN: [&str; 3] = [":{column}", "--column {column} ", "--column {column0} "];

fn without(template: String, words: &[&str]) -> String {
    words.iter().fold(template, |t, word| t.replace(word, ""))
}

pub fn command(path: &Path, line: Option<u32>, column: Option<u32>) -> Result<String> {
    let mut template = template()?;
    if column.is_none() {
        template = without(template, &COLUMN);
    }
    Ok(template
        .replace("{line}", &line.unwrap_or(1).to_string())
        .replace("{column}", &column.unwrap_or(1).to_string())
        .replace("{column0}", &column.unwrap_or(1).saturating_sub(1).to_string())
        .replace("{path}", &murdock_core::text::shell_word(&path.display().to_string())))
}

pub fn folder_command(dir: &Path) -> Result<String> {
    let bare = without(template()?, &COLUMN);
    let bare = without(bare, &["--goto ", "--line {line} ", ":{line}"]);
    if bare.contains("{line}") {
        bail!("the command for {} cannot open a folder: it needs a {{line}}", picked().name);
    }
    Ok(bare.replace("{path}", &murdock_core::text::shell_word(&dir.display().to_string())))
}

fn template() -> Result<String> {
    let editor = picked();
    let template = match editor.command {
        "" => custom(),
        fixed => fixed.to_string(),
    };
    if template.is_empty() {
        bail!("no command for {}: write one in Settings › Open files in", editor.name);
    }
    if !template.contains("{path}") {
        bail!("the command for {} has no {{path}} placeholder", editor.name);
    }
    Ok(template)
}

pub fn open(path: &Path, line: Option<u32>, column: Option<u32>) -> Result<()> {
    run(command(path, line, column)?)
}

pub fn open_folder(dir: &Path) -> Result<()> {
    run(folder_command(dir)?)
}

fn run(command: String) -> Result<()> {
    let editor = picked();
    let path_env = search_path();
    let program = program_of(&command);
    if !runnable(program, &path_env) {
        bail!("`{program}` is not on the PATH; install {}'s command line tool", editor.name);
    }
    tracing::debug!(target: "murdock::ui", %command, "open in editor");
    std::process::Command::new("sh")
        .arg("-c")
        .arg(&command)
        .env("PATH", &path_env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}

pub fn search_path() -> String {
    murdock_core::login_path::path().to_string_lossy().into_owned()
}

pub fn program_of(command: &str) -> &str {
    command.split_whitespace().next().unwrap_or("").trim_matches(['\'', '"'])
}

/// Whether an editor from another computer opens here too.
pub fn is_here(id: &str, command: Option<&str>) -> bool {
    let command = match id {
        "custom" => command,
        id => EDITORS.iter().find(|e| e.id == id).map(|e| e.command),
    };
    let program = program_of(command.unwrap_or_default());
    match program.contains('/') {
        true => murdock_core::config::expand_home(Path::new(program)).is_file(),
        false => !program.is_empty() && runnable(program, &search_path()),
    }
}

pub fn runnable(program: &str, path_env: &str) -> bool {
    if program.is_empty() || program.contains('/') {
        return true;
    }
    std::env::split_paths(path_env).any(|dir| dir.join(program).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picking_an_editor_and_building_its_command() {
        pick("vscode");
        assert_eq!(picked().id, "vscode");
        pick("nonsense");
        assert_eq!(picked().id, "vscode");
        pick("zed");
        let cmd = command(Path::new("/src/a b/main.rs"), Some(42), None).unwrap();
        assert_eq!(cmd, "zed '/src/a b/main.rs':42");
        assert_eq!(command(Path::new("/{line}.rs"), Some(42), Some(7)).unwrap(), "zed '/{line}.rs':42:7");
        assert_eq!(command(Path::new("/src/x.rs"), None, None).unwrap(), "zed '/src/x.rs':1");
        assert_eq!(folder_command(Path::new("/src/a b")).unwrap(), "zed '/src/a b'");
        pick("intellij");
        assert_eq!(command(Path::new("/src/x.rs"), Some(7), None).unwrap(), "idea --line 7 '/src/x.rs'");
        let cmd = command(Path::new("/src/x.rs"), Some(7), Some(3)).unwrap();
        assert_eq!(cmd, "idea --line 7 --column 2 '/src/x.rs'");
        assert_eq!(folder_command(Path::new("/src")).unwrap(), "idea '/src'");
        pick("vscode");
        assert_eq!(folder_command(Path::new("/src")).unwrap(), "code '/src'");
        pick("custom");
        set_custom("");
        assert!(command(Path::new("/x.rs"), None, None).unwrap_err().to_string().contains("no command"));
        set_custom("hx");
        assert!(command(Path::new("/x.rs"), None, None).unwrap_err().to_string().contains("{path}"));
        set_custom("hx {path}:{line}");
        assert_eq!(command(Path::new("/x.rs"), Some(3), Some(5)).unwrap(), "hx '/x.rs':3");
        assert_eq!(folder_command(Path::new("/src")).unwrap(), "hx '/src'");
        set_custom("ed +{line} {path}");
        assert!(folder_command(Path::new("/src")).unwrap_err().to_string().contains("folder"));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a file.rs");
        set_custom("touch {path}");
        open(&file, Some(9), None).unwrap();
        let made = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            file.exists()
        });
        assert!(made, "the command never ran: {}", file.display());
        set_custom("not-an-editor {path}");
        assert!(open(&file, None, None).unwrap_err().to_string().contains("not on the PATH"));
        load(&Ui {
            editor: Some("webstorm".into()),
            editor_command: Some("hx {path}".into()),
            ..Ui::default()
        });
        assert_eq!(picked().id, "webstorm");
        assert_eq!(custom(), "hx {path}");
        set_custom("");
        pick(EDITORS[0].id);
    }

    #[test]
    fn the_program_is_the_first_word() {
        assert_eq!(program_of("code --goto '/a b.rs':1"), "code");
        assert_eq!(
            program_of("'/Applications/Zed.app/Contents/MacOS/cli' '/a.rs'"),
            "/Applications/Zed.app/Contents/MacOS/cli"
        );
        assert!(runnable("/some/where/hx", ""));
        assert!(runnable("sh", "/usr/bin:/bin"));
        assert!(!runnable("definitely-not-an-editor", "/usr/bin:/bin"));
    }
}
