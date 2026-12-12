//! The only file-changing primitives in kwad. Nothing here deletes or overwrites.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use objc2_foundation::{NSFileManager, NSURL};

// On macOS 27, terminals without Full Disk Access cannot list `~/.Trash`, but they
// can stat and rename an item whose exact path they know, even from another
// process. So undo works as long as we record where each item went
// (`examples/trash_spike.rs` checks this).
pub trait Trash {
    /// Moves `path` to the trash and returns where it ended up.
    fn trash(&self, path: &Path) -> io::Result<PathBuf>;
}

/// The real macOS trash.
pub struct MacTrash;

impl Trash for MacTrash {
    fn trash(&self, path: &Path) -> io::Result<PathBuf> {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid path"))?;
        let mut trashed = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut trashed))
            .map_err(|e| io::Error::other(e.localizedDescription().to_string()))?;
        trashed
            .and_then(|u| u.to_file_path())
            .ok_or_else(|| io::Error::other("macOS did not report the trashed item's location"))
    }
}

/// Renames without ever replacing an existing item (`AlreadyExists` instead).
pub fn rename_excl(from: &Path, to: &Path) -> io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both pointers are valid NUL-terminated strings for the whole call.
    let rc = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
