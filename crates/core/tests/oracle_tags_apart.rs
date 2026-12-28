//! Law: what is different between two tags is what git says it is. Each commit one has and the other has not is there
//! once, by itself or under the pull request it came in with, no other is, and what the other has more is counted. A
//! pull request is there whole only where all it brought is in the tag.
//!
//! Source: `docs/ui-flow.md`, "Tags".
//! Domain: the histories of `oracle_tags_came.rs`, any two tags of them.
//! Reference: `git rev-list`, and which pull requests brought each commit, noted as the history is made.
//! Production path: `session::tags::Tags::difference`, behind a tag's page and the command.
//! Prove it rejects: with the two sides turned round, a tag on a later commit than another fails it.

mod oracle;
#[path = "oracle/tagged.rs"]
mod tagged;

use std::collections::BTreeSet;
use std::process::Command;

use murdock_core::session::tags::{Other, Tags};
use proptest::prelude::*;
use tagged::{Step, World, steps};

fn apart(world: &World, this: &str, that: &str) -> BTreeSet<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(world.git.root())
        .args(["rev-list", &format!("refs/tags/{this}"), &format!("^refs/tags/{that}")])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect()
}

/// When a commit was put where it is, in Unix seconds.
fn committed_at(world: &World, id: &str) -> i64 {
    let mut git = Command::new("git");
    let out = git.args(["log", "-1", "--format=%ct", id]).current_dir(world.git.root()).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().parse().unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 16).max(64), ..oracle::config() })]
    #[test]
    fn what_two_tags_have_apart_is_what_git_says(
        mut steps in steps(),
        this in any::<prop::sample::Index>(),
        that in any::<prop::sample::Index>(),
    ) {
        // Two at the least.
        steps.extend([(0, 0), (1, 1)].map(|(line, name)| Step::Tag { line, back: 0, name }));
        let world = World::new(&steps);
        let names: Vec<&String> = world.tags.keys().collect();
        let (this, that) = (*this.get(&names), *that.get(&names));
        let tags = Tags::read(&world.git, &[], Some(world.merged.clone())).unwrap();
        let tag = tags.tag(this).unwrap();
        let said = tags.difference(&world.git, tag, Other::Tag(that.clone()), None).unwrap();
        let (more, lacks) = (apart(&world, this, that), apart(&world, that, this));
        prop_assert_eq!(said.lacks, lacks.len());

        let alone: Vec<String> = said.alone.iter().map(|c| c.sha.clone()).collect();
        prop_assert_eq!(said.alone_in_all, alone.len(), "few enough to be named");
        let (mut left, mut prs) = (more.clone(), BTreeSet::new());
        for id in &alone {
            prop_assert!(left.remove(id), "{id} is there twice, or is none of these");
            prop_assert!(tags.pr_of(id).is_none(), "{id} has a pull request");
        }
        for id in &left {
            let pr = tags.pr_of(id);
            prop_assert!(pr.is_some(), "{} is not said", id);
            prs.extend(pr.map(|pr| pr.id));
        }
        let of: Vec<u64> = said.prs.iter().map(|b| b.pr.id).collect();
        prop_assert_eq!(of.iter().copied().collect::<BTreeSet<_>>(), prs);
        prop_assert_eq!(of.iter().collect::<BTreeSet<_>>().len(), of.len(), "each once");
        let has = world.under(world.tags[this]);
        for b in &said.prs {
            prop_assert!(!b.whole || has.contains(&world.landed[&b.pr.id]), "#{} is not all there", b.pr.id);
            let own = left.iter().filter(|id| tags.pr_of(id).is_some_and(|pr| pr.id == b.pr.id));
            let put = own.map(|id| committed_at(&world, id)).max();
            prop_assert!(Some(b.at) <= put && b.at > 0, "#{} has the date of a commit of its own", b.pr.id);
        }
    }
}
