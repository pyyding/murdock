//! Law: the tag another is compared with by itself is the nearest one behind it whose name counts the same thing, else
//! the nearest one behind it, else none. Behind is on a commit it sits on, and nearest is the fewest commits less.
//!
//! Source: `docs/ui-flow.md`, "Tags".
//! Domain: the histories of `oracle_tags_came.rs`, with names of five sorts.
//! Reference: every tag tried, one by one, over the history as it was made.
//! Production path: `session::tags::Tags::behind`, behind a tag's page and the command.
//! Prove it rejects: with the newest tag taken for the nearest one, a tag beside the line fails it.

mod oracle;
#[path = "oracle/tagged.rs"]
mod tagged;

use murdock_core::session::tags::Tags;
use proptest::prelude::*;
use tagged::{World, steps};

fn counts(name: &str) -> String {
    name.to_lowercase().chars().filter(char::is_ascii_lowercase).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: (oracle::config().cases / 16).max(64), ..oracle::config() })]
    #[test]
    fn the_tag_behind_is_the_nearest_of_its_sort(steps in steps()) {
        let world = World::new(&steps);
        let tags = Tags::read(&world.git, &[], None).unwrap();
        for (name, at) in &world.tags {
            let has = world.under(*at);
            let all: Vec<(&String, usize)> = world
                .tags
                .iter()
                .filter(|(_, on)| *on != at && has.contains(*on))
                .map(|(other, on)| (other, world.under(*on).len()))
                .collect();
            let same: Vec<_> = all.iter().filter(|(other, _)| counts(other) == counts(name)).copied().collect();
            let among = if same.is_empty() { all } else { same };
            let most = among.iter().map(|(_, many)| *many).max();
            let nearest: Vec<&String> =
                among.iter().filter(|(_, many)| Some(*many) == most).map(|(other, _)| *other).collect();
            let said = tags.behind(tags.tag(name).unwrap());
            match said {
                Some(said) => prop_assert!(nearest.iter().any(|n| *n == said), "{name}: {said}, not {nearest:?}"),
                None => prop_assert!(nearest.is_empty(), "{name}: none, not {nearest:?}"),
            }
        }
    }
}
