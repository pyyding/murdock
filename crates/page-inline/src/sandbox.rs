//! What the page program can reach: the system's libraries and fonts to read, the memory for the
//! frames, and no more. No home, no runtime folder, no display, no environment, and without `--remote`
//! no network. WebKit puts each web process in a sandbox of its own inside this one.

use std::os::fd::{FromRawFd as _, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::Command;

use murdock_page_lines::{CARD, MEMORY_FD, NO_SANDBOX, PROXY, REMOTE, Said, run_watched};

use crate::engine::{fail, say};

const INSIDE: &str = "--inside";
/// Where the program is, inside.
const HERE: &str = "/page";
const NODE: &str = "--node";
/// For a check: the card fails at its first frame.
pub const NO_IMPORT: &str = "--no-import";

/// What of `/etc` the engine and its libraries read: fonts, where libraries are, certificates and which
/// graphics driver there is.
const ETC: [&str; 15] = [
    "alternatives",
    "ca-certificates",
    "crypto-policies",
    "drirc",
    "egl",
    "fonts",
    "glvnd",
    "ld.so.cache",
    "ld.so.conf",
    "ld.so.conf.d",
    "nsswitch.conf",
    "nvidia",
    "pki",
    "ssl",
    "xdg/fonts",
];

/// How names are looked up, which a page without the network has no use for.
const ETC_NAMES: [&str; 4] = ["gai.conf", "host.conf", "hosts", "resolv.conf"];

/// Start this program again inside the sandbox and end with it. This process waits rather than becoming
/// bubblewrap: `--die-with-parent` ends the page when the thread that started it ends, and the app's
/// thread may end once the page shows.
pub fn enter(args: &[String]) -> ! {
    // Only the standard streams and the memory go on: the app's other descriptors stay here.
    // SAFETY: plain calls on descriptor numbers; nothing in this process uses those above the memory.
    unsafe {
        if libc::close_range(MEMORY_FD as u32 + 1, u32::MAX, libc::CLOSE_RANGE_CLOEXEC as i32) != 0
            || libc::fcntl(MEMORY_FD, libc::F_SETFD, 0) != 0
        {
            fail("the app's own files could not be kept from the page");
        }
    }
    let card = match args.iter().any(|a| a == CARD).then(|| card_under(Path::new("/"))) {
        Some(Ok(card)) => Some(card),
        Some(Err(why)) => {
            say(&Said::NoCard(why));
            std::process::exit(2)
        }
        None => None,
    };
    let Some(bwrap) = on_path("bwrap") else { fail(NO_SANDBOX) };
    let me = std::fs::read_link("/proc/self/exe").unwrap_or_else(|e| fail(&format!("where am I: {e}")));
    let remote = args.iter().any(|a| a == REMOTE);
    let mut walls_up = Command::new(bwrap);
    walls_up.args(walls(&me, remote, card.as_ref()));
    // bubblewrap itself is in there too, and can be read. The proxy goes this way and not as an argument,
    // which everybody on the machine can read.
    let proxy = PROXY.into_iter().filter(|_| remote).filter_map(|name| Some((name, std::env::var_os(name)?)));
    match run_watched(walls_up.env_clear().envs(proxy)) {
        Ok(code) => std::process::exit(code),
        Err(why) => fail(&why),
    }
}

fn walls(me: &Path, remote: bool, card: Option<&Card>) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut add = |words: &[&str]| a.extend(words.iter().map(|w| w.to_string()));
    let lang = std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into());
    add(&[
        "--setenv", "PATH", "/usr/bin", "--setenv",
        // no folder: the page's own, empty and gone with it.
        "HOME", "/tmp", "--setenv", "LANG", &lang,
    ]);
    if card.is_none() {
        // OpenGL on the processor starts a thread for each there is. More than these cost much and give
        // little: on 24, a page that scrolls took 4.0 cores for 57 frames a second, and 2.8 for 56 with six.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(6).to_string();
        add(&["--setenv", "LP_NUM_THREADS", &threads]);
    }
    add(&["--unshare-user", "--unshare-pid", "--unshare-ipc", "--unshare-uts", "--unshare-cgroup-try"]);
    add(&["--die-with-parent", "--new-session", "--cap-drop", "ALL", "--hostname", "page"]);
    if !remote {
        add(&["--unshare-net"]);
    }
    match other_usr() {
        Some(root) => add(&["--overlay-src", "/usr", "--overlay-src", &root, "--ro-overlay", "/usr"]),
        None => add(&["--ro-bind", "/usr", "/usr"]),
    }
    for name in ["bin", "sbin", "lib", "lib32", "lib64"] {
        let at = format!("/{name}");
        match std::fs::read_link(&at) {
            Ok(to) => add(&["--symlink", &to.to_string_lossy(), &at]),
            Err(_) => add(&["--ro-bind-try", &at, &at]),
        }
    }
    add(&["--dir", "/etc"]);
    for name in ETC.into_iter().chain(ETC_NAMES.into_iter().filter(|_| remote)) {
        let at = format!("/etc/{name}");
        // The file itself where it is a link: what it points to, as into /run, is not in the sandbox.
        let real = std::fs::canonicalize(&at).ok().filter(|real| real.is_file());
        let real = real.map_or(at.clone(), |real| real.to_string_lossy().into_owned());
        add(&["--ro-bind-try", &real, &at]);
    }
    if let Ok(zone) = std::fs::canonicalize("/etc/localtime") {
        add(&["--ro-bind-try", &zone.to_string_lossy(), "/etc/localtime"]);
    }
    add(&["--ro-bind-try", "/var/cache/fontconfig", "/var/cache/fontconfig"]);
    // WebKit's own sandbox wants these folders there. What is in them names the machine's devices and its
    // network cards: only the graphics card's own part is here, which its driver reads.
    for at in ["/sys/block", "/sys/bus", "/sys/class", "/sys/dev", "/sys/devices"] {
        add(&["--dir", at]);
    }
    if let Some(card) = card {
        add(&["--ro-bind-try", "/sys/dev/char", "/sys/dev/char"]);
        let device = card.device.to_string_lossy();
        add(&["--ro-bind-try", &device, &device]);
    }
    add(&["--dev", "/dev", "--proc", "/proc"]);
    // Folders in memory, which is nobody's when it is counted (`run_watched`). WebKit puts 2 MB there.
    for at in ["/dev/shm", "/tmp"] {
        add(&["--size", "67108864", "--tmpfs", at]);
    }
    add(&["--chdir", "/tmp"]);
    let nodes = card.map_or(&[][..], |card| &card.nodes);
    for node in nodes {
        let node = node.to_string_lossy();
        add(&["--dev-bind", &node, &node]);
    }
    if nodes.len() > 1 {
        // NVIDIA's driver gives no display before it has read here that its kernel side is loaded.
        add(&["--ro-bind-try", "/sys/module/nvidia/initstate", "/sys/module/nvidia/initstate"]);
    }
    add(&["--ro-bind", &me.to_string_lossy(), HERE, "--", HERE, INSIDE]);
    if remote {
        add(&[REMOTE]);
    }
    for node in nodes {
        add(&[NODE, &node.to_string_lossy()]);
    }
    if test_only("PAGE_INLINE_TEST_NO_IMPORT").is_some() {
        add(&[NO_IMPORT]);
    }
    a
}

/// A `usr` folder laid over the system's, for a check on a machine without WPE WebKit. A release has no
/// such door.
fn other_usr() -> Option<String> {
    test_only("PAGE_INLINE_TEST_USR")
}

fn test_only(name: &str) -> Option<String> {
    cfg!(debug_assertions).then(|| std::env::var(name).ok()).flatten()
}

/// Whether this is the program inside the walls `walls` puts up: a word anybody can write is not enough.
pub fn inside(args: &[String]) -> bool {
    args.iter().any(|a| a == INSIDE)
        && std::fs::read_link("/proc/self/exe").is_ok_and(|me| me == Path::new(HERE))
}

/// The device nodes the sandbox was given, the render node first.
pub fn nodes_in(args: &[String]) -> Vec<PathBuf> {
    args.windows(2).filter(|w| w[0] == NODE).map(|w| PathBuf::from(&w[1])).collect()
}

/// What drawing on the graphics card opens.
struct Card {
    /// The card's render node, which takes no part in what the screen shows, and for NVIDIA's own driver
    /// its two nodes beside it.
    nodes: Vec<PathBuf>,
    /// What the system says of the card, in `/sys`.
    device: PathBuf,
}

/// The card of the machine at `root`: of several, the one it started with.
fn card_under(root: &Path) -> Result<Card, String> {
    let drm =
        std::fs::read_dir(root.join("sys/class/drm")).map_err(|_| "this machine names no graphics card")?;
    let mut cards: Vec<(bool, String, PathBuf)> = drm
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok().filter(|n| n.starts_with("renderD"))?;
            let device = e.path().join("device");
            let first = std::fs::read_to_string(device.join("boot_vga")).is_ok_and(|b| b.trim() == "1");
            Some((!first, name, device))
        })
        .collect();
    cards.sort();
    let (_, name, device) = cards.first().ok_or("there is no graphics card to draw with")?;
    let mut nodes = vec![PathBuf::from("/dev/dri").join(name)];
    let last = |p: PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let driver = std::fs::canonicalize(device.join("driver")).map(last).unwrap_or_default();
    if driver == "nvidia" {
        let pci = std::fs::canonicalize(device).map(last).unwrap_or_default();
        let about = root.join("proc/driver/nvidia/gpus").join(pci).join("information");
        let about = std::fs::read_to_string(about).unwrap_or_default();
        let minor = about
            .lines()
            .find_map(|l| l.strip_prefix("Device Minor:"))
            .and_then(|n| n.trim().parse::<u32>().ok())
            .ok_or("the NVIDIA driver does not say which device the card is")?;
        nodes.push("/dev/nvidiactl".into());
        nodes.push(format!("/dev/nvidia{minor}").into());
    }
    for node in &nodes {
        if !root.join(node.strip_prefix("/").unwrap_or(node)).exists() {
            return Err(format!("{} is not there", node.display()));
        }
    }
    let device = std::fs::canonicalize(device).map_err(|e| format!("nothing is known of the card: {e}"))?;
    Ok(Card { nodes, device })
}

/// Inside, without the network: refuse if there is any way out.
pub fn cut_off_or_end() {
    let Ok(dev) = std::fs::read_to_string("/proc/self/net/dev") else {
        fail("it cannot be told whether the page would reach the network")
    };
    let names = dev.lines().skip(2).filter_map(|l| l.split_once(':')).map(|(name, _)| name.trim());
    if let Some(other) = names.into_iter().find(|n| *n != "lo") {
        fail(&format!("the page would reach the network through {other}"));
    }
}

/// Take the standard streams and the memory for this process alone. The engine's own processes get
/// nothing to read, and what they print goes to stderr: only this program speaks to the app.
pub fn own_streams() -> Streams {
    // SAFETY: plain calls on descriptor numbers, each new one checked and then owned once.
    unsafe {
        let own = |fd| libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, MEMORY_FD + 1);
        let (from, to) = (own(0), own(1));
        let nothing = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        let done = from >= 0
            && to >= 0
            && nothing >= 0
            && libc::dup2(nothing, 0) == 0
            && libc::dup2(2, 1) == 1
            && libc::fcntl(MEMORY_FD, libc::F_SETFD, libc::FD_CLOEXEC) == 0;
        if !done {
            fail("its streams could not be kept from the page");
        }
        libc::close(nothing);
        Streams {
            from: OwnedFd::from_raw_fd(from),
            to: OwnedFd::from_raw_fd(to),
            memory: OwnedFd::from_raw_fd(MEMORY_FD),
        }
    }
}

pub struct Streams {
    pub from: OwnedFd,
    pub to: OwnedFd,
    pub memory: OwnedFd,
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A machine's `/sys`, `/proc` and `/dev` as the drivers lay them out, under a folder.
    struct Machine(tempfile::TempDir);

    impl Machine {
        fn new() -> Machine {
            let root = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(root.path().join("sys/class/drm")).unwrap();
            Machine(root)
        }

        fn card(&self, n: u32, driver: &str, boot: bool) -> &Machine {
            let pci = self.0.path().join(format!("sys/devices/0000:0{n}:00.0"));
            let drivers = self.0.path().join("sys/bus/pci/drivers").join(driver);
            std::fs::create_dir_all(&pci).unwrap();
            std::fs::create_dir_all(&drivers).unwrap();
            symlink(&drivers, pci.join("driver")).unwrap();
            std::fs::write(pci.join("boot_vga"), if boot { "1\n" } else { "0\n" }).unwrap();
            let node = self.0.path().join(format!("sys/class/drm/renderD{}", 128 + n));
            std::fs::create_dir_all(&node).unwrap();
            symlink(&pci, node.join("device")).unwrap();
            self.file(&format!("dev/dri/renderD{}", 128 + n), "");
            self
        }

        fn file(&self, at: &str, text: &str) -> &Machine {
            let at = self.0.path().join(at);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
            self
        }

        fn nodes(&self) -> Result<Vec<String>, String> {
            card_under(self.0.path()).map(|card| card.nodes.iter().map(|p| p.display().to_string()).collect())
        }
    }

    #[test]
    fn amd_and_intel_need_the_render_node_alone() {
        for driver in ["amdgpu", "i915", "xe"] {
            let m = Machine::new();
            assert_eq!(m.card(0, driver, true).nodes().unwrap(), ["/dev/dri/renderD128"]);
        }
    }

    #[test]
    fn nvidia_needs_its_two_nodes_of_the_right_card() {
        let m = Machine::new();
        m.card(0, "i915", false).card(1, "nvidia", true);
        m.file("proc/driver/nvidia/gpus/0000:01:00.0/information", "Model: \t X\nDevice Minor: \t 3\n");
        m.file("dev/nvidiactl", "");
        assert!(m.nodes().unwrap_err().contains("/dev/nvidia3"), "a node that is not there is said");
        m.file("dev/nvidia3", "");
        assert_eq!(m.nodes().unwrap(), ["/dev/dri/renderD129", "/dev/nvidiactl", "/dev/nvidia3"]);
    }

    #[test]
    fn no_card_is_said() {
        assert!(Machine::new().nodes().unwrap_err().contains("no graphics card"));
    }

    #[test]
    fn the_sandbox_gives_no_home_no_runtime_folder_and_no_device() {
        let walls = walls(Path::new("/opt/app/page"), false, None);
        assert!(walls.contains(&"--unshare-net".into()));
        let shared: Vec<&String> = walls
            .iter()
            .enumerate()
            .filter(|(i, w)| *i > 0 && w.starts_with('/') && walls[i - 1].contains("bind"))
            .map(|(_, w)| w)
            .collect();
        for at in shared {
            let ours = ["/usr", "/bin", "/sbin", "/lib", "/etc/", "/var/cache/fontconfig"];
            assert!(at == "/opt/app/page" || ours.iter().any(|o| at.starts_with(o)), "{at} is shared");
        }
        assert!(!walls.iter().any(|w| w == "--bind" || w == "--dev-bind"), "nothing is there to write to");
        let names = |walls: &[String]| walls.iter().any(|w| w == "/etc/hosts" || w == "/etc/resolv.conf");
        assert!(!names(&walls), "cut off, it has no names to look up");
        assert!(names(&super::walls(Path::new("/opt/app/page"), true, None)));
    }
}
