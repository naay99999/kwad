//! Data shared by every part of kwad.

use std::fs::Metadata;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::measure::Contents;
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
    Delete,
    Trash,
    Move,
    Rename,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    /// For good, not to the trash. Only possible with a [`Proof`].
    Delete,
    Trash,
    Move {
        to_dir: PathBuf,
    },
    Rename {
        new_name: String,
    },
}

impl Action {
    pub fn kind(&self) -> ActionKind {
        match self {
            Action::Delete => ActionKind::Delete,
            Action::Trash => ActionKind::Trash,
            Action::Move { .. } => ActionKind::Move,
            Action::Rename { .. } => ActionKind::Rename,
        }
    }
}

/// How much it would hurt to lose an item, from least to most.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Risk {
    /// A command brings it back at no cost.
    Free,
    /// It can come back, but costs a download or some setup.
    Costly,
    /// kwad cannot tell.
    Unsure,
}

impl Risk {
    pub const ALL: [Risk; 3] = [Risk::Free, Risk::Costly, Risk::Unsure];

    pub fn id(self) -> &'static str {
        match self {
            Risk::Free => "free",
            Risk::Costly => "costly",
            Risk::Unsure => "unsure",
        }
    }
}

/// Why an item may be deleted for good. Checked again right before deleting.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Proof {
    /// Where git must confirm that it tracks nothing inside the item. `None` for
    /// what is left of an earlier deletion, which passed that check back then.
    pub project: Option<PathBuf>,
    /// Files that have to exist, such as the lockfile.
    pub evidence: Vec<PathBuf>,
    pub contents: Contents,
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
    /// The project that the item is part of, if any.
    pub project: Option<PathBuf>,
    /// What to call the item in a list, and what kind of thing it is.
    pub name: String,
    pub kind: String,
    /// Set when freeing space, where rows are grouped by risk.
    pub risk: Option<Risk>,
    pub proof: Option<Proof>,
    /// Apps that must not be running, as in [`crate::apps::any_running`].
    pub owners: Vec<String>,
}

impl Proposal {
    /// The id of the group that this row belongs to on screen.
    pub fn group(&self) -> &'static str {
        self.risk.map_or(self.detector, Risk::id)
    }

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
            project: e.project.clone(),
            name: e
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            kind: String::new(),
            risk: None,
            proof: None,
            owners: vec![],
        }
    }
}
