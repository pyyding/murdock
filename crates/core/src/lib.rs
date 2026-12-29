pub mod about;
pub mod artifact_files;
mod boot;
pub mod brand;
pub mod check;
pub mod config;
pub mod conventions;
pub mod diagram;
pub mod disk;
pub mod favicon;
pub mod flow;
pub mod forge;
pub mod fuzzy;
pub mod git;
pub mod highlight;
pub mod intel;
pub mod link;
pub mod logfile;
pub mod login_path;
pub mod notice;
pub mod order;
mod pipe;

mod private_dir;
pub mod progress;
pub mod remote;
pub mod reports;
pub mod requests;
pub mod review;
pub mod screen;
pub mod secrets;
pub mod session;
pub mod setup;
pub mod stack;
pub mod t3;
pub mod tags;
#[cfg(any(test, feature = "test-guard"))]
mod test_guard;
pub mod text;
pub mod trace;
pub mod tracker;
pub mod unpicked;
pub mod update;
pub mod usage;
pub mod work;

/// Seconds since 1970, and 0 where the clock is before it.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
