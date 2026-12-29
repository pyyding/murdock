//! Brings the accounts, repositories and settings of one of a person's computers to another, over Tailscale.
//!
//! The new computer asks and shows a number, the old one shows the same number and waits for a yes, and then
//! answers once, to the computer that asked. This is the only answer of the app that carries a token
//! (`docs/multi-machine.md`).

mod ask;
mod desk;
mod door;
mod here;
mod setup;

pub use ask::{Answers, Asking, Ended, answers};
pub use desk::{Asked, Desk, LASTS};
pub use door::{Door, Sender, Shut};
pub use here::{
    find_clones, find_clones_in, goes_from_here, no_store_here, plan_here, save_here, setup_of_here,
};
pub use setup::{Found, Line, Opens, Plan, Setup, Store, ThemeFile, Tokens, goes, join, plan, save};

use serde::{Deserialize, Serialize};

/// Beside `serve`'s, which other computers and phones may be paired with.
pub const PORT: u16 = 7458;

/// Of the routes here and of what they carry.
pub const VERSION: u32 = 1;

const HELLO: &str = "/v1/bring";
const ASK: &str = "/v1/bring/ask";
const TAKE: &str = "/v1/bring/take";
const DONE: &str = "/v1/bring/done";

/// A token on its way. It prints as nothing.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}

#[derive(Serialize, Deserialize)]
struct Hello {
    bring: u32,
}

#[derive(Serialize, Deserialize)]
struct Ask {
    bring: u32,
    key_hash: String,
    number: String,
}

#[derive(Serialize, Deserialize)]
struct Take {
    key: Secret,
}

/// Four digits, from the system's random source.
fn number() -> String {
    // The low 62 bits of a v4 are random.
    let random = uuid::Uuid::new_v4().as_u128() as u64 & (u64::MAX >> 2);
    format!("{:04}", random % 10_000)
}

fn is_number(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests;
