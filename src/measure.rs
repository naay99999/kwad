//! Looks through a whole folder to tell how much space it takes and whether it
//! changed since. Read-only, and never opens files.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::filetype::{self, FileType};
use crate::scan::is_dataless;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Contents {
    pub items: u64,
    /// Space taken on disk, counting hard links once. Files that share space as
    /// APFS clones still count in full, so deleting may free less.
    pub bytes: u64,
    /// Latest modification time of anything inside.
    newest_ns: i128,
    pub videos: u64,
    pub audio: u64,
    pub images: u64,
    pub documents: u64,
    /// A repository of its own, which may hold work that is nowhere else.
    pub has_git: bool,
}

/// `None` when part of it cannot be read, is only in iCloud or is on another volume.
pub fn contents(dir: &Path) -> Option<Contents> {
    let mut all = Contents::default();
    let mut linked = HashSet::new();
    let device = fs::symlink_metadata(dir).ok()?.dev();
    walk(dir, &mut |path, meta| {
        if meta.dev() != device || is_dataless(meta) {
            return false;
        }
        all.items += 1;
        if meta.is_dir() || meta.nlink() < 2 || linked.insert(meta.ino()) {
            all.bytes += meta.blocks() * 512;
        }
        let modified = i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec());
        all.newest_ns = all.newest_ns.max(modified);
        all.has_git |= path.file_name().is_some_and(|name| name == ".git");
        if meta.is_file() {
            match filetype::of(path) {
                FileType::Video => all.videos += 1,
                FileType::Audio => all.audio += 1,
                FileType::Image => all.images += 1,
                FileType::Document => all.documents += 1,
                _ => {}
            }
        }
        true
    })
    .then_some(all)
}

/// Visits everything below `dir` without following symlinks. Stops and returns
/// `false` when something cannot be read or `visit` returns `false`.
pub fn walk(dir: &Path, visit: &mut dyn FnMut(&Path, &fs::Metadata) -> bool) -> bool {
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(listing) = fs::read_dir(&dir) else {
            return false;
        };
        for child in listing {
            let Ok((path, meta)) = child.and_then(|c| Ok((c.path(), c.metadata()?))) else {
                return false;
            };
            if !visit(&path, &meta) {
                return false;
            }
            if meta.is_dir() {
                pending.push(path);
            }
        }
    }
    true
}
