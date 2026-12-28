//! Law: the pull request a commit is said to have come in with is never a wrong one, and what the host says one landed
//! as is always known to be its own.
//!
//! Source: `docs/ui-flow.md`, "Tags": what is not certain has no pull request.
//! Domain: one to some twenty steps of a history: commits on any line, lines off lines, lines that catch up, and each
//! merged into any other as a merge, a squash, a rebase, a fast-forward, a squash that is merged, or by hand with no
//! pull request. One in five pull requests is one the host was not asked about.
//! Reference: which pull requests brought each commit, noted as the history is made.
//! Production path: `session::tags::Tags`, behind the list of tags, a tag's page and the command.
//! Prove it rejects: with a rebase told by its titles alone, and not by when its commits were put there, the copies of
//! one the host was not asked about are given to the next.

mod oracle;
#[path = "oracle/tagged.rs"]
mod tagged;

use murdock_core::git::same_commit;
use murdock_core::session::tags::Tags;
use proptest::prelude::*;
use tagged::{World, steps};

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 16).max(64), ..oracle::config() })]
    #[test]
    fn a_commit_is_never_given_to_a_pull_request_that_did_not_bring_it(steps in steps()) {
        let world = World::new(&steps);
        let tips: Vec<&str> = world.lines.iter().map(|at| world.ids[*at].as_str()).collect();
        let tags = Tags::read(&world.git, &tips, Some(world.merged.clone())).unwrap();
        let prs = &world.merged.prs;
        for (at, id) in world.ids.iter().enumerate() {
            let said = tags.pr_of(id).map(|pr| pr.id);
            let by = &world.commits[at].by;
            prop_assert!(said.is_none_or(|pr| by.contains(&pr)), "commit {at} is said to be of {said:?}, not {by:?}");
            let is = |name: &Option<String>| name.as_ref().is_some_and(|name| same_commit(name, id));
            let landed = prs.iter().filter(|pr| is(&pr.merge_commit) || is(&pr.joined_by)).count();
            prop_assert!(landed != 1 || said.is_some(), "commit {at} is where one landed, and is nobody's");
        }
    }
}
