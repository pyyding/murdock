//! Which start of the computer this is.

use std::sync::LazyLock;

/// Another one after each restart. None where the system does not say.
pub(crate) fn id() -> Option<&'static str> {
    static ID: LazyLock<Option<String>> = LazyLock::new(|| {
        let said = match cfg!(target_os = "macos") {
            true => {
                let mut ask = std::process::Command::new("/usr/sbin/sysctl");
                let out = ask.args(["-n", "kern.bootsessionuuid"]).output().ok()?;
                String::from_utf8(out.stdout).ok()?
            }
            false => std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?,
        };
        Some(said.trim().to_string()).filter(|id| !id.is_empty())
    });
    ID.as_deref()
}
