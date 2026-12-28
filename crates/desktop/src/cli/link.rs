use anyhow::{Result, anyhow, bail};
use murdock_core::brand::CLI;
use murdock_core::link::{self, Which};
use murdock_core::session::{Named, Session, pull_request_number};
use murdock_core::stack::{Store, local_pr};

use super::change::wants;
use super::stack::{print_json, said};
use crate::session::connect;

#[derive(serde::Serialize)]
struct Linked {
    title: String,
    link: String,
    pr: Option<u64>,
    branch: String,
    url: Option<String>,
}

impl Linked {
    fn markdown(&self) -> String {
        let mut title = String::new();
        for c in self.title.chars() {
            if r"\`*_[]<>".contains(c) {
                title.push('\\');
            }
            title.push(if c.is_control() { ' ' } else { c });
        }
        format!("[{title}]({})", self.link)
    }
}

/// A pull request by its number or its branch, or a local one by its branch.
fn linked(s: &Session, word: &str) -> Result<Linked> {
    let id = match pull_request_number(word.strip_prefix('#').unwrap_or(word)) {
        Some(id) => id,
        None => match s.named(word)? {
            Named::Pr(id) => id,
            Named::Branch => return local(s, word),
            Named::Trunk => bail!("{word} is the trunk: name a pull request or its branch"),
            Named::Nothing => bail!(
                "no pull request and no branch here is called {word}: `{CLI} local` and `{CLI} prs` list them"
            ),
        },
    };
    let pr = said(s.pr_or_last(id)?);
    let link = s.place.url(&Which::Number(id));
    Ok(Linked { title: pr.title, link, pr: Some(id), branch: pr.source_branch, url: pr.url })
}

fn local(s: &Session, branch: &str) -> Result<Linked> {
    let git = s.git()?;
    let store = Store::load(git)?;
    let parent = store.get(branch).map(|t| t.parent.clone());
    let title = local_pr(git, &store, branch, parent.as_deref())?.title;
    let link = s.place.url(&Which::Branch(branch.to_string()));
    Ok(Linked { title, link, pr: None, branch: branch.to_string(), url: None })
}

/// The link of what `open` was given, where that is a pull request or a branch, here or on the host.
pub(super) fn link_of(word: &str) -> Option<Result<String>> {
    let s = connect().ok()?;
    match pull_request_number(word.strip_prefix('#').unwrap_or(word)) {
        Some(_) if s.repo.is_local() => Some(Err(anyhow!(
            "{} is on no host, so its pull requests have no number: name a branch",
            s.repo.repo
        ))),
        Some(id) => Some(Ok(s.place.url(&Which::Number(id)))),
        None => match s.named(word) {
            Ok(Named::Nothing) | Err(_) => None,
            Ok(_) => Some(linked(&s, word).map(|one| one.link)),
        },
    }
}

pub(super) fn link_cmd(args: &[String]) -> Result<()> {
    let s = connect()?;
    let mut words: Vec<String> = args.iter().filter(|a| !a.starts_with("--")).cloned().collect();
    if words.is_empty() {
        words.push(s.git()?.branch_here()?);
    }
    let mut all = words.iter().map(|word| linked(&s, word)).collect::<Result<Vec<_>>>()?;
    if wants(args, "--web") {
        all.iter_mut().for_each(|one| one.link = link::web(&one.link));
    }
    if wants(args, "--json") {
        return print_json(&all);
    }
    for one in &all {
        println!("{}", if wants(args, "--markdown") { one.markdown() } else { one.link.clone() });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_stays_inside_its_brackets() {
        let one = |title: &str| Linked {
            title: title.into(),
            link: "x".into(),
            pr: None,
            branch: String::new(),
            url: None,
        };
        assert_eq!(one("Fix [a](b)\nand `c`").markdown(), r"[Fix \[a\](b) and \`c\`](x)");
        assert_eq!(one("Plain, é").markdown(), "[Plain, é](x)");
    }
}
