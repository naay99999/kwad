//! Folders that kwad was deleting when it got interrupted. Only what the journal
//! names counts, never a folder that merely looks like one of these.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::journal::{self, Parked};
use crate::measure;
use crate::model::{Action, ActionKind, FileStamp, Proof, Proposal, Risk};
use crate::scan::{Entry, EntryKind};
use crate::text;

/// The leftovers inside `root`.
pub fn find(
    root: &Path,
    excludes: &[PathBuf],
    journal_dir: &Path,
    home: &Path,
) -> io::Result<Vec<Proposal>> {
    let included =
        |p: &Parked| p.path.starts_with(root) && !excludes.iter().any(|x| p.path.starts_with(x));
    let parked = journal::parked(journal_dir)?;
    let included = parked.iter().filter(|p| included(p));
    Ok(included.filter_map(|p| proposal(p, home)).collect())
}

fn proposal(parked: &Parked, home: &Path) -> Option<Proposal> {
    let meta = fs::symlink_metadata(&parked.path).ok()?;
    let contents = measure::contents(&parked.path)?;
    let entry = Entry {
        path: parked.path.clone(),
        kind: EntryKind::Generated,
        stamp: FileStamp::from_metadata(&meta),
        size: contents.bytes,
        modified: meta.modified().ok()?,
        depth: 1,
        project: None,
        dataless: false,
    };
    let reason = text::leftover(&text::home_path(&parked.from, home));
    let mut p = Proposal::new(&entry, "leftovers", reason);
    p.name = parked.from.file_name()?.to_string_lossy().into_owned();
    p.kind = text::KIND_LEFTOVER.into();
    p.risk = Some(Risk::Free);
    p.allowed = vec![ActionKind::Delete, ActionKind::Trash];
    p.suggested = Some(Action::Delete);
    p.proof = Some(Proof {
        project: None,
        evidence: vec![],
        contents,
    });
    Some(p)
}
