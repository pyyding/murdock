//! Folders another computer serves. Asking one that is away for so much as its name can hang for minutes, so they are
//! told from the system's own list, without a look at any of them.

use std::path::PathBuf;

const SERVED: [&str; 14] = [
    "9p",
    "afpfs",
    "afs",
    "autofs",
    "beegfs",
    "ceph",
    "cifs",
    "davfs",
    "glusterfs",
    "lustre",
    "nfs",
    "nfs4",
    "smb3",
    "smbfs",
];

fn is_served(kind: &str) -> bool {
    // `fuse.sshfs`, `fuse.rclone`. `fuseblk` is a disk here.
    SERVED.contains(&kind) || kind.starts_with("fuse.") || kind == "webdav" || kind == "macfuse"
}

#[cfg(any(test, not(target_os = "macos")))]
/// `/proc/self/mountinfo`: the fifth word of a line is the folder, and the kind is the first after a lone dash.
fn served_in(mountinfo: &str) -> Vec<PathBuf> {
    let one = |line: &str| {
        let (at, what) = line.split_once(" - ")?;
        let kind = what.split(' ').next()?;
        let folder = at.split(' ').nth(4)?;
        is_served(kind).then(|| PathBuf::from(unescaped(folder)))
    };
    mountinfo.lines().filter_map(one).collect()
}

#[cfg(any(test, not(target_os = "macos")))]
/// A space is written `\040` there.
fn unescaped(folder: &str) -> String {
    let mut out = String::new();
    let mut rest = folder;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let code = rest.get(at + 1..at + 4).and_then(|c| u8::from_str_radix(c, 8).ok());
        match code {
            Some(c) => {
                out.push(c as char);
                rest = &rest[at + 4..];
            }
            None => {
                out.push('\\');
                rest = &rest[at + 1..];
            }
        }
    }
    out + rest
}

#[cfg(not(target_os = "macos"))]
pub fn served() -> Vec<PathBuf> {
    std::fs::read_to_string("/proc/self/mountinfo").map(|text| served_in(&text)).unwrap_or_default()
}

#[cfg(target_os = "macos")]
pub fn served() -> Vec<PathBuf> {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt as _;
    // SAFETY: with no room given it only counts, and with MNT_NOWAIT it asks no server.
    let many = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let Ok(many) = usize::try_from(many) else { return Vec::new() };
    // SAFETY: a `statfs` of zeros is one with empty names.
    let mut all: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; many + 4];
    let room = i32::try_from(std::mem::size_of_val(&all[..])).unwrap_or(0);
    // SAFETY: `room` is the size of `all` in bytes.
    let read = unsafe { libc::getfsstat(all.as_mut_ptr(), room, libc::MNT_NOWAIT) };
    all.truncate(usize::try_from(read).unwrap_or(0));
    let one = |fs: &libc::statfs| {
        // SAFETY: the system ends both names with a zero.
        let (kind, folder) =
            unsafe { (CStr::from_ptr(fs.f_fstypename.as_ptr()), CStr::from_ptr(fs.f_mntonname.as_ptr())) };
        let away = fs.f_flags & libc::MNT_LOCAL as u32 == 0 || is_served(&kind.to_string_lossy());
        away.then(|| PathBuf::from(OsStr::from_bytes(folder.to_bytes())))
    };
    all.iter().filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_served_folder_is_told_from_a_disk() {
        let said = "\
36 35 98:0 / / rw,noatime shared:1 - btrfs /dev/mapper/root rw
40 36 0:44 / /home/me/team\\040share rw - nfs4 nas:/team rw
41 36 0:45 / /home/me/work rw shared:9 master:2 - ext4 /dev/sdb1 rw
42 36 0:46 / /home/me/far rw - fuse.sshfs me@host:/ rw
43 36 0:47 / /home/me/usb rw - fuseblk /dev/sdc1 rw
";
        assert_eq!(served_in(said), [PathBuf::from("/home/me/team share"), PathBuf::from("/home/me/far")]);
    }
}
