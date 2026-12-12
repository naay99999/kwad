//! Puts the items of the latest batch back where they were.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::exec::{OpResult, Outcome};
use crate::fsops::rename_excl;
use crate::journal::{self, Journal, Record};
use crate::model::FileStamp;
use crate::plan::UserConfirmation;
use crate::text;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum UndoStatus {
    Ready {
        current: PathBuf,
    },
    /// `can_retry` when the user can clear the way and undo again.
    Blocked {
        why: String,
        can_retry: bool,
    },
}

#[derive(Clone, Debug)]
pub struct UndoItem {
    pub seq: usize,
    pub original: PathBuf,
    pub status: UndoStatus,
    stamp: FileStamp,
}

#[derive(Debug)]
pub struct UndoPlan {
    file: PathBuf,
    root: PathBuf,
    started_ms: i64,
    /// Last change first.
    items: Vec<UndoItem>,
    created_dirs: Vec<PathBuf>,
}

impl UndoPlan {
    pub fn items(&self) -> &[UndoItem] {
        &self.items
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn started_ms(&self) -> i64 {
        self.started_ms
    }
}

/// The newest batch with something to restore right now. Batches that are blocked
/// come last, so that they neither hide older ones nor get forgotten.
pub fn latest(journal_dir: &Path, trash_dir: &Path) -> io::Result<Option<UndoPlan>> {
    let listing = match fs::read_dir(journal_dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        listing => listing?,
    };
    let mut files = listing
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.retain(|f| f.extension().is_some_and(|e| e == "jsonl"));
    files.sort();
    let mut blocked = None;
    for file in files.into_iter().rev() {
        let records = journal::read(&file)?;
        if records.contains(&Record::BatchUndone) {
            continue;
        }
        let plan = plan(file, records, trash_dir);
        let ready = |i: &UndoItem| matches!(i.status, UndoStatus::Ready { .. });
        if plan.items.iter().any(ready) {
            return Ok(Some(plan));
        }
        if !plan.items.is_empty() {
            blocked.get_or_insert(plan);
        }
    }
    Ok(blocked)
}

struct Change {
    from: PathBuf,
    stamp: FileStamp,
    to: Option<PathBuf>,
    /// Whether the journal confirms that the item arrived at `to`.
    done: bool,
}

fn plan(file: PathBuf, records: Vec<Record>, trash_dir: &Path) -> UndoPlan {
    let mut plan = UndoPlan {
        file,
        root: PathBuf::new(),
        started_ms: 0,
        items: vec![],
        created_dirs: vec![],
    };
    let mut changes: BTreeMap<usize, Change> = BTreeMap::new();
    for record in records {
        match record {
            Record::Batch { root, started_ms } => {
                plan.root = root;
                plan.started_ms = started_ms;
            }
            Record::DirCreated { path } => plan.created_dirs.push(path),
            Record::Intent {
                seq,
                from,
                stamp,
                to,
            } => {
                let done = false;
                let change = Change {
                    from,
                    stamp,
                    to,
                    done,
                };
                changes.insert(seq, change);
            }
            Record::Done { seq, to } => {
                if let Some(change) = changes.get_mut(&seq) {
                    change.to = Some(to);
                    change.done = true;
                }
            }
            Record::Skipped { seq, .. } | Record::Failed { seq, .. } | Record::Undone { seq } => {
                changes.remove(&seq);
            }
            Record::BatchUndone => {}
        }
    }

    // Places that become free again as later changes are undone first.
    let mut vacated = HashSet::new();
    for (seq, change) in changes.into_iter().rev() {
        if same_item(&change.from, &change.stamp) {
            continue; // never moved, or already back
        }
        let status = status(&change, trash_dir, &vacated);
        if let UndoStatus::Ready { current } = &status {
            vacated.insert(current.clone());
        }
        plan.items.push(UndoItem {
            seq,
            original: change.from,
            status,
            stamp: change.stamp,
        });
    }
    plan
}

fn status(change: &Change, trash_dir: &Path, vacated: &HashSet<PathBuf>) -> UndoStatus {
    let current = match &change.to {
        Some(to) => Some(to.clone()),
        None => find_in_trash(change, trash_dir),
    };
    let blocked = |why: &str, can_retry| UndoStatus::Blocked {
        why: why.into(),
        can_retry,
    };
    let Some(current) = current else {
        return blocked(text::LOCATION_UNKNOWN, true);
    };
    if !same_item(&current, &change.stamp) {
        return match FileStamp::of(&current) {
            Err(_) if current.starts_with(trash_dir) => blocked(text::GONE_FROM_TRASH, false),
            Err(_) => blocked(text::NO_LONGER_THERE, false),
            Ok(_) if !change.done => blocked(text::LOCATION_UNKNOWN, true),
            Ok(_) => blocked(text::CHANGED_SINCE_MOVED, false),
        };
    }
    if change.from.symlink_metadata().is_ok() && !vacated.contains(&change.from) {
        return blocked(&text::original_place_taken(&current), true);
    }
    UndoStatus::Ready { current }
}

/// For a crash between trashing an item and recording where it went.
fn find_in_trash(change: &Change, trash_dir: &Path) -> Option<PathBuf> {
    // Listing the trash needs Full Disk Access, looking at one path does not.
    let likely = trash_dir.join(change.from.file_name()?);
    if same_item(&likely, &change.stamp) {
        return Some(likely);
    }
    let mut items = fs::read_dir(trash_dir).ok()?.flatten().map(|e| e.path());
    items.find(|p| same_item(p, &change.stamp))
}

/// Folders only need to be the same folder: Finder adds files to them on its own.
fn same_item(path: &Path, stamp: &FileStamp) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    let now = FileStamp::from_metadata(&meta);
    now == *stamp || meta.is_dir() && (now.dev, now.ino) == (stamp.dev, stamp.ino)
}

pub fn run(plan: UndoPlan, _: UserConfirmation) -> io::Result<Vec<OpResult>> {
    let mut journal = Journal::append_to(&plan.file)?;
    let mut results = Vec::new();
    let mut stopped = false;
    let mut unfinished = false;
    for item in plan.items {
        let outcome = if stopped {
            Outcome::Failed(text::JOURNAL_FAILED.into())
        } else {
            match &item.status {
                UndoStatus::Blocked { why, can_retry } => {
                    unfinished |= can_retry;
                    Outcome::Skipped(why.clone())
                }
                UndoStatus::Ready { current } => restore(&item, current),
            }
        };
        unfinished |= matches!(outcome, Outcome::Failed(_));
        if matches!(outcome, Outcome::Done { .. }) {
            stopped = journal.write(&Record::Undone { seq: item.seq }).is_err();
        }
        results.push(OpResult {
            path: item.original,
            outcome,
        });
    }
    for dir in plan.created_dirs.iter().rev() {
        // Refuses to remove folders that are not empty, which is what we want.
        let _ = fs::remove_dir(dir);
    }
    if !stopped && !unfinished {
        journal.write(&Record::BatchUndone)?;
    }
    Ok(results)
}

fn restore(item: &UndoItem, current: &Path) -> Outcome {
    if !same_item(current, &item.stamp) {
        return Outcome::Skipped(text::CHANGED_SINCE_MOVED.into());
    }
    let parent = item.original.parent().unwrap_or(Path::new("/"));
    let restored = fs::create_dir_all(parent).and_then(|()| rename_excl(current, &item.original));
    match restored {
        Ok(()) => Outcome::Done {
            to: item.original.clone(),
        },
        Err(e) => Outcome::Failed(text::cannot_restore(&e)),
    }
}
