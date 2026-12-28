use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use murdock_core::brand::{self, CLI, ENV_PREFIX, ID, NAME};
use murdock_core::git::{Git, remote_address, scan};
use murdock_core::intel::framework;
use murdock_core::text::shell_arg;

const HOW: &str = include_str!("map.md");
const QUESTION: &str = include_str!("check.md");

/// Folders down from where it is run that repositories are looked for in.
const DEPTH: usize = 3;

pub fn run(args: &[String]) -> Result<()> {
    let to = match args {
        [] => brand::home().context("no home folder: say where with --to FOLDER")?.join(format!("{ID}-map")),
        [flag, folder] if flag == "--to" => std::path::absolute(folder)?,
        _ => bail!("usage: {CLI} reach map [--to FOLDER], in the folder that holds the repositories"),
    };
    let here = std::env::current_dir().context("reading the working directory")?;
    print!("{}", map(&here, &to, brand::home().as_deref())?);
    Ok(())
}

/// Writes the question into `to` and answers what an agent does to map the repositories under `here`.
fn map(here: &Path, to: &Path, home: Option<&Path>) -> Result<String> {
    let (to, home) = (&real(to), home.map(real));
    if let Some(inside) = scan::checkout_at(to) {
        bail!(
            "{} is inside the repository {}: the map belongs outside every one",
            to.display(),
            inside.path.display()
        );
    }
    let question = to.join("check.md");
    let ours = |had: String| had.lines().next() == QUESTION.lines().next();
    if question.exists() && !std::fs::read_to_string(&question).is_ok_and(ours) {
        bail!("{} is not one this command wrote: say another folder with --to", question.display());
    }
    // A clone comes before its worktrees; one known only by its worktrees is still a repository.
    let mut found: Vec<scan::Checkout> = Vec::new();
    for c in scan::scan(here, DEPTH) {
        if !c.worktree || !found.iter().any(|f| f.repo.same(&c.repo)) {
            found.push(c);
        }
    }
    if found.is_empty() {
        bail!("no repository in {} or up to {DEPTH} folders down: run this where they are", here.display());
    }
    let mut out = format!("Repositories in {}:\n\n", here.display());
    for c in &found {
        let folder = c.path.strip_prefix(here).unwrap_or(&c.path);
        let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
        out += &format!(
            "- {}\n",
            line(&c.path, folder).unwrap_or_else(|e| format!("{}: not read: {e:#}", folder.display()))
        );
    }
    std::fs::create_dir_all(to.join("frameworks")).with_context(|| to.display().to_string())?;
    let shown = shown(to, home.as_deref());
    let own: Vec<String> = home
        .iter()
        .map(PathBuf::as_path)
        .chain([here])
        .map(|p| format!("-e {}", shell_arg(&p.display().to_string())))
        .collect();
    let said = |words: &str| {
        let line = format!(
            "When a change touches what others get from this repository (a route, a field, a parameter), follow \
             {shown}/check.md before you call it done: it says which of our apps use it."
        );
        words
            .replace("{MAP}", &shell_arg(&to.display().to_string()))
            .replace("{OWN}", &own.join(" "))
            .replace("{LINE}", &line)
            .replace("{SHOWN}", &shown)
            .replace("{PREFIX}", ENV_PREFIX)
            .replace("{NAME}", NAME)
            .replace("{CLI}", CLI)
    };
    std::fs::write(&question, said(QUESTION)).with_context(|| question.display().to_string())?;
    out += &format!(
        "\n{} is made, and check.md is in it: how an agent answers the question. The rest is yours.\n\n{}",
        to.display(),
        said(HOW)
    );
    Ok(out)
}

/// `to` with every link and `..` in it followed, also where its last folders are not made yet.
fn real(to: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in to.components() {
        match part {
            Component::ParentDir => _ = out.pop(),
            part => out.push(part),
        }
        out = out.canonicalize().unwrap_or(out);
    }
    out
}

/// `~/…` where it can be: the line an agent hands over is for other computers too.
fn shown(to: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| to.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => to.display().to_string(),
    }
}

/// `github.com/acme/shop, main 6f5e4d3c2b1a of 2026-01-30, in shop/; packs: express`.
fn line(path: &Path, folder: &Path) -> Result<String> {
    let git = Git::open(path)?;
    let name = git.origin_url()?.as_deref().and_then(remote_address);
    let name = name.unwrap_or_else(|| "no address: call it by its folder".into());
    let trunk = git.trunk()?;
    let (rev, day) = [format!("refs/remotes/origin/{trunk}"), format!("refs/heads/{trunk}")]
        .iter()
        .find_map(|r| Some((git.rev_parse(r).ok()?, git.commit_date(r).ok()?)))
        .with_context(|| format!("its main branch {trunk} has no commit here"))?;
    let packs = framework::load(path);
    let packs: Vec<&str> = packs.applied.iter().map(|a| a.framework.manifest.name.as_str()).collect();
    let packs =
        if packs.is_empty() { "no pack applies".into() } else { format!("packs: {}", packs.join(", ")) };
    let packs = match git.rev_parse("HEAD") {
        Ok(head) if head == rev => packs,
        _ => format!("{packs} (read from what is checked out, which is another commit)"),
    };
    let day = day.get(..10).unwrap_or_default();
    Ok(format!(
        "{name}, {trunk} {} of {day}, in {}/; {packs}",
        rev.get(..12).unwrap_or(&rev),
        folder.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn git(dir: &Path, args: &[&str]) {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args);
        assert!(cmd.output().unwrap().status.success(), "git {args:?}");
    }

    fn repository(dir: &Path, origin: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("package.json"), "{\"dependencies\": {\"express\": \"4\"}}").unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "one"]);
        if let Some(url) = origin {
            git(dir, &["remote", "add", "origin", url]);
        }
    }

    fn files(dir: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            match entry.is_dir() {
                true => files(&entry, found),
                false => _ = found.insert(entry.clone(), std::fs::read(&entry).unwrap()),
            }
        }
    }

    #[test]
    fn a_map_names_repositories_by_address_and_writes_in_none() {
        let tmp = tempfile::tempdir().unwrap();
        let (code, home) = (tmp.path().join("code"), tmp.path().join("home"));
        repository(&code.join("orders"), Some("https://someone:s3cret@git.acme.com:8443/team/orders.git"));
        repository(&code.join("apps/shop"), Some("git@github.com:acme/shop.git"));
        repository(&code.join("notes"), None);
        std::fs::create_dir_all(code.join("empty")).unwrap();
        git(&code.join("empty"), &["init", "-q", "-b", "main"]);
        let mut before = BTreeMap::new();
        files(&code, &mut before);

        let to = home.join("a-map");
        let said = map(&code, &to, Some(&home)).unwrap();
        assert!(said.contains("- git.acme.com/team/orders, main "), "{said}");
        assert!(said.contains("in orders/; packs: express"), "{said}");
        assert!(said.contains("- github.com/acme/shop, main "), "{said}");
        assert!(said.contains("- no address: call it by its folder, main "), "{said}");
        assert!(said.contains("- empty: not read: "), "{said}");
        assert!(!said.contains("s3cret") && !said.contains("someone:"), "{said}");
        assert!(said.contains("follow ~/a-map/check.md before"), "{said}");
        assert!(!said.contains("{MAP}") && !said.contains("{CLI}") && !said.contains("{LINE}"), "{said}");

        let question = std::fs::read_to_string(to.join("check.md")).unwrap();
        assert!(!question.contains(&*tmp.path().to_string_lossy()), "{question}");
        assert!(!question.contains("{CLI}") && !question.contains("{NAME}"), "{question}");
        let mut after = BTreeMap::new();
        files(&code, &mut after);
        assert_eq!(before, after);
    }

    #[test]
    fn a_map_is_kept_outside_every_repository() {
        let tmp = tempfile::tempdir().unwrap();
        repository(&tmp.path().join("shop"), None);
        let why = map(tmp.path(), &tmp.path().join("shop/docs/a-map"), None).unwrap_err().to_string();
        assert!(why.contains("inside the repository"), "{why}");
        assert!(!tmp.path().join("shop/docs").exists());
        let why = map(&tmp.path().join("nothing"), &tmp.path().join("a-map"), None).unwrap_err().to_string();
        assert!(why.contains("no repository"), "{why}");
    }

    #[test]
    fn a_repository_known_only_by_its_worktrees_is_listed_once() {
        let tmp = tempfile::tempdir().unwrap();
        let code = tmp.path().join("code");
        repository(&code.join("shop"), Some("git@github.com:acme/shop.git"));
        git(&code.join("shop"), &["worktree", "add", "-q", "-b", "more", "../shop-more"]);
        repository(&tmp.path().join("bare"), Some("git@github.com:acme/orders.git"));
        for name in ["a", "b"] {
            let to = code.join("orders").join(name).display().to_string();
            git(&tmp.path().join("bare"), &["worktree", "add", "-q", "-b", name, &to]);
        }
        let said = map(&code, &tmp.path().join("a-map"), None).unwrap();
        assert_eq!(said.matches("- github.com/acme/shop,").count(), 1, "{said}");
        assert_eq!(said.matches("- github.com/acme/orders,").count(), 1, "{said}");
        assert!(said.contains("in shop/"), "{said}");
    }

    #[test]
    fn a_map_folder_is_where_it_really_is() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let shop = home.join("code/shop");
        repository(&shop, None);
        map(&shop, &shop.join("../../our map"), Some(&home)).unwrap();
        let said = map(&shop, &shop.join("../../our map"), Some(&home)).unwrap();
        assert!(said.contains("follow ~/our map/check.md before"), "{said}");
        assert!(said.contains("our map'/map.md"), "a path with a space is quoted: {said}");

        std::os::unix::fs::symlink(&shop, home.join("elsewhere")).unwrap();
        let why = map(&shop, &home.join("elsewhere/a-map"), Some(&home)).unwrap_err().to_string();
        assert!(why.contains("inside the repository"), "{why}");
        assert!(!shop.join("a-map").exists());
    }

    #[test]
    fn a_check_file_of_somebody_else_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        repository(&tmp.path().join("shop"), None);
        let notes = tmp.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        std::fs::write(notes.join("check.md"), "# Mine\n").unwrap();
        let why = map(&tmp.path().join("shop"), &notes, None).unwrap_err().to_string();
        assert!(why.contains("check.md"), "{why}");
        assert_eq!(std::fs::read_to_string(notes.join("check.md")).unwrap(), "# Mine\n");
    }

    #[test]
    fn packs_read_from_other_work_say_so() {
        let tmp = tempfile::tempdir().unwrap();
        let shop = tmp.path().join("shop");
        repository(&shop, None);
        let to = tmp.path().join("a-map");
        assert!(!map(&shop, &to, None).unwrap().contains("another commit)"));
        git(&shop, &["checkout", "-q", "-b", "old"]);
        git(&shop, &["commit", "-q", "--allow-empty", "-m", "two"]);
        assert!(map(&shop, &to, None).unwrap().contains("another commit)"));
    }
}
