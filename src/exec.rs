//! Carries out a confirmed plan. Every item is checked again right before it is
//! touched, and anything unexpected leaves it where it is.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::fsops::{Trash, rename_excl};
use crate::journal::{self, Journal, Record};
use crate::model::FileStamp;
use crate::plan::{ConfirmedPlan, PlannedOp};
use crate::text;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done { to: PathBuf },
    Skipped(String),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct OpResult {
    pub path: PathBuf,
    pub outcome: Outcome,
}

/// Fails without touching anything if the journal cannot be started.
pub fn execute(
    plan: ConfirmedPlan,
    trash: &dyn Trash,
    journal_dir: &Path,
) -> io::Result<Vec<OpResult>> {
    let (root, ops) = plan.into_parts();
    let mut journal = Journal::create(journal_dir)?;
    journal.write(&Record::Batch {
        root,
        started_ms: journal::now_ms(),
    })?;

    let mut results = Vec::new();
    // Set once the journal fails: no more changes that undo would not know about.
    let mut stopped = false;
    for (seq, op) in ops.into_iter().enumerate() {
        let outcome = if stopped {
            Outcome::Skipped(text::JOURNAL_FAILED.into())
        } else {
            let outcome = run(seq, &op, trash, &mut journal).unwrap_or_else(|_| {
                stopped = true;
                Outcome::Skipped(text::JOURNAL_FAILED.into())
            });
            let record = match &outcome {
                Outcome::Done { to } => Record::Done {
                    seq,
                    to: to.clone(),
                },
                Outcome::Skipped(why) => Record::Skipped {
                    seq,
                    why: why.clone(),
                },
                Outcome::Failed(why) => Record::Failed {
                    seq,
                    why: why.clone(),
                },
            };
            stopped |= journal.write(&record).is_err();
            outcome
        };
        results.push(OpResult {
            path: op.path,
            outcome,
        });
    }
    Ok(results)
}

/// `Err` means the journal could not be written and nothing was changed.
fn run(
    seq: usize,
    op: &PlannedOp,
    trash: &dyn Trash,
    journal: &mut Journal,
) -> io::Result<Outcome> {
    if !unchanged(&op.path, &op.stamp) {
        return Ok(Outcome::Skipped(text::CHANGED_SINCE_SCAN.into()));
    }
    let is_copy = !op.survivors.is_empty();
    if is_copy && !op.survivors.iter().any(|(path, s)| unchanged(path, s)) {
        return Ok(Outcome::Skipped(text::OTHER_COPY_GONE.into()));
    }
    if let Some(dir) = op.target.as_deref().and_then(Path::parent)
        && let Err(e) = create_dirs(dir, journal)?
    {
        return Ok(Outcome::Failed(text::cannot_create_folder(&e)));
    }
    journal.write(&Record::Intent {
        seq,
        from: op.path.clone(),
        stamp: op.stamp.clone(),
        to: op.target.clone(),
    })?;
    let moved = match &op.target {
        None => trash.trash(&op.path),
        Some(to) => rename_excl(&op.path, to).map(|()| to.clone()),
    };
    Ok(match moved {
        Ok(to) => Outcome::Done { to },
        Err(e) => Outcome::Failed(text::cannot_change(&e)),
    })
}

fn unchanged(path: &Path, stamp: &FileStamp) -> bool {
    FileStamp::of(path).is_ok_and(|now| now == *stamp)
}

/// Creates missing folders one by one, recording each so undo can remove it.
/// The outer error is the journal's, the inner one is the folder's.
fn create_dirs(dir: &Path, journal: &mut Journal) -> io::Result<io::Result<()>> {
    let missing: Vec<&Path> = dir.ancestors().take_while(|d| !d.exists()).collect();
    for dir in missing.into_iter().rev() {
        if let Err(e) = fs::create_dir(dir) {
            return Ok(Err(e));
        }
        let path = dir.to_path_buf();
        journal.write(&Record::DirCreated { path })?;
    }
    Ok(Ok(()))
}
