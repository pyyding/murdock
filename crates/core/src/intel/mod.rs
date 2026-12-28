//! Code intelligence: what a change touches, and what elsewhere in the repository mentions it.
//!
//! `docs/code-intelligence.md` is normative. The short version: tree-sitter reads structure,
//! nothing here resolves a name to a declaration the way a compiler does, and every answer
//! says which of the two it is. A diff tells you a method changed; this module tells you the
//! nine other files that call it, none of which the diff shows.

pub mod causes;
pub mod click;
pub mod deps;
pub mod entrypoints;
pub mod exact;
pub mod facts;
pub mod framework;
pub mod impact;
pub mod imports;
pub mod index;
pub mod lang;
pub mod listed;
mod meant;
pub mod nothing;
pub mod pack;
pub mod pack_source;
#[doc(hidden)]
pub mod parity;
pub mod peek;
pub mod reach_labels;
pub mod reach_setup;
pub mod ready;
pub mod rows;
pub mod scope;
pub mod shortcuts;
pub(crate) mod slow;
pub mod symbols;
pub mod taught;
pub mod tree;
pub mod word;
pub mod words;

pub use impact::{Impact, Touched, impact};
pub use index::{Index, Mention};
pub use lang::{Lang, MAX_BYTES};
pub use peek::{Peeked, peek};
pub use symbols::{Kind, Parsed, Symbol};
