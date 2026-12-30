//! A connection's artifact adapter set up by the person's own agent: the prompt they copy, the steps
//! it leads to (the skill's own text), and the two changes to the settings those steps make.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::browser::Link;
use super::{AdapterConfig, for_connection, goes};
use crate::brand::{CLI, NAME};
use crate::config::home_short;
use crate::config::{Config, Connection};
use crate::forge::ProviderKind;
use crate::text::shell_arg;

const SKILL: &str = include_str!("../../../../skills/murdock-artifact-adapter/SKILL.md");

/// Where the files of `conn` go now, in words.
fn now(cfg: &Config, conn: &Connection, link: Option<&Link>) -> String {
    goes::of_connection(cfg, conn, link).says()
}

/// Whether `conn` can be given an adapter: its host takes no pictures itself, and the file has an
/// entry of it to write one in, which a token in the environment has not.
pub fn takes_one(conn: &Connection, from_env: bool) -> bool {
    conn.provider != ProviderKind::GitLab && !from_env
}

pub fn prompt(command: &str, connection: &str) -> String {
    format!(
        "Set up where {NAME} uploads pictures for my connection {connection}. Run `{command} artifact storage setup {}` \
         and follow the steps. Show me the plan and wait for my yes.",
        shell_arg(connection)
    )
}

/// Connection `id`, or the only one that could be given an adapter.
pub fn connection(cfg: &Config, id: Option<&str>) -> Result<Connection> {
    let all = cfg.configured();
    let names = || match all.iter().map(Connection::id).collect::<Vec<_>>() {
        names if names.is_empty() => "there is none yet: Settings adds one".to_string(),
        names => {
            format!("there is {}", crate::text::and(&names.iter().map(String::as_str).collect::<Vec<_>>()))
        }
    };
    let Some(id) = id else {
        let mut could = all.iter().filter(|c| takes_one(c, cfg.from_env(c)));
        return match (could.next(), could.next()) {
            (Some(one), None) => Ok(one.clone()),
            _ => bail!("name the connection, as in `{CLI} artifact storage setup NAME`: {}", names()),
        };
    };
    all.iter()
        .find(|c| c.id() == id)
        .cloned()
        .with_context(|| format!("no connection is called {id}: {}", names()))
}

fn programs() -> Result<PathBuf> {
    Ok(crate::brand::config_dir().with_context(crate::brand::no_home)?.join("artifacts"))
}

/// Where in `dir` the program an agent writes for `conn` goes: where it is now, else under a name no
/// other connection runs. Two can come to one name, as a connection can be renamed.
fn program(dir: &Path, cfg: &Config, conn: &Connection) -> PathBuf {
    if let Some(now) = written(dir, conn) {
        return now;
    }
    let name = file_name(&conn.id());
    let names = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name}-{n}")));
    names.map(|n| dir.join(n)).find(|p| !others_run(cfg, conn, p)).unwrap_or_else(|| dir.join(name))
}

/// The program in `dir` that `conn` runs, where its line is that path and nothing more.
fn written(dir: &Path, conn: &Connection) -> Option<PathBuf> {
    let Some(AdapterConfig::Run { run, .. }) = &conn.artifacts else { return None };
    let name = [home_short(dir), dir.display().to_string()]
        .iter()
        .find_map(|d| run.strip_prefix(d.as_str())?.strip_prefix('/').map(str::to_string))?;
    (!name.is_empty() && name == file_name(&name)).then(|| dir.join(name))
}

/// Whether a connection other than `conn` names `program` in what it runs, which is a shell's line:
/// the path may be quoted, start at `$HOME` and have arguments.
fn others_run(cfg: &Config, conn: &Connection, program: &Path) -> bool {
    let tail = program.components().rev().take(3).collect::<Vec<_>>();
    let tail: PathBuf = tail.into_iter().rev().collect();
    let tail = tail.display().to_string();
    let names = |run: &str| {
        run.match_indices(&tail)
            .any(|(at, _)| run[at + tail.len()..].chars().next().is_none_or(|c| !in_a_name(c)))
    };
    cfg.connections.iter().any(|c| {
        c.id() != conn.id() && matches!(&c.artifacts, Some(AdapterConfig::Run { run, .. }) if names(run))
    })
}

fn in_a_name(c: char) -> bool {
    c.is_alphanumeric() || "-_".contains(c)
}

fn file_name(connection: &str) -> String {
    connection.chars().map(|c| if in_a_name(c) { c } else { '-' }).collect()
}

/// What an agent is told: how `conn` stands, and the skill's steps with its names filled in.
pub fn steps(cfg: &Config, conn: &Connection, link: Option<&Link>, command: &str) -> Result<String> {
    let id = conn.id();
    let head =
        format!("{id}, a connection to {}\n  now      {}\n", conn.provider.label(), now(cfg, conn, link));
    if conn.provider == ProviderKind::GitLab {
        return Ok(head);
    }
    can_be_set(cfg, conn)?;
    let program = home_short(&program(&programs()?, cfg, conn));
    Ok(format!("{head}  program  {program}\n\n{}", skill_for(&id, &program, command)))
}

/// The skill's steps, with the names it leaves open filled in.
fn skill_for(id: &str, program: &str, command: &str) -> String {
    let body = SKILL.splitn(3, "---\n").nth(2).unwrap_or(SKILL).trim_start();
    body.replace("CONNECTION", &shell_arg(id))
        .replace("PROGRAM", program)
        .replace(&format!("{CLI} artifact storage"), &format!("{command} artifact storage"))
        .replace(&format!("{CLI} pr "), &format!("{command} pr "))
}

fn can_be_set(cfg: &Config, conn: &Connection) -> Result<()> {
    let id = conn.id();
    if conn.provider == ProviderKind::GitLab {
        bail!("{id} needs no adapter: GitLab takes pictures itself");
    }
    if !takes_one(conn, cfg.from_env(conn)) {
        bail!(
            "{id} is signed in by a token in the environment, so there is nowhere to keep this: add it in Settings first"
        );
    }
    Ok(())
}

/// A change to what `connection` uploads with: what it says before it is made, and the making.
#[derive(Debug)]
pub struct Change {
    conn: Connection,
    run: Option<String>,
    deletes: Option<PathBuf>,
    pub says: Vec<String>,
}

pub fn set(cfg: &Config, conn: &Connection, link: Option<&Link>, run: &str) -> Result<Option<Change>> {
    can_be_set(cfg, conn)?;
    if matches!(&conn.artifacts, Some(AdapterConfig::Run { run: now, identity: None }) if now == run) {
        return Ok(None);
    }
    let line = toml_edit::Value::from(run);
    let then = Connection {
        artifacts: Some(AdapterConfig::Run { run: run.into(), identity: None }),
        ..conn.clone()
    };
    let mut says = vec![
        format!("{}, in {}", conn.id(), settings_file()),
        format!("  now   {}", now(cfg, conn, link)),
        format!("  then  artifacts = {{ run = {line} }}"),
        format!("        {}", now(cfg, &then, link)),
    ];
    if goes::has_downloads(conn) && !goes::puts_in_downloads(&then, link) {
        says.push(format!(
            "An HTML artifact it does not take goes up as text. `{CLI} artifact storage downloads {} on` puts it in Downloads.",
            shell_arg(&conn.id())
        ));
    }
    says.extend(check_lost(conn));
    says.push("The program is started once first. If it does not answer, nothing is set.".into());
    Ok(Some(Change { conn: conn.clone(), run: Some(run.into()), deletes: None, says }))
}

/// What goes with the line `conn` has now, beside where pictures go.
fn check_lost(conn: &Connection) -> Option<String> {
    let (AdapterConfig::Run { identity, .. } | AdapterConfig::Socket { identity, .. }) =
        conn.artifacts.as_ref()?
    else {
        return None;
    };
    let who = identity.as_ref()?;
    Some(format!(
        "The check that pictures go up as `{who}` goes with the old line: `identity` in the settings sets it."
    ))
}

pub fn clear(cfg: &Config, conn: &Connection, link: Option<&Link>) -> Result<Option<Change>> {
    let Some(had) = &conn.artifacts else { return Ok(None) };
    let deletes = match had {
        AdapterConfig::Run { .. } => ours(&programs()?, cfg, conn),
        _ => None,
    };
    let then = Connection { artifacts: None, ..conn.clone() };
    let mut says = vec![
        format!("{}, in {}", conn.id(), settings_file()),
        format!("  now   {}", now(cfg, conn, link)),
        format!("  then  {}", now(cfg, &then, link)),
    ];
    match (&deletes, had) {
        (Some(p), _) => says.push(format!("Deletes the program {}.", home_short(p))),
        (None, AdapterConfig::Run { .. }) => says.push("The program itself is left alone.".into()),
        _ => {}
    }
    says.push(
        "Pictures already uploaded stay where they are, and pull requests keep their addresses.".into(),
    );
    Ok(Some(Change { conn: conn.clone(), run: None, deletes, says }))
}

fn settings_file() -> String {
    crate::config::default_path().map(|p| home_short(&p)).unwrap_or_default()
}

/// The program `conn` runs, where an agent wrote it there and no other connection runs it.
fn ours(dir: &Path, cfg: &Config, conn: &Connection) -> Option<PathBuf> {
    written(dir, conn).filter(|p| !others_run(cfg, conn, p) && p.is_file())
}

impl Change {
    pub fn make(&self) -> Result<()> {
        if let Some(run) = &self.run {
            let artifacts = Some(AdapterConfig::Run { run: run.clone(), identity: None });
            let new = Connection { artifacts, ..self.conn.clone() };
            let adapter = for_connection(&new).context("no adapter")?;
            let hello = adapter.hello().context("nothing was set, as the program did not answer")?;
            if !hello.can("put") {
                bail!(
                    "nothing was set: the program answered, but says it takes no pictures (`put` in `ops`)"
                );
            }
        }
        Config::write_artifacts(&self.conn.id(), self.run.as_deref())?;
        if let Some(program) = &self.deletes {
            std::fs::remove_file(program).with_context(|| format!("deleting {}", program.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/support/program.rs"]
pub(crate) mod program;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conn(provider: &str, artifacts: serde_json::Value) -> Connection {
        let mut conn = json!({"name": "work", "provider": provider});
        if !artifacts.is_null() {
            conn["artifacts"] = artifacts;
        }
        serde_json::from_value(conn).unwrap()
    }

    fn link(connection: &str) -> Link {
        serde_json::from_str(&format!(
            r#"{{"connection":"{connection}","account":{{"id":"{{a1}}","name":"Astrid Holm"}}}}"#
        ))
        .unwrap()
    }

    fn cfg(text: &str) -> Config {
        Config::parse(text).unwrap()
    }

    const TWO: &str = "[[connections]]\nname = \"work\"\nprovider = \"bitbucket\"\n\
                       [[connections]]\nname = \"my tools\"\nprovider = \"gitlab\"\n";

    #[test]
    fn a_connection_says_where_its_files_go() {
        let says = |provider, artifacts, link: Option<Link>| {
            now(&Config::default(), &conn(provider, artifacts), link.as_ref())
        };
        for elsewhere in [None, Some(link("home"))] {
            assert!(says("bitbucket", json!(null), elsewhere.clone()).contains("repository's Downloads"));
            assert_eq!(says("github", json!(null), elsewhere), "No place set up yet.");
        }
        assert!(says("gitlab", json!(null), None).contains("GitLab takes"));
        let work = |artifacts| says("bitbucket", artifacts, Some(link("work")));
        let browser = "Your own place: the browser, signed in as Astrid Holm.";
        assert_eq!((work(json!(null)).as_str(), work(json!("browser")).as_str()), (browser, browser));
        assert_eq!(work(json!({"run": "up shots"})), "Your own place: `up shots`.");
        assert_eq!(work(json!({"socket": "/run/up"})), "Your own place: `/run/up`.");
        assert!(work(json!("none")).starts_with("Off. "));
    }

    /// Setting a place up takes Downloads away, so the plan says so, and how to have both.
    #[test]
    fn the_plan_of_a_place_says_what_becomes_of_downloads() {
        let cfg = cfg(TWO);
        let plan = |conn: &Connection| set(&cfg, conn, None, "up").unwrap().unwrap().says.join("\n");
        let work = connection(&cfg, Some("work")).unwrap();
        let said = plan(&work);
        assert!(
            said.contains("go to the repository's Downloads.")
                && said.contains("artifact storage downloads work on"),
            "{said}"
        );
        let both = plan(&Connection { downloads: Some(true), ..work });
        assert!(
            both.contains("Files it cannot take go to Downloads") && !both.contains("goes up as text"),
            "{both}"
        );
    }

    #[test]
    fn the_only_connection_that_can_be_set_needs_no_name() {
        assert_eq!(connection(&cfg(TWO), None).unwrap().id(), "work");
        let three = format!("{TWO}[[connections]]\nprovider = \"github\"\n");
        let said = connection(&cfg(&three), None).unwrap_err().to_string();
        assert!(said.contains("work, my tools and github"), "{said}");
        let said = connection(&cfg(TWO), Some("gone")).unwrap_err().to_string();
        assert!(said.contains("gone: there is work and my tools"), "{said}");
        assert!(connection(&cfg(""), None).unwrap_err().to_string().contains("none yet"));
    }

    #[test]
    fn the_steps_are_the_skills_with_every_name_filled_in() {
        let said = skill_for("my work", "~/up", "/opt/app");
        assert!(said.contains("/opt/app artifact storage set 'my work' '~/up'"), "{said}");
        for left in ["CONNECTION", "PROGRAM", "`murdock artifact storage", "name: murdock"] {
            assert!(!said.contains(left), "{left}");
        }
        assert!(said.contains(script()), "the program is whole");
    }

    #[test]
    fn gitlab_is_told_it_needs_nothing_and_no_steps() {
        let cfg = cfg(TWO);
        let gitlab = connection(&cfg, Some("my tools")).unwrap();
        let said = steps(&cfg, &gitlab, None, CLI).unwrap();
        assert!(said.contains("Nothing to set up") && said.lines().count() == 2, "{said}");
        assert!(set(&cfg, &gitlab, None, "up").is_err());
    }

    #[test]
    fn a_connection_the_environment_signs_in_is_not_set() {
        let mut cfg = cfg(TWO);
        cfg.env_tokens.insert(ProviderKind::GitHub, "ghp".into());
        let github = connection(&cfg, Some("github")).unwrap();
        assert!(steps(&cfg, &github, None, CLI).unwrap_err().to_string().contains("environment"));
        assert!(set(&cfg, &github, None, "up").is_err());
        assert_eq!(connection(&cfg, None).unwrap().id(), "work");
    }

    #[test]
    fn a_program_is_one_file_whatever_the_connection_is_called() {
        for odd in ["../../up", "a b/c", "$(rm)", "é", ".."] {
            let path = Path::new("/d").join(file_name(odd));
            assert_eq!(path.parent(), Some(Path::new("/d")), "{odd}");
            assert_eq!(path.file_name().unwrap().to_str(), Some(file_name(odd).as_str()), "{odd}");
        }
        assert_eq!((file_name("my work"), file_name("work")), ("my-work".into(), "work".into()));
    }

    fn runs(lines: &[(&str, &str)]) -> Config {
        let of = |(name, run): &(&str, &str)| {
            let artifacts =
                if run.is_empty() { String::new() } else { format!("artifacts = {{ run = '''{run}''' }}\n") };
            format!("[[connections]]\nname = \"{name}\"\nprovider = \"bitbucket\"\n{artifacts}")
        };
        cfg(&lines.iter().map(of).collect::<String>())
    }

    /// Each connection's program is its own, also where two names come to one or one was renamed.
    #[test]
    fn no_connection_is_given_a_program_another_one_runs() {
        let dir = Path::new("/d/app/artifacts");
        let at = |lines: &[(&str, &str)], i: usize| {
            let cfg = runs(lines);
            let path = program(dir, &cfg, &cfg.connections[i]);
            path.strip_prefix(dir).unwrap().display().to_string()
        };
        assert_eq!(at(&[("my work", "")], 0), "my-work");
        assert_eq!(at(&[("my work", "/d/app/artifacts/my-work"), ("my-work", "")], 1), "my-work-2");
        assert_eq!(at(&[("acme", "/d/app/artifacts/work"), ("work", "")], 1), "work-2");
        assert_eq!(
            at(&[("acme", "/d/app/artifacts/work"), ("work", "")], 0),
            "work",
            "renamed, it keeps its own"
        );
        assert_eq!(at(&[("a", "/d/app/artifacts/work-old"), ("work", "")], 1), "work");
        assert_eq!(at(&[("work", "~/bin/up")], 0), "work", "somebody's own program is not written over");
    }

    #[test]
    fn a_program_is_deleted_only_where_no_other_line_names_it() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("app/artifacts");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("work");
        std::fs::write(&file, "").unwrap();
        let own = file.display().to_string();
        let goes = |mine: &str, other: &str| {
            let cfg = runs(&[("work", mine), ("home", other)]);
            ours(&dir, &cfg, &cfg.connections[0])
        };
        assert_eq!(goes(&own, ""), Some(file.clone()));
        assert_eq!(goes(&own, "~/bin/up"), Some(file.clone()));
        let others =
            [own.clone(), format!("{own} shots"), format!("'{own}'"), "\"$X\"/app/artifacts/work a".into()];
        for other in others {
            assert_eq!(goes(&own, &other), None, "{other}");
        }
        for mine in ["~/bin/up".to_string(), format!("{own} shots"), format!("{own}/../x")] {
            assert_eq!(goes(&mine, ""), None, "{mine}");
        }
        std::fs::remove_file(&file).unwrap();
        assert_eq!(goes(&own, ""), None);
    }

    #[test]
    fn the_plan_says_that_the_check_of_who_uploads_goes() {
        let lost = |artifacts| check_lost(&conn("bitbucket", artifacts));
        assert!(lost(json!({"run": "up", "identity": "{a1}"})).unwrap().contains("`{a1}`"));
        assert!(lost(json!({"socket": "/run/up", "identity": "{a1}"})).is_some());
        assert_eq!(lost(json!({"run": "up"})), None);
        assert_eq!(lost(json!(null)), None);
    }

    #[test]
    fn a_line_on_a_gitlab_connection_is_taken_away_like_any_other() {
        let cfg = cfg(&TWO.replace("\"gitlab\"\n", "\"gitlab\"\nartifacts = \"none\"\n"));
        let gitlab = connection(&cfg, Some("my tools")).unwrap();
        assert!(clear(&cfg, &gitlab, None).unwrap().is_some());
    }

    fn script() -> &'static str {
        SKILL.split("```python\n").nth(1).unwrap().split("```").next().unwrap()
    }

    #[test]
    fn the_public_pages_have_the_skills_program_and_the_prompt() {
        let page = include_str!("../../../../site/src/content/docs/artifact-adapters.md");
        assert!(page.contains(script()));
        assert!(page.contains(&format!("\n{}\n```", prompt(CLI, "work"))), "{}", prompt(CLI, "work"));
        let page = include_str!("../../../../site/src/content/docs/bitbucket/images-in-pull-requests.md");
        assert!(page.contains(&format!("\n{}\n```", prompt(CLI, "work"))));
    }

    /// The skill's program, as an agent would save it, with a stand-in for `aws` that keeps what it is given.
    #[cfg(unix)]
    mod program_in_the_skill {
        use super::super::super::protocol::{Hello, Kind, Refused, Scope, data_of, put, request};
        use super::super::super::transport::Transport;
        use super::super::program::write_program;
        use super::script;
        use std::time::Duration;

        struct Here(tempfile::TempDir);

        impl Here {
            fn new(aws: &str, address: bool) -> Here {
                let here = Here(tempfile::tempdir().unwrap());
                let at = here.0.path().join("aws").display().to_string();
                write_program(
                    &here.0.path().join("aws"),
                    &format!("#!/bin/sh\ncd '{}'\n{aws}\n", here.0.path().display()),
                );
                let mut program = script().replace("\"aws\"", &format!("{at:?}"));
                if !address {
                    let line = program.lines().find(|l| l.starts_with("ADDRESS")).unwrap().to_string();
                    program = program.replace(&line, "ADDRESS = \"\"");
                }
                write_program(&here.0.path().join("up"), &program);
                here
            }
            fn call(&self, ask: &serde_json::Value) -> anyhow::Result<serde_json::Value> {
                let up = Transport::Command(self.0.path().join("up").display().to_string());
                up.call(ask, Duration::from_secs(20))
            }
            fn put(&self, name: &str, kind: &str) -> anyhow::Result<String> {
                let v = self.call(&put("put", &Scope::default(), name, kind, b"\x89PNG\n\0bytes"))?;
                Ok(v["href"].as_str().unwrap().to_string())
            }
        }

        const KEEPS: &str = "case \"$*\" in *\"cp s3://\"*) cat kept ;; *presign*) echo https://signed/x?a=1\\&b=2 ;; \
                             *) cat > kept; echo \"$@\" > asked ;; esac";

        #[test]
        fn it_uploads_the_bytes_to_an_address_nobody_guesses_and_reads_them_back() {
            let here = Here::new(KEEPS, true);
            let hello = here.call(&request("hello", serde_json::json!({}))).unwrap();
            let hello: Hello = serde_json::from_value(hello).unwrap();
            assert!(hello.can("put") && hello.can("get"));
            let [a, b] = ["After one.png", "After one.png"].map(|n| here.put(n, "image/png").unwrap());
            assert_ne!(a, b);
            assert!(
                a.starts_with("https://foghorn-pr-artifacts.s3.eu-west-1.amazonaws.com/pull-requests/"),
                "{a}"
            );
            assert!(a.ends_with("/After%20one.png"), "{a}");
            assert_eq!(std::fs::read(here.0.path().join("kept")).unwrap(), b"\x89PNG\n\0bytes");
            assert!(std::fs::read_to_string(here.0.path().join("asked")).unwrap().contains("image/png"));
            assert!(hello.serves(&a), "{a}");
            let back = here.call(&request("get", serde_json::json!({"url": a}))).unwrap();
            assert_eq!(
                (data_of(&back).unwrap(), &back["type"]),
                (b"\x89PNG\n\0bytes".to_vec(), &"image/png".into())
            );
        }

        #[test]
        fn it_signs_the_address_where_the_bucket_is_private() {
            assert_eq!(
                Here::new(KEEPS, false).put("a.png", "image/png").unwrap(),
                "https://signed/x?a=1&b=2"
            );
        }

        #[test]
        fn it_takes_no_page_and_says_why_an_upload_failed() {
            let kind = |e: &anyhow::Error| Refused::kind_of(e);
            let page = Here::new(KEEPS, true).put("a.html", "text/html").unwrap_err();
            assert_eq!(kind(&page), Kind::Unsupported);
            let denied =
                Here::new("cat >/dev/null; echo; echo An error occurred '(AccessDenied)' >&2; exit 1", true);
            let e = denied.put("a.png", "image/png").unwrap_err();
            assert_eq!((kind(&e), e.to_string().as_str()), (Kind::Other, "An error occurred (AccessDenied)"));
            for out in [
                "Unable to locate credentials. You can configure credentials by running aws configure.",
                "Error loading SSO Token: Token for corp does not exist",
                "An error occurred (ExpiredToken) when calling the PutObject operation: The provided token has expired.",
                "Your session has expired. Please reauthenticate using aws login.",
            ] {
                let e = Here::new(&format!("cat >/dev/null; echo '{out}' >&2; exit 255"), true);
                assert_eq!(kind(&e.put("a.png", "image/png").unwrap_err()), Kind::SignedOut, "{out}");
            }
            let gone = Here::new(KEEPS, true);
            std::fs::remove_file(gone.0.path().join("aws")).unwrap();
            let e = gone.put("a.png", "image/png").unwrap_err().to_string();
            assert!(e.contains("is not on this computer"), "{e}");
        }
    }
}
