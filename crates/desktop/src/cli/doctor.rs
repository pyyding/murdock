use super::stack::print_json;
use anyhow::{Result, bail};
use murdock_core::brand::CLI;
use murdock_core::config::Config;
use murdock_core::forge::access::{self, Missing, Status};
use murdock_core::forge::expiry;
use murdock_core::git::Git;
use murdock_core::stack::Store;
use murdock_core::text::plural;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    Ok,
    Note,
    Broken,
}

#[derive(Debug, serde::Serialize)]
struct Check {
    name: &'static str,
    verdict: Verdict,
    says: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<String>,
}

#[derive(Default)]
struct Found(Vec<Check>);

impl Found {
    fn ok(&mut self, name: &'static str, says: impl Into<String>) {
        self.0.push(Check { name, verdict: Verdict::Ok, says: says.into(), fix: None });
    }
    fn note(&mut self, name: &'static str, says: impl Into<String>, fix: impl Into<String>) {
        self.0.push(Check { name, verdict: Verdict::Note, says: says.into(), fix: Some(fix.into()) });
    }
    fn broken(&mut self, name: &'static str, says: impl Into<String>, fix: impl Into<String>) {
        self.0.push(Check { name, verdict: Verdict::Broken, says: says.into(), fix: Some(fix.into()) });
    }
}

pub(super) fn doctor_cmd(args: &[String]) -> Result<()> {
    let mut found = Found::default();
    found.ok("version", format!("{CLI} {}", crate::version()));
    config(&mut found);
    let git = std::env::current_dir().ok().and_then(|d| Git::open(&d).ok());
    match &git {
        None => found.note("repository", "not inside one", "run this in a checkout to check it too"),
        Some(git) => {
            repository(&mut found, git);
            host(&mut found);
            stack(&mut found, git);
            reach(&mut found, git);
        }
    }
    machine(&mut found);

    let broken = found.0.iter().filter(|c| c.verdict == Verdict::Broken).count();
    if args.iter().any(|a| a == "--json") {
        print_json(&found.0)?;
    } else {
        for c in &found.0 {
            let mark = match c.verdict {
                Verdict::Ok => "✓",
                Verdict::Note => "·",
                Verdict::Broken => "✗",
            };
            println!("{mark} {:<11} {}", c.name, c.says);
            if let Some(fix) = &c.fix {
                println!("  {:<11} → {fix}", "");
            }
        }
    }
    if broken > 0 {
        bail!("{broken} thing{} to fix", plural(broken));
    }
    Ok(())
}

fn config(found: &mut Found) {
    match Config::load() {
        Err(e) => found.broken("config", format!("{e:#}"), "fix the file, or move it away to start over"),
        Ok(cfg) => {
            let n = cfg.connections().len();
            match n {
                0 => found.note("config", "no host connected", super::repositories::connect_hint(None)),
                _ => found.ok("config", format!("{n} connection{}", plural(n))),
            }
            for says in crate::keys::read(crate::keys::Os::current(), &cfg.keys).wrong {
                found.note("keys", says, "`[keys]` in the config; the names are in the app, on `?`");
            }
            for c in cfg.connections() {
                let id = c.id();
                if let Some(e) = expiry::expired(&id) {
                    found.broken(
                        "token",
                        format!("{} ({})", e.says(), e.said),
                        match e.why {
                            expiry::Why::Refused => super::repositories::renew_hint(&c),
                            expiry::Why::Lacks => {
                                format!(
                                    "give it that permission, then {}",
                                    super::repositories::renew_hint(&c)
                                )
                            }
                        },
                    );
                    continue;
                }
                let missing: Vec<String> = access::matrix(c.provider, &id, None)
                    .iter()
                    .filter_map(|(a, s)| match s {
                        Status::Missing(Missing::Refused(r)) if let Some(repo) = &r.repo => {
                            Some(format!("{} in {repo}", a.label()))
                        }
                        Status::Missing(_) => Some(a.label().to_string()),
                        _ => None,
                    })
                    .collect();
                if !missing.is_empty() {
                    found.note(
                        "token",
                        format!("{id}: may not {}", missing.join(", ")),
                        format!("`{CLI} auth {id}` names the scopes to add"),
                    );
                }
            }
        }
    }
}

fn repository(found: &mut Found, git: &Git) {
    let trunk = match git.trunk() {
        Ok(t) => t,
        Err(e) => {
            found.broken("trunk", format!("{e:#}"), "`git remote set-head origin --auto`");
            return;
        }
    };
    match git.branch_here() {
        Ok(b) => found.ok("branch", format!("{b}, trunk is {trunk}")),
        Err(e) => found.note("branch", format!("{e:#}"), "`git switch BRANCH`"),
    }
    if git.rebase_in_progress() {
        found.broken("rebase", "one is stopped halfway here", "`git rebase --continue`, or `--abort`");
    }
    match git.has_origin() {
        Ok(true) => {}
        _ => {
            found.note("origin", "this repository has none", "`git remote add origin URL` to push anywhere");
            return;
        }
    }
    match git.remote_heads("origin", &[&trunk]) {
        Err(e) => {
            let first = format!("{e:#}").lines().next().unwrap_or_default().to_string();
            found.broken(
                "origin",
                format!("does not answer: {first}"),
                "check the network, and `ssh -T` to the host",
            )
        }
        Ok(heads) => match heads.get(&trunk) {
            None => found.broken("origin", format!("has no {trunk}"), "`git remote set-head origin --auto`"),
            Some(tip) if git.rev_parse(&trunk).ok().as_ref() == Some(tip) => {
                found.ok("origin", format!("answers; {trunk} is up to date"))
            }
            Some(_) => found.note(
                "origin",
                format!("answers; {trunk} here is not where it is there"),
                format!("`{CLI} sync`"),
            ),
        },
    }
}

/// Reach's setup: the repository's problems, and Murdock's own packs.
fn reach(found: &mut Found, git: &Git) {
    let setup = murdock_core::intel::reach_setup::check(git.root());
    if setup.problems.is_empty() {
        found.ok("reach", "every pack and review file it reads is in use");
        return;
    }
    for p in &setup.problems {
        found.note("reach", p.says(), p.remedy(&setup.clone));
    }
}

fn host(found: &mut Found) {
    let s = match crate::session::connect() {
        Ok(s) => s,
        Err(e) => {
            found.note("host", format!("{e:#}"), super::repositories::connect_hint(None));
            return;
        }
    };
    if s.repo.is_local() {
        found.note(
            "host",
            "no connection reads this repository",
            "branches and local pull requests still work",
        );
        return;
    }
    match s.forge.list_open_prs() {
        Ok(prs) => found.ok(
            "host",
            format!(
                "{} reads {}: {} open pull request{}",
                s.forge.kind(),
                s.repo.full_name(),
                prs.len(),
                plural(prs.len())
            ),
        ),
        Err(e) => found.broken("host", format!("{e:#}"), format!("`{CLI} auth` says what the token may do")),
    }
}

fn stack(found: &mut Found, git: &Git) {
    let store = match Store::load(git) {
        Ok(s) => s,
        Err(e) => {
            found.broken(
                "stack",
                format!("{e:#}"),
                format!("`{CLI} history`, then `git update-ref` to a write that reads"),
            );
            return;
        }
    };
    let Ok(here) = git.local_branches() else { return };
    let trunk = git.trunk().unwrap_or_default();
    let gone: Vec<&str> = store.branches.keys().filter(|b| !here.contains(b)).map(String::as_str).collect();
    let orphans: Vec<&str> = store
        .branches
        .iter()
        .filter(|(b, t)| here.contains(b) && t.parent != trunk && !here.contains(&t.parent))
        .filter(|(_, t)| git.remote_tip("origin", &t.parent).is_none())
        .map(|(b, _)| b.as_str())
        .collect();
    let n = store.branches.len();
    found.ok("stack", format!("{n} branch{} tracked", if n == 1 { "" } else { "es" }));
    if !gone.is_empty() {
        found.note(
            "stack",
            format!("tracked, and no longer here: {}", gone.join(", ")),
            format!("`{CLI} untrack BRANCH`"),
        );
    }
    if !orphans.is_empty() {
        found.broken(
            "stack",
            format!("their parent is gone: {}", orphans.join(", ")),
            format!("`git switch BRANCH`, then `{CLI} track PARENT`"),
        );
    }
}

fn machine(found: &mut Found) {
    found.ok("tokens", format!("kept in {}", murdock_core::secrets::store()));
    #[cfg(unix)]
    if crate::window_is_up() {
        found.ok("window", "open here, and follows what commands change");
    } else {
        found.ok("window", "not open");
    }
    if let Some(path) = crate::logging::log_path() {
        found.ok("log", path.display().to_string());
    }
}
