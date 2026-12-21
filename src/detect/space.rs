//! Finds space to free. Reports each finding as soon as it is known, because a
//! home folder can take a while.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::thread;

use super::caches::Caches;
use super::generated::Generated;
use super::large_media::{self, LargeMedia};
use super::{Ctx, Detector, Env, leftovers, run, sensitive};
use crate::model::Proposal;
use crate::scan::{Scan, ScanError, ScanOptions, scan};

/// Smaller items free nothing worth a decision. Monorepos have many of them.
pub const MIN_WORTHWHILE: u64 = 1_000_000;

/// Every row has a risk, and `emit` gets each row once, from any thread.
pub fn find(
    root: &Path,
    options: &ScanOptions,
    env: &Env,
    journal_dir: &Path,
    progress: &(dyn Fn(usize) + Sync),
    emit: &(dyn Fn(Proposal) + Sync),
) -> Result<Scan, ScanError> {
    let min_bytes = large_media::MIN_BYTES;
    let root = root.canonicalize().map_err(ScanError::Io)?;
    let excludes = options.excluded();
    let left = leftovers::find(&root, &excludes, journal_dir, &env.home);
    left.map_err(ScanError::Io)?.into_iter().for_each(emit);
    thread::scope(|scope| {
        scope.spawn(|| Caches { min_bytes }.each(&root, &excludes, env, emit));
        let scan = scan(&root, options, progress)?;
        let ctx = Ctx { scan: &scan, env };
        let secrets = sensitive::Guard.detect(&ctx).forbids;
        let secrets: HashSet<PathBuf> = secrets.into_iter().map(|(path, _)| path).collect();
        let emit = |p: Proposal| {
            if p.size >= MIN_WORTHWHILE && !secrets.contains(&p.path) {
                emit(p);
            }
        };
        let media: Box<dyn Detector> = Box::new(LargeMedia { min_bytes });
        run(&[media], &ctx).into_iter().for_each(emit);
        Generated { min_bytes }.each(&ctx, &emit);
        Ok(scan)
    })
}

/// Safest first, then largest first.
pub fn sort(rows: &mut [Proposal]) {
    rows.sort_by(|a, b| {
        let key = |p: &Proposal| (p.risk, Reverse(p.size));
        key(a).cmp(&key(b)).then_with(|| a.path.cmp(&b.path))
    });
}
