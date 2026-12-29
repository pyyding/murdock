use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[macro_export]
macro_rules! cli {
    () => {
        "murdock"
    };
}

macro_rules! id {
    () => {
        "murdock"
    };
}

#[macro_export]
macro_rules! env_var {
    ($name:literal) => {
        concat!("MURDOCK_", $name)
    };
}

macro_rules! scheme {
    () => {
        "murdock"
    };
}

pub const NAME: &str = "Murdock";
pub const CLI: &str = cli!();
pub const ID: &str = id!();
pub const SCHEME: &str = scheme!();
pub const ENV_PREFIX: &str = env_var!("");

pub const SITE_URL: &str = env!("BUILT_SITE_URL");

pub enum Guide {
    Agents,
    Artifacts,
    Stacks(crate::forge::ProviderKind),
}

impl Guide {
    pub fn url(self) -> String {
        use crate::forge::ProviderKind;
        let path = match self {
            Self::Agents => env!("BUILT_AGENTS"),
            Self::Artifacts => env!("BUILT_ARTIFACTS"),
            Self::Stacks(ProviderKind::GitHub) => env!("BUILT_STACKS_GITHUB"),
            Self::Stacks(ProviderKind::GitLab) => env!("BUILT_STACKS_GITLAB"),
            Self::Stacks(ProviderKind::Bitbucket) => env!("BUILT_STACKS_BITBUCKET"),
            Self::Stacks(ProviderKind::Local) => env!("BUILT_STACKS_LOCAL"),
        };
        format!("{SITE_URL}{path}")
    }
}

pub const BUNDLE_ID: &str = "com.getmurdock.desktop";

pub const LINK: &str = concat!(scheme!(), "://");

/// The same for a chat that opens only web links. What follows the `#` never reaches the site.
pub const WEB_LINK: &str = concat!(env!("BUILT_SITE_URL"), env!("BUILT_OPEN"), "#");

pub const DATA_REF: &str = concat!("refs/", id!(), "/data");

/// One for each record `undo` can put back, so that git keeps what it needs for that.
pub const UNDO_REFS: &str = concat!("refs/", id!(), "/undo/");

/// `<seconds since 1970>/<commit>`, one for each commit that only a branch the host has deleted still held.
pub const GONE_REFS: &str = concat!("refs/", id!(), "/gone/");

/// Where origin's tags are read to, away from `refs/tags`, which are the person's. It is not under the others: what
/// lists those is read with every refresh.
pub const TAG_REFS: &str = concat!("refs/", id!(), "-tags/");

pub const GIT_USER: &str = id!();
pub const GIT_EMAIL: &str = concat!(id!(), "@localhost");

/// The file this program runs from, as it was at the start: once an update or a build has put another in its place,
/// Linux's `current_exe` answers `… (deleted)` or where the old one went.
#[allow(clippy::disallowed_methods)]
pub fn program() -> Option<PathBuf> {
    static PROGRAM: LazyLock<Option<PathBuf>> =
        LazyLock::new(|| std::env::current_exe().ok()?.canonicalize().ok());
    PROGRAM.clone()
}

/// This executable, quoted for a shell, for agents to call back: the command's name if it cannot be told.
pub fn exe() -> String {
    program().map(|p| crate::text::shell_word(&p.to_string_lossy())).unwrap_or_else(|| CLI.into())
}

pub fn repo_dir(common_dir: &Path) -> PathBuf {
    common_dir.join(ID)
}

pub fn shared(root: &Path, entry: &str) -> PathBuf {
    root.join(format!(".{ID}")).join(entry)
}

pub fn clone_own(root: &Path, entry: &str) -> Option<PathBuf> {
    crate::git::scan::git_dir_of(root)
        .map(|(git_dir, _)| repo_dir(&crate::git::scan::common_dir_of(&git_dir)).join(entry))
}

static CLAIMED: AtomicBool = AtomicBool::new(false);

static ACCOUNT: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| Some(resolved(&of_account(|person| person.pw_dir)?)));

/// A path of the system's own record of the person.
pub(crate) fn of_account(field: fn(&libc::passwd) -> *mut libc::c_char) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut room = vec![0; 16 * 1024];
    // SAFETY: `found` points into `entry` and `room`, which both outlive the read of the field.
    let path = unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut found = std::ptr::null_mut();
        libc::getpwuid_r(libc::getuid(), &mut entry, room.as_mut_ptr(), room.len(), &mut found);
        if found.is_null() || field(&entry).is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr(field(&entry)).to_bytes().to_vec()
    };
    Some(std::ffi::OsStr::from_bytes(&path).into())
}

fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Theirs,
    Given,
    Nobodys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Process {
    App,
    MadeUpApp,
    Other,
}

impl Process {
    fn this() -> Process {
        if !CLAIMED.load(Ordering::Relaxed) {
            Process::Other
        } else if tested().is_some() || fake_host() {
            Process::MadeUpApp
        } else {
            Process::App
        }
    }
}

fn whose_is(home: &Path, account: Option<&Path>, process: Process) -> Whose {
    let accounts = account.is_some_and(|a| home == a || resolved(home) == a);
    match (accounts, process) {
        (true, Process::Other) => Whose::Nobodys,
        (true, _) | (false, Process::App) => Whose::Theirs,
        (false, _) => Whose::Given,
    }
}

pub fn whose() -> Whose {
    let Some(home) = dirs::home_dir() else { return Whose::Nobodys };
    whose_is(&home, ACCOUNT.as_deref(), Process::this())
}

pub(crate) fn fake_host() -> bool {
    std::env::var(crate::forge::registry::FORGE_ENV).is_ok_and(|v| v == "fake")
}

const TESTED: [&str; 2] = [concat!("CARGO_BIN_EXE_", cli!()), env_var!("UNDER_TEST")];

/// The variables that tell a program its run is made up, for one that is started without the rest.
pub fn made_up_by() -> [&'static str; 3] {
    [TESTED[0], TESTED[1], crate::forge::registry::FORGE_ENV]
}

fn tested() -> Option<&'static str> {
    TESTED.into_iter().find(|v| std::env::var_os(v).is_some())
}

/// First thing in `main`, before a second thread: a made-up run loses the person's screen here.
pub fn claim() -> anyhow::Result<()> {
    if let Some(by) = tested()
        && whose() != Whose::Given
    {
        anyhow::bail!(
            "a test started this without a home of its own ({by} is set): set HOME to a folder made for it"
        );
    }
    if made_up() {
        crate::screen::keep_off_theirs();
    }
    CLAIMED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Under a test or on the fake host.
pub fn rehearsed() -> bool {
    tested().is_some() || fake_host()
}

/// What stands for `/` in the paths where the languages' own files are looked for: under a test, a folder in its home.
pub fn machine() -> PathBuf {
    match tested() {
        None => PathBuf::from("/"),
        Some(_) => home().map_or_else(|| PathBuf::from("/nonexistent"), |home| home.join("machine")),
    }
}

/// The variables that may be believed: under a test, none of the places they name is outside its home.
pub fn believed(all: BTreeMap<String, String>) -> BTreeMap<String, String> {
    if tested().is_none() {
        return all;
    }
    let home = home();
    let ours = |value: String| {
        if !value.starts_with('/') {
            return Some(value);
        }
        let parts = std::env::split_paths(&value).filter(|at| home.as_ref().is_some_and(|h| is_in(at, h)));
        std::env::join_paths(parts).ok()?.into_string().ok().filter(|left| !left.is_empty())
    };
    all.into_iter().filter_map(|(name, value)| Some((name, ours(value)?))).collect()
}

/// Under a test, on the fake host, or in a home that is not the person's own.
pub fn made_up() -> bool {
    rehearsed()
        || dirs::home_dir()
            .is_none_or(|h| whose_is(&h, ACCOUNT.as_deref(), Process::MadeUpApp) != Whose::Theirs)
}

pub fn home() -> Option<PathBuf> {
    dirs::home_dir().filter(|_| whose() != Whose::Nobodys)
}

fn within(asked: Option<PathBuf>, usual: &str) -> Option<PathBuf> {
    let home = home()?;
    match asked {
        Some(asked) if whose() != Whose::Given || is_in(&asked, &home) => Some(asked),
        _ => Some(home.join(usual)),
    }
}

fn is_in(dir: &Path, home: &Path) -> bool {
    dir.starts_with(home) || resolved(dir).starts_with(resolved(home))
}

pub fn system_config() -> Option<PathBuf> {
    within(dirs::config_dir(), ".config")
}

pub fn system_data() -> Option<PathBuf> {
    within(dirs::data_dir(), ".local/share")
}

pub fn system_cache() -> Option<PathBuf> {
    within(dirs::cache_dir(), ".cache")
}

pub fn runtime_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)?;
    let home = home()?;
    (tested().is_none() || is_in(&dir, &home)).then_some(dir)
}

pub fn no_home() -> String {
    match dirs::home_dir() {
        Some(home) if whose() == Whose::Nobodys => format!(
            "{} is the person's own home, and this program is not the app: set HOME to a folder made for it",
            home.display()
        ),
        _ => "no home directory".into(),
    }
}

/// The made-up host in the person's own home.
pub fn made_up_host() -> bool {
    fake_host() && whose() == Whose::Theirs
}

pub fn config_dir() -> Option<PathBuf> {
    home().map(|d| d.join(".config").join(ID))
}

pub fn cache_dir() -> Option<PathBuf> {
    let ours = system_cache()?.join(ID);
    Some(if made_up_host() { ours.join("made-up-host") } else { ours })
}

pub fn data_dir() -> Option<PathBuf> {
    system_data().map(|d| d.join(ID))
}

pub fn machine_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("machine"))
}

pub fn hosts_said_dir() -> Option<PathBuf> {
    if made_up_host() { cache_dir() } else { machine_dir() }
}

pub fn temp_name(what: &str) -> String {
    format!("{ID}-{what}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rebuild or an update puts another file where the running program's was.
    #[cfg(target_os = "linux")]
    #[test]
    #[allow(clippy::disallowed_methods)]
    fn a_program_whose_file_was_replaced_names_the_new_one() {
        const REPLACED: &str = env_var!("TEST_REPLACED");
        if std::env::var_os(REPLACED).is_some() {
            let here = program().unwrap();
            std::fs::remove_file(&here).unwrap();
            assert!(!std::env::current_exe().unwrap().is_file(), "the system's answer is dead");
            std::fs::write(&here, "").unwrap();
            assert_eq!(exe(), crate::text::shell_word(&here.to_string_lossy()));
            assert!(!crate::setup::command().contains("deleted"));
            return;
        }
        let me = std::env::current_exe().unwrap();
        let dir = tempfile::tempdir_in(me.parent().unwrap()).unwrap();
        let copy = dir.path().join("copy");
        std::fs::hard_link(&me, &copy).unwrap();
        let name = "brand::tests::a_program_whose_file_was_replaced_names_the_new_one";
        let ran = std::process::Command::new(&copy).args(["--exact", name]).env(REPLACED, "1").output();
        let ran = ran.unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
    }

    #[test]
    fn guides_use_the_host_paths_checked_by_the_site() {
        use crate::forge::ProviderKind;

        let links: serde_json::Value =
            serde_json::from_str(include_str!("../../../site/app-links.json")).unwrap();
        let origin = option_env!(env_var!("SITE_URL"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| links["url"].as_str().unwrap())
            .trim_end_matches('/');
        for host in ProviderKind::ALL.into_iter().chain([ProviderKind::Local]) {
            let path = links["stacks"][host.to_string()].as_str().unwrap();
            assert_eq!(Guide::Stacks(host).url(), format!("{origin}{path}"));
        }
        assert_eq!(Guide::Agents.url(), format!("{origin}{}", links["agents"].as_str().unwrap()));
    }

    #[test]
    fn the_persons_own_home_is_the_apps_alone() {
        let (account, other) = (Path::new("/home/ann"), Path::new("/srv/homes/ann"));
        for app in [Process::App, Process::MadeUpApp] {
            assert_eq!(whose_is(account, Some(account), app), Whose::Theirs);
        }
        assert_eq!(whose_is(account, Some(account), Process::Other), Whose::Nobodys);
        assert_eq!(whose_is(other, Some(account), Process::Other), Whose::Given);
        assert_eq!(whose_is(other, Some(account), Process::App), Whose::Theirs, "sudo, a container");
        assert_eq!(whose_is(other, Some(account), Process::MadeUpApp), Whose::Given);
        assert_eq!(whose_is(other, None, Process::MadeUpApp), Whose::Given, "a container's nameless user");
    }

    #[test]
    fn the_bundle_id_is_the_one_every_release_was_signed_and_updated_as() {
        assert_eq!(BUNDLE_ID, "com.getmurdock.desktop");
        assert!(!BUNDLE_ID.ends_with(".app"), "macOS takes a folder named after the id for an application");
    }

    #[test]
    fn a_folder_outside_a_given_home_is_not_its_own() {
        let home = Path::new("/tmp/made");
        assert!(is_in(Path::new("/tmp/made/cache"), home));
        for outside in ["/home/ann/.cache", "/mnt/big/cache"] {
            assert!(!is_in(Path::new(outside), home));
        }
    }

    #[test]
    fn this_test_has_no_home() {
        if whose() == Whose::Nobodys {
            assert_eq!(
                [home(), config_dir(), cache_dir(), data_dir(), hosts_said_dir()],
                [const { None }; 5]
            );
        }
    }
}
