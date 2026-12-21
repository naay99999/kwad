//! Which apps are running. Asks the kernel each time, because AppKit only
//! refreshes its list in programs with a run loop.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Bundle IDs of every app with a running process, including helpers.
pub fn running() -> HashSet<String> {
    let apps: BTreeSet<PathBuf> = process_ids()
        .into_iter()
        .filter_map(executable)
        .flat_map(|path| {
            let is_app = |dir: &&Path| dir.extension().is_some_and(|e| e == "app");
            let apps = path.ancestors().filter(is_app).map(Path::to_path_buf);
            apps.collect::<Vec<_>>()
        })
        .collect();
    apps.iter().filter_map(|app| bundle_id(app)).collect()
}

/// An owner ending in a dot stands for every app whose ID starts with it.
pub fn any_running(owners: &[String], running: &HashSet<String>) -> bool {
    owners.iter().any(|owner| {
        let matches = |id: &String| {
            let (id, owner) = (id.to_lowercase(), owner.to_lowercase());
            id == owner || owner.ends_with('.') && id.starts_with(&owner)
        };
        running.iter().any(matches)
    })
}

fn bundle_id(app: &Path) -> Option<String> {
    let info = plist::Value::from_file(app.join("Contents/Info.plist")).ok()?;
    let id = info.as_dictionary()?.get("CFBundleIdentifier")?;
    id.as_string().map(str::to_string)
}

fn process_ids() -> Vec<libc::pid_t> {
    // Far more than macOS runs at once.
    let mut ids: Vec<libc::pid_t> = vec![0; 32_768];
    let bytes = (ids.len() * size_of::<libc::pid_t>()) as libc::c_int;
    // SAFETY: the buffer is valid for `bytes` bytes.
    let count = unsafe { libc::proc_listallpids(ids.as_mut_ptr().cast(), bytes) };
    ids.truncate(usize::try_from(count).unwrap_or(0));
    ids
}

fn executable(pid: libc::pid_t) -> Option<PathBuf> {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is valid for the length passed along with it.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    path.truncate(usize::try_from(length).ok().filter(|n| *n > 0)?);
    Some(PathBuf::from(OsStr::from_bytes(&path)))
}
