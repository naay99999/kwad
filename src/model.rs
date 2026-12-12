//! Data shared by every part of kwad.

use std::fs::Metadata;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::scan::Entry;

/// Identifies one version of one item, to notice changes since the scan.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub struct FileStamp {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime_ns: i128,
}

impl FileStamp {
    pub fn of(path: &Path) -> io::Result<Self> {
        Ok(Self::from_metadata(&std::fs::symlink_metadata(path)?))
    }

    pub fn from_metadata(m: &Metadata) -> Self {
        FileStamp {
            dev: m.dev(),
            ino: m.ino(),
            size: m.size(),
            mtime_ns: i128::from(m.mtime()) * 1_000_000_000 + i128::from(m.mtime_nsec()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActionKind {
    Trash,
    Move,
    Rename,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Trash,
    Move { to_dir: PathBuf },
    Rename { new_name: String },
}

impl Action {
    pub fn kind(&self) -> ActionKind {
        match self {
            Action::Trash => ActionKind::Trash,
            Action::Move { .. } => ActionKind::Move,
            Action::Rename { .. } => ActionKind::Rename,
        }
    }
}

/// One row for the user to decide on. Proposals never change files themselves.
#[derive(Clone, Debug)]
pub struct Proposal {
    pub path: PathBuf,
    pub stamp: FileStamp,
    pub size: u64,
    pub modified: SystemTime,
    pub detector: &'static str,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
    /// `None` means the user has to pick an action.
    pub suggested: Option<Action>,
    pub allowed: Vec<ActionKind>,
    /// At least one item of each group must not be trashed.
    pub keep_one_of: Option<u64>,
    /// What the reasons rely on; trashing it in the same batch deserves a warning.
    pub evidence: Vec<PathBuf>,
}

impl Proposal {
    /// Items inside projects may only be trashed: moving them would break paths.
    pub fn new(e: &Entry, detector: &'static str, reason: String) -> Self {
        let allowed = match e.project {
            Some(_) => vec![ActionKind::Trash],
            None => vec![ActionKind::Trash, ActionKind::Move, ActionKind::Rename],
        };
        Proposal {
            path: e.path.clone(),
            stamp: e.stamp.clone(),
            size: e.size,
            modified: e.modified,
            detector,
            reasons: vec![reason],
            warnings: vec![],
            suggested: None,
            allowed,
            keep_one_of: None,
            evidence: vec![],
        }
    }
}
