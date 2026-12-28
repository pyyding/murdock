//! How HTML artifacts open on this system and what would bring them inside the app, for Settings and
//! `artifact setup`. The page programs themselves are asked, with an empty page: nothing is guessed from
//! files, and the app loads no web engine. Never asked while drawing.

use crate::settings::package::Package;

/// How HTML artifacts open here. macOS has the engine, always.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Opens {
    Inside,
    #[cfg(not(target_os = "macos"))]
    Window,
    #[cfg(not(target_os = "macos"))]
    Text,
}

impl Opens {
    pub(crate) fn says(self) -> &'static str {
        match self {
            Opens::Inside => "HTML artifacts open inside the app",
            #[cfg(not(target_os = "macos"))]
            Opens::Window => "HTML artifacts open in a window of their own",
            #[cfg(not(target_os = "macos"))]
            Opens::Text => "HTML artifacts show as text only",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Setup {
    pub(crate) opens: Opens,
    pub(crate) why: String,
    /// What opens them in a better way: what it does, and the command the person runs themselves.
    pub(crate) add: Option<(&'static str, String)>,
    /// What that command installs, or without one what opens them now.
    pub(crate) packages: Vec<Package>,
}

impl Setup {
    fn inside(packages: Vec<Package>) -> Setup {
        Setup { opens: Opens::Inside, why: "There is nothing to set up.".into(), add: None, packages }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn look() -> Setup {
    Setup::inside(Vec::new())
}

#[cfg(not(target_os = "macos"))]
pub(super) use here::ENGINE;
#[cfg(not(target_os = "macos"))]
pub(crate) use here::look;

#[cfg(not(target_os = "macos"))]
mod here {
    use super::super::helper::{Helper, NoWindow};
    use super::super::program::NotHere;
    use super::{Opens, Package, Setup};
    use murdock_page_lines::NO_SANDBOX;

    /// The first WPE WebKit a page is drawn with.
    pub(in super::super) const ENGINE: &str = "2.54";
    const ON_APT: &str = "libwpewebkit-2.0-1";

    // Every package there is a command for. A command is made of these alone, so it names none without its words.
    const fn wpe(name: &'static str) -> Package {
        Package {
            name,
            what: "The part of a web browser that draws pages.",
            why: "It draws HTML artifacts inside the app.",
            home: "https://wpewebkit.org",
        }
    }

    const fn webkit_gtk(name: &'static str) -> Package {
        Package {
            name,
            what: "The part of a web browser that draws pages.",
            why: "It draws HTML artifacts in a window of their own, where they cannot open inside the app.",
            home: "https://webkitgtk.org",
        }
    }

    const BUBBLEWRAP: Package = Package {
        name: "bubblewrap",
        what: "A small tool that keeps a program apart from the rest of the computer.",
        why: "With it, a page somebody else wrote stays away from your files, and off the network until you \
              load remote content.",
        home: "https://github.com/containers/bubblewrap",
    };

    /// What to type, and what it installs.
    #[derive(Debug, PartialEq)]
    struct Install(&'static str, [Package; 2]);

    impl Install {
        fn command(&self) -> String {
            let Install(install, [engine, walls]) = self;
            format!("{install} {} {}", engine.name, walls.name)
        }
    }

    /// Takes a moment where the engine is there: it draws.
    pub(crate) fn look() -> Setup {
        match super::super::Page::would_run() {
            Ok(()) => Setup::inside(vec![wpe("WPE WebKit"), BUBBLEWRAP]),
            Err(not_here) => say(&not_here, &Helper::would_run(), &System::read()),
        }
    }

    /// Who hands out this system's packages.
    #[derive(Debug, Clone, PartialEq)]
    enum Packages {
        /// Arch and its kin, which have the newest.
        Pacman,
        /// Debian, Ubuntu and theirs, with the version of WPE WebKit they have now.
        Apt(Option<String>),
        /// Fedora, which dropped it.
        Dnf,
        Unknown,
    }

    struct System {
        name: String,
        packages: Packages,
    }

    impl System {
        fn read() -> System {
            let about = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
            Self::of(&about, || {
                let mut ask = std::process::Command::new("apt-cache");
                let said = ask.args(["policy", ON_APT]).env("LC_ALL", "C").output().ok()?;
                candidate(&String::from_utf8_lossy(&said.stdout))
            })
        }

        fn of(os_release: &str, on_apt: impl FnOnce() -> Option<String>) -> System {
            let value = |key: &str| {
                let line = os_release.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
                line.unwrap_or_default().trim_matches(['"', '\'']).to_string()
            };
            let (id, like) = (value("ID"), value("ID_LIKE"));
            let is = |name: &str| id == name || like.split(' ').any(|l| l == name);
            let packages = if is("arch") {
                Packages::Pacman
            } else if is("debian") || is("ubuntu") {
                Packages::Apt(on_apt())
            } else if id == "fedora" {
                Packages::Dnf
            } else {
                Packages::Unknown
            };
            let name = format!("{} {}", value("NAME"), value("VERSION_ID")).trim().to_string();
            System { name: if name.is_empty() { "This system".into() } else { name }, packages }
        }

        /// The command that brings WPE WebKit, where this system has one new enough. `old` is one that is
        /// installed already.
        fn inside(&self, old: bool) -> Option<Install> {
            let (install, name) = match &self.packages {
                // A newer one of what is there comes with the rest of the system.
                Packages::Pacman if old => ("sudo pacman -Syu", "wpewebkit"),
                Packages::Pacman => ("sudo pacman -S --needed", "wpewebkit"),
                Packages::Apt(Some(v)) if number(v) >= number(ENGINE) => ("sudo apt install", ON_APT),
                _ => return None,
            };
            Some(Install(install, [wpe(name), BUBBLEWRAP]))
        }

        /// The command that brings WebKitGTK, the next best.
        fn window(&self) -> Option<Install> {
            let (install, name) = match self.packages {
                Packages::Pacman => ("sudo pacman -S --needed", "webkit2gtk-4.1"),
                Packages::Apt(_) => ("sudo apt install", "libwebkit2gtk-4.1-0"),
                Packages::Dnf => ("sudo dnf install", "webkit2gtk4.1"),
                Packages::Unknown => return None,
            };
            Some(Install(install, [webkit_gtk(name), BUBBLEWRAP]))
        }

        /// What this system has of WPE WebKit, where it has none new enough.
        fn lacks(&self) -> String {
            match &self.packages {
                Packages::Unknown => "Your system may call the package by another name.".into(),
                Packages::Apt(Some(v)) => format!("{} has only {v}.", self.name),
                _ => format!("{} has no package of it.", self.name),
            }
        }
    }

    /// The version apt would install, as `2.54`.
    fn candidate(policy: &str) -> Option<String> {
        let version = policy.lines().find_map(|l| l.trim().strip_prefix("Candidate:"))?.trim();
        let version = version.split_once(':').map_or(version, |(_, v)| v);
        let mut parts = version.split(['.', '-', '+', '~']);
        let (major, minor) = (parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
        Some(format!("{major}.{minor}"))
    }

    fn number(version: &str) -> (u32, u32) {
        let (major, minor) = version.split_once('.').unwrap_or((version, ""));
        (major.parse().unwrap_or(0), minor.parse().unwrap_or(0))
    }

    /// What to tell a person whose pages do not open inside the app, `window` being whether they open in
    /// one of their own.
    fn say(not_here: &NotHere, window: &Result<(), NoWindow>, system: &System) -> Setup {
        let opens = if window.is_ok() { Opens::Window } else { Opens::Text };
        let no_sandbox = window == &Err(NoWindow::Sandbox) || not_here == &NotHere::Broken(NO_SANDBOX.into());
        let old = matches!(not_here, NotHere::TooOld(_));
        let engine = old || matches!(not_here, NotHere::Missing(_));
        let inside = if engine || no_sandbox { system.inside(old) } else { None };
        if let (Err(walls @ NoWindow::Walls(_)), None) = (window, &inside) {
            return Setup { opens, why: format!("{walls}."), add: None, packages: Vec::new() };
        }
        let mut why = match not_here {
            _ if no_sandbox => format!("{}.", NoWindow::Sandbox),
            NotHere::Missing(_) => {
                format!("Inside the app they need WPE WebKit {ENGINE} or later, which is not installed.")
            }
            NotHere::TooOld(v) => {
                format!("Inside the app they need WPE WebKit {ENGINE} or later. {v} is installed.")
            }
            NotHere::Broken(why) => format!("They do not open inside the app: {why}."),
            NotHere::Closed => String::new(),
        };
        if engine && inside.is_none() {
            why = format!("{why} {}", system.lacks());
        }
        let mut add = inside.map(|install| ("To open them inside the app", install));
        match window {
            Err(NoWindow::Engine) | Err(NoWindow::Sandbox) if add.is_none() => {
                add = system.window().map(|install| ("To open them in a window of their own", install));
                if add.is_none() {
                    why.push_str(" WebKitGTK 4.1 and bubblewrap would open them in a window of their own.");
                }
            }
            Err(no @ (NoWindow::Screen | NoWindow::Other(_))) => {
                why.push_str(&format!(" They get no window of their own either: {no}."));
            }
            _ => {}
        }
        let packages = match &add {
            Some((_, Install(_, packages))) => packages.to_vec(),
            None if opens == Opens::Window => vec![webkit_gtk("WebKitGTK"), BUBBLEWRAP],
            None => Vec::new(),
        };
        Setup { opens, why, add: add.map(|(gives, install)| (gives, install.command())), packages }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const ARCH: &str = "NAME=\"Omarchy\"\nID=omarchy\nID_LIKE=arch\nVERSION_ID=\"4.5.0\"\n";
        const FORKY: &str = "NAME=\"Debian GNU/Linux\"\nVERSION_CODENAME=forky\nID=debian\n";
        const TRIXIE: &str = "NAME=\"Debian GNU/Linux\"\nVERSION_ID=\"13\"\nID=debian\n";
        const UBUNTU: &str = "NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nID=ubuntu\nID_LIKE=debian\n";
        const MINT: &str =
            "NAME=\"Linux Mint\"\nVERSION_ID=\"22\"\nID=linuxmint\nID_LIKE=\"ubuntu debian\"\n";
        const FEDORA: &str = "NAME=\"Fedora Linux\"\nVERSION_ID=45\nID=fedora\n";

        fn on(os_release: &str, has: Option<&str>, not_here: NotHere, window: Result<(), NoWindow>) -> Setup {
            say(&not_here, &window, &System::of(os_release, || has.map(Into::into)))
        }

        fn missing() -> NotHere {
            NotHere::Missing("no library".into())
        }

        fn command(s: &Setup) -> (&str, &str) {
            s.add.as_ref().map_or(("", ""), |(gives, command)| (gives, command.as_str()))
        }

        #[test]
        fn a_system_with_a_new_enough_engine_gets_the_command_for_it() {
            let inside = "To open them inside the app";
            let arch = on(ARCH, None, missing(), Ok(()));
            assert_eq!(arch.opens, Opens::Window);
            assert_eq!(
                arch.why,
                "Inside the app they need WPE WebKit 2.54 or later, which is not installed."
            );
            assert_eq!(command(&arch), (inside, "sudo pacman -S --needed wpewebkit bubblewrap"));
            let old = on(ARCH, None, NotHere::TooOld("2.48".into()), Ok(()));
            assert_eq!(old.why, "Inside the app they need WPE WebKit 2.54 or later. 2.48 is installed.");
            assert_eq!(command(&old), (inside, "sudo pacman -Syu wpewebkit bubblewrap"));
            let debian = on(FORKY, Some("2.54"), missing(), Err(NoWindow::Engine));
            assert_eq!(debian.opens, Opens::Text);
            assert_eq!(command(&debian), (inside, "sudo apt install libwpewebkit-2.0-1 bubblewrap"));
            let sandbox = on(ARCH, None, NotHere::Broken("no sandbox".into()), Err(NoWindow::Sandbox));
            assert_eq!(sandbox.why, "bubblewrap, which keeps a page cut off, is not installed.");
            assert_eq!(command(&sandbox).0, inside);
            // Wayland alone: the window could not open with it either, but the panel could.
            let wayland = on(ARCH, None, NotHere::Broken(NO_SANDBOX.into()), Err(NoWindow::Screen));
            assert_eq!(command(&wayland).0, inside);
        }

        #[test]
        fn one_without_says_so_and_gives_the_next_best_it_has() {
            let window = "To open them in a window of their own";
            let apt = "sudo apt install libwebkit2gtk-4.1-0 bubblewrap";
            for (system, has, says, add) in [
                (TRIXIE, Some("2.48"), "Debian GNU/Linux 13 has only 2.48.", apt),
                (UBUNTU, None, "Ubuntu 24.04 has no package of it.", apt),
                (MINT, None, "Linux Mint 22 has no package of it.", apt),
                (
                    FEDORA,
                    None,
                    "Fedora Linux 45 has no package of it.",
                    "sudo dnf install webkit2gtk4.1 bubblewrap",
                ),
            ] {
                let text = on(system, has, missing(), Err(NoWindow::Engine));
                assert!(text.why.ends_with(says), "{}", text.why);
                assert_eq!((text.opens, command(&text)), (Opens::Text, (window, add)));
                let best = on(system, has, missing(), Ok(()));
                assert_eq!((best.opens, &best.add, &best.why), (Opens::Window, &None, &text.why));
            }
            let unknown = on("ID=void\nNAME=Void", None, missing(), Err(NoWindow::Engine));
            assert_eq!(unknown.add, None);
            assert!(unknown.why.contains("WebKitGTK 4.1 and bubblewrap"), "{}", unknown.why);
        }

        #[test]
        fn every_package_a_command_names_says_what_it_is_why_and_where_it_lives() {
            let mut commands = 0;
            for system in [ARCH, FORKY, TRIXIE, UBUNTU, MINT, FEDORA, "ID=void"] {
                for has in [None, Some("2.48"), Some("2.54")] {
                    for broken in ["engine", "old", "other"] {
                        let not_here = || match broken {
                            "engine" => missing(),
                            "old" => NotHere::TooOld("2.48".into()),
                            _ => NotHere::Broken("it ended".into()),
                        };
                        for window in [Ok(()), Err(NoWindow::Engine), Err(NoWindow::Sandbox)] {
                            let s = on(system, has, not_here(), window);
                            let names: Vec<_> = s.packages.iter().map(|p| p.name).collect();
                            if let Some((_, command)) = &s.add {
                                let words = command.split(' ').skip(2);
                                let named: Vec<_> =
                                    words.filter(|w| *w != "install" && !w.starts_with('-')).collect();
                                assert_eq!(names, named, "{command}");
                                commands += 1;
                            } else {
                                assert_eq!(names.is_empty(), s.opens == Opens::Text);
                            }
                            for p in &s.packages {
                                p.assert_whole();
                            }
                        }
                    }
                }
            }
            assert!(commands > 0);
        }

        /// Ubuntu 24.04 lets no program make a sandbox: no package helps there.
        #[test]
        fn what_no_package_mends_gets_no_command() {
            let blocked = NoWindow::Walls("bwrap: setting up uid map: Permission denied".into());
            let walls = on(UBUNTU, None, NotHere::Broken("the same".into()), Err(blocked));
            assert_eq!(walls.add, None);
            assert_eq!(
                walls.why,
                "bubblewrap, which keeps a page cut off, does not start here: \
                 bwrap: setting up uid map: Permission denied."
            );
            // The program that says what is missing says it from inside its own sandbox: that one starts.
            let one = on(ARCH, None, missing(), Err(NoWindow::Walls("bwrap: no".into())));
            assert_eq!(command(&one).1, "sudo pacman -S --needed wpewebkit bubblewrap");
            let none = on(UBUNTU, None, missing(), Err(NoWindow::Walls("bwrap: no".into())));
            assert_eq!(none.add, None);
            let broken = on(ARCH, None, NotHere::Broken("it ended".into()), Ok(()));
            assert_eq!((broken.opens, broken.add), (Opens::Window, None));
            assert_eq!(broken.why, "They do not open inside the app: it ended.");
        }

        #[test]
        fn what_apt_would_install_is_read_from_its_own_words() {
            let policy =
                |v: &str| format!("{ON_APT}:\n  Installed: (none)\n  Candidate: {v}\n  Version table:\n");
            assert_eq!(candidate(&policy("2.54.4-1")).as_deref(), Some("2.54"));
            assert_eq!(candidate(&policy("1:2.100~rc1")).as_deref(), Some("2.100"));
            assert!(number("2.100") > number(ENGINE) && number("2.48") < number(ENGINE));
            assert_eq!(candidate(&policy("(none)")), None);
            assert_eq!(candidate(""), None);
        }
    }
}
