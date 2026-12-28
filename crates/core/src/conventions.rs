//! How a pull request's title and description are written: what `pr conventions` prints.

/// The rules of a repository that has none of its own.
pub const OURS: &str = include_str!("conventions.md");

/// The rules the repository, or the person for it, set up.
pub fn own(git: &crate::git::Git) -> Option<String> {
    let file = crate::setup::here::Here::read(git).ok()?.title_rules()?;
    std::fs::read_to_string(file).ok().filter(|t| !t.trim().is_empty())
}
