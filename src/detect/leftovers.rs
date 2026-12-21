//! Folders that kwad was deleting when it got interrupted. Only what the journal
//! names counts, never a folder that merely looks like one of these.

use std::cmp::Reverse;
use std::fs;
use std::io;
use std::path::Path;

use crate::journal::{self, Parked};
use crate::measure;
use crate::model::{Action, ActionKind, FileStamp, Proof, Proposal, Risk};
use crate::scan::{Entry, EntryKind, Scan};
use crate::text;

/// Adds the leftovers inside the scanned folder to `rows`.
pub fn add(
    rows: &mut Vec<Proposal>,
    scan: &Scan,
    journal_dir: &Path,
    home: &Path,
) -> io::Result<()> {
    let included = |p: &Parked| {
        p.path.starts_with(&scan.root) && !scan.excludes.iter().any(|x| p.path.starts_with(x))
    };
    let parked = journal::parked(journal_dir)?;
    rows.extend(
        parked
            .iter()
            .filter(|p| included(p))
            .filter_map(|p| proposal(p, home)),
    );
    rows.sort_by_key(|p| (p.risk, Reverse(p.size)));
    Ok(())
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
        contents: None,
    };
    let reason = text::leftover(&text::home_path(&parked.from, home));
    let mut p = Proposal::new(&entry, "leftovers", reason);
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
