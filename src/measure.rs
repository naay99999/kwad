//! Looks through a whole folder to tell how much space it takes and whether it
//! changed since. Read-only, and never opens files.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::filetype::{self, FileType};
use crate::parallel;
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
    let found = Mutex::new(None);
    each(&[dir.to_path_buf()], &|_, contents| {
        *found.lock().unwrap() = contents;
    });
    found.into_inner().unwrap()
}

struct Progress {
    contents: Option<Contents>,
    linked: HashSet<u64>,
    /// Folders inside that still have to be read.
    left: usize,
}

/// Measures several folders at once. Calls `done` with the index of each as soon
/// as it is finished, from any thread.
pub fn each(folders: &[PathBuf], done: &(dyn Fn(usize, Option<Contents>) + Sync)) {
    let device = |dir: &PathBuf| fs::symlink_metadata(dir).ok().map(|m| m.dev());
    let devices: Vec<Option<u64>> = folders.iter().map(device).collect();
    let progress: Vec<Mutex<Progress>> = folders
        .iter()
        .map(|_| {
            Mutex::new(Progress {
                contents: Some(Contents::default()),
                linked: HashSet::new(),
                left: 1,
            })
        })
        .collect();
    let jobs = folders.iter().cloned().enumerate().rev().collect();
    parallel::each(jobs, |(i, dir): (usize, PathBuf), more| {
        let wanted = progress[i].lock().unwrap().contents.is_some();
        let listing = wanted.then(|| read(&dir, devices[i])).flatten();
        let mut p = progress[i].lock().unwrap();
        p.left -= 1;
        match listing {
            None => p.contents = None,
            Some(children) => {
                let Progress {
                    contents, linked, ..
                } = &mut *p;
                if let Some(contents) = contents {
                    for (path, meta) in &children {
                        add(contents, linked, path, meta);
                    }
                    let dirs = children.into_iter().filter(|(_, meta)| meta.is_dir());
                    let before = more.len();
                    more.extend(dirs.map(|(path, _)| (i, path)));
                    p.left += more.len() - before;
                }
            }
        }
        if p.left == 0 {
            let contents = p.contents.take();
            drop(p);
            done(i, contents);
        }
    });
}

fn read(dir: &Path, device: Option<u64>) -> Option<Vec<(PathBuf, fs::Metadata)>> {
    let mut children = Vec::new();
    for child in fs::read_dir(dir).ok()? {
        let child = child.ok()?;
        let meta = child.metadata().ok()?;
        if Some(meta.dev()) != device || is_dataless(&meta) {
            return None;
        }
        children.push((child.path(), meta));
    }
    Some(children)
}

fn add(all: &mut Contents, linked: &mut HashSet<u64>, path: &Path, meta: &fs::Metadata) {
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
