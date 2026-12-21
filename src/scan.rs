//! Walks a folder once, read-only, for all detectors to share.

use std::fs::{self, Metadata};
use std::io;
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use objc2_foundation::{NSNumber, NSURL, NSURLIsPackageKey};

use crate::fsops::PARKED_PREFIX;
use crate::measure::{self, Contents};
use crate::model::FileStamp;

const PROJECT_MARKERS: [&str; 14] = [
    ".git",
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "requirements.txt",
    "go.mod",
    "composer.json",
    "wp-config.php",
    "Dockerfile",
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
    "Makefile",
];
const STANDARD_FOLDERS: [&str; 7] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Movies",
    "Music",
    "Pictures",
    "Public",
];
/// Known packages, for when the app that declares them is not installed.
const BUNDLE_EXTENSIONS: [&str; 22] = [
    "app",
    "framework",
    "bundle",
    "pkg",
    "photoslibrary",
    "imovielibrary",
    "fcpbundle",
    "tvlibrary",
    "musiclibrary",
    "aplibrary",
    "rtfd",
    "key",
    "pages",
    "numbers",
    "logicx",
    "band",
    "sparsebundle",
    "xcodeproj",
    "xcworkspace",
    "playground",
    "sketch",
    "scriv",
];
/// `SF_DATALESS`: contents live in iCloud and reading them would download them.
const DATALESS: u32 = 0x4000_0000;

pub fn is_dataless(meta: &Metadata) -> bool {
    meta.st_flags() & DATALESS != 0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryKind {
    File,
    /// A folder macOS shows as one item, such as an app.
    Bundle,
    NodeModules,
    /// Build output or a virtual environment, by its name.
    Generated,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: EntryKind,
    pub stamp: FileStamp,
    /// Total size, including the contents of folders.
    pub size: u64,
    pub modified: SystemTime,
    /// 1 for items directly inside the scanned folder.
    pub depth: usize,
    /// The outermost project folder containing this item.
    pub project: Option<PathBuf>,
    pub dataless: bool,
    /// For generated folders, when all of it could be checked.
    pub contents: Option<Contents>,
}

#[derive(Debug)]
pub struct Scan {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub unreadable: usize,
    pub excludes: Vec<PathBuf>,
}

pub struct ScanOptions {
    pub home: PathBuf,
    pub excludes: Vec<PathBuf>,
    /// Treat generated folders as one item and measure them, to free space.
    pub generated: bool,
}

#[derive(Debug)]
pub enum ScanError {
    NotADirectory(PathBuf),
    Forbidden(PathBuf),
    Io(io::Error),
}

struct Pending {
    path: PathBuf,
    depth: usize,
    project: Option<PathBuf>,
    /// Inside a hidden folder, where only `node_modules` matters.
    hidden: bool,
}

/// `progress` receives the number of items found so far.
pub fn scan(root: &Path, opts: &ScanOptions, progress: &dyn Fn(usize)) -> Result<Scan, ScanError> {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let root = root.canonicalize().map_err(ScanError::Io)?;
    let home = canonical(&opts.home);
    let library = home.join("Library");
    let is_forbidden = root == Path::new("/")
        || [Path::new("/System"), Path::new("/Library"), &library]
            .iter()
            .any(|p| root.starts_with(p));
    if is_forbidden {
        return Err(ScanError::Forbidden(root));
    }
    let root_meta = fs::metadata(&root).map_err(ScanError::Io)?;
    if !root_meta.is_dir() {
        return Err(ScanError::NotADirectory(root));
    }
    // Without this, a root we may not read would look like an empty one.
    fs::read_dir(&root).map_err(ScanError::Io)?;

    let excludes: Vec<PathBuf> = opts.excludes.iter().map(|p| canonical(p)).collect();
    let skip = [excludes.clone(), vec![library]].concat();

    let mut result = Scan {
        root: root.clone(),
        entries: Vec::new(),
        unreadable: 0,
        excludes,
    };
    let mut pending = vec![Pending {
        project: enclosing_project(&root, &home),
        path: root,
        depth: 0,
        hidden: false,
    }];
    while let Some(dir) = pending.pop() {
        let Some(children) = read_children(&dir.path, &mut result.unreadable) else {
            continue;
        };
        for (path, meta) in children {
            if skip.contains(&path) || meta.file_type().is_symlink() {
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with(PARKED_PREFIX) {
                continue;
            }
            let is_hidden = name.starts_with('.');
            let dataless = is_dataless(&meta);
            let kind = if meta.is_file() {
                EntryKind::File
            } else if !meta.is_dir() || meta.dev() != root_meta.dev() {
                continue;
            } else if name == "node_modules" {
                EntryKind::NodeModules
            } else if opts.generated && is_generated(&path, &name, dir.project.is_some()) {
                EntryKind::Generated
            } else if is_bundle(&path) {
                EntryKind::Bundle
            } else {
                let may_enter = !is_hidden || (dir.project.is_some() && name != ".git");
                if may_enter && !dataless {
                    let project = dir.project.clone();
                    pending.push(Pending {
                        project: project.or_else(|| is_project(&path, &home).then(|| path.clone())),
                        depth: dir.depth + 1,
                        hidden: dir.hidden || is_hidden,
                        path,
                    });
                }
                continue;
            };
            let is_generated = matches!(kind, EntryKind::NodeModules | EntryKind::Generated);
            if (is_hidden || dir.hidden) && !is_generated {
                continue;
            }
            let contents = (opts.generated && is_generated && !dataless)
                .then(|| measure::contents(&path))
                .flatten();
            let size = match (kind, &contents) {
                (_, Some(contents)) => contents.bytes,
                (EntryKind::File, _) => meta.len(),
                // Nothing to free in here, so do not spend time on it.
                _ if opts.generated => 0,
                _ => total_size(&path),
            };
            result.entries.push(Entry {
                path,
                kind,
                stamp: FileStamp::from_metadata(&meta),
                size,
                modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                depth: dir.depth + 1,
                project: dir.project.clone(),
                dataless,
                contents,
            });
            progress(result.entries.len());
        }
    }
    result.entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(result)
}

fn read_children(dir: &Path, unreadable: &mut usize) -> Option<Vec<(PathBuf, Metadata)>> {
    let Ok(listing) = fs::read_dir(dir) else {
        *unreadable += 1;
        return None;
    };
    let mut children = Vec::new();
    for child in listing {
        match child.and_then(|c| Ok((c.path(), c.metadata()?))) {
            Ok(c) => children.push(c),
            Err(_) => *unreadable += 1,
        }
    }
    Some(children)
}

/// Only a first guess, which the detector checks against evidence.
fn is_generated(path: &Path, name: &str, in_project: bool) -> bool {
    match name {
        ".venv" | "venv" => path.join("pyvenv.cfg").is_file(),
        "target" | ".next" | "build" | "dist" | "out" => in_project,
        _ => false,
    }
}

/// Whether Finder shows this folder as a single file.
fn is_bundle(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    BUNDLE_EXTENSIONS.contains(&extension.to_lowercase().as_str()) || is_declared_package(path)
}

/// Asks macOS, which knows the packages of every installed app.
fn is_declared_package(path: &Path) -> bool {
    let Some(url) = NSURL::from_directory_path(path) else {
        return false;
    };
    let mut value = None;
    // SAFETY: the value of `NSURLIsPackageKey` is an `NSNumber`, checked below.
    let result = unsafe { url.getResourceValue_forKey_error(&mut value, NSURLIsPackageKey) };
    let number = value.and_then(|v| v.downcast::<NSNumber>().ok());
    result.is_ok() && number.is_some_and(|n| n.as_bool())
}

/// Home never counts, because people keep dotfiles in a git repo there. Neither
/// do folders like Downloads, where any marker is just another downloaded file.
fn is_project(dir: &Path, home: &Path) -> bool {
    let is_standard = dir.parent() == Some(home)
        && dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| STANDARD_FOLDERS.contains(&n));
    !home.starts_with(dir) && !is_standard && PROJECT_MARKERS.iter().any(|m| dir.join(m).exists())
}

fn enclosing_project(root: &Path, home: &Path) -> Option<PathBuf> {
    root.ancestors()
        .filter(|dir| is_project(dir, home))
        .last()
        .map(Path::to_path_buf)
}

fn total_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for (path, meta) in read_children(&dir, &mut 0).unwrap_or_default() {
            if meta.is_dir() {
                pending.push(path);
            } else {
                total += meta.len();
            }
        }
    }
    total
}
