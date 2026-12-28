#[cfg(test)]
mod kept;
#[cfg(test)]
mod shapes;
pub(super) mod table;
#[cfg(test)]
mod tests;

use crate::brand::{CLI, NAME};

pub fn routes() -> Vec<&'static str> {
    let tables = super::routes::ROUTES.iter().chain(super::phone::routes::ROUTES).map(|(_, path)| *path);
    tables.chain(super::routes::LOOSE.iter().copied()).collect()
}

pub(super) fn keeps(path: &str, body: &str) -> bool {
    super::routes::keeps(path, body).or_else(|| super::phone::routes::keeps(path, body)).unwrap_or(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind {
    Computer,
    Client,
}

impl Behind {
    pub fn says(self, machine: &str) -> String {
        let version = crate::update::built::VERSION;
        match self {
            Behind::Computer => {
                format!(
                    "{machine} runs {NAME} {version}, which is too old for this. Update it there: Settings › Updates, or `{CLI} update`."
                )
            }
            Behind::Client => {
                format!(
                    "{NAME} here is too old for {machine}, which runs {version}. Update {NAME} on this device."
                )
            }
        }
    }
}

pub fn behind(path: &str, routes: &[&str]) -> Option<Behind> {
    let (asked, name) = numbered(path)?;
    let here = || {
        routes
            .iter()
            .filter_map(|r| numbered(r))
            .filter(|(_, route)| *route == name || (route.ends_with('/') && name.starts_with(route)))
    };
    if here().any(|(n, _)| n == asked) {
        return None;
    }
    let newest = here().map(|(n, _)| n).max()?;
    Some(if asked > newest { Behind::Computer } else { Behind::Client })
}

fn numbered(path: &str) -> Option<(u64, &str)> {
    let (n, name) = path.strip_prefix("/v")?.split_once('/')?;
    let is = !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit());
    is.then(|| (n.parse().unwrap_or(u64::MAX), name))
}

pub fn mismatch(machine: &str) -> String {
    format!(
        "{machine} runs {NAME} {} and does not know what it was asked. Update the older of the two.",
        crate::update::built::VERSION
    )
}
