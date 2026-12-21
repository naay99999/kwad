//! Detectors look at a scan and propose changes. They only ever read.
//!
//! To add one: write a module with a [`Detector`] and add it to [`tidy`] or [`free`].

pub mod caches;
pub mod duplicates;
pub mod generated;
pub mod installers;
pub mod large_media;
pub mod leftovers;
pub mod misplaced;
pub mod sensitive;

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::SystemTime;

use crate::model::{Action, ActionKind, Proposal};
use crate::scan::Scan;

pub struct Env {
    pub home: PathBuf,
    pub app_dirs: Vec<PathBuf>,
    pub now: SystemTime,
    /// Bundle IDs of the apps that are running.
    pub running: HashSet<String>,
}

pub struct Ctx<'a> {
    pub scan: &'a Scan,
    pub env: &'a Env,
}

#[derive(Default)]
pub struct Findings {
    pub proposals: Vec<Proposal>,
    /// Actions no detector may offer for an item, even without a row of its own.
    pub forbids: Vec<(PathBuf, ActionKind)>,
}

pub trait Detector {
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn detect(&self, ctx: &Ctx) -> Findings;
}

/// For organising a folder. Ordered by priority, which is also the order on screen.
pub fn tidy() -> Vec<Box<dyn Detector>> {
    vec![
        Box::new(sensitive::Sensitive),
        Box::new(duplicates::Duplicates),
        Box::new(installers::Installers),
        Box::new(misplaced::Misplaced),
    ]
}

/// For freeing space. Every row of these detectors has a risk.
pub fn free() -> Vec<Box<dyn Detector>> {
    let min_bytes = large_media::MIN_BYTES;
    vec![
        Box::new(sensitive::Guard),
        Box::new(generated::Generated { min_bytes }),
        Box::new(caches::Caches { min_bytes }),
        Box::new(large_media::LargeMedia { min_bytes }),
    ]
}

/// Smaller items free nothing worth a decision. Monorepos have many of them.
pub const MIN_WORTHWHILE: u64 = 1_000_000;

/// Runs the detectors for freeing space: safest first, then largest first.
pub fn free_space(ctx: &Ctx) -> Vec<Proposal> {
    let mut rows = run(&free(), ctx);
    // Nothing can be done here about items that may not be trashed, except for
    // caches, where the user can quit the app.
    rows.retain(|p| p.size >= MIN_WORTHWHILE);
    rows.retain(|p| !p.allowed.is_empty() || !p.owners.is_empty());
    rows.sort_by_key(|p| (p.risk, Reverse(p.size)));
    rows
}

/// Runs the detectors and merges their findings into one row per item: the first
/// detector owns the row, and an action survives only if every detector allows it.
pub fn run(detectors: &[Box<dyn Detector>], ctx: &Ctx) -> Vec<Proposal> {
    let mut rows: Vec<Vec<Proposal>> = Vec::new();
    let mut row_of: HashMap<PathBuf, usize> = HashMap::new();
    let mut forbidden: HashMap<PathBuf, Vec<ActionKind>> = HashMap::new();
    for detector in detectors {
        let findings = detector.detect(ctx);
        for (path, kind) in findings.forbids {
            forbidden.entry(path).or_default().push(kind);
        }
        for p in findings.proposals {
            let i = *row_of.entry(p.path.clone()).or_insert_with(|| {
                rows.push(Vec::new());
                rows.len() - 1
            });
            rows[i].push(p);
        }
    }
    let mut rows: Vec<Proposal> = rows
        .into_iter()
        .filter_map(|found| {
            let forbidden = forbidden.get(&found.first()?.path);
            merge(found, forbidden.map_or(&[], Vec::as_slice))
        })
        .collect();
    protect_copies(&mut rows);
    rows
}

/// What may not be trashed under one name may not be trashed under another.
fn protect_copies(rows: &mut [Proposal]) {
    let protected: HashSet<u64> = rows
        .iter()
        .filter(|p| !p.allowed.contains(&ActionKind::Trash))
        .filter_map(|p| p.keep_one_of)
        .collect();
    for p in rows {
        if p.keep_one_of
            .is_some_and(|group| protected.contains(&group))
        {
            p.allowed.retain(|a| *a != ActionKind::Trash);
            p.suggested.take_if(|a| *a == Action::Trash);
        }
    }
}

fn merge(found: Vec<Proposal>, forbidden: &[ActionKind]) -> Option<Proposal> {
    // The copy that a detector wants to keep must not be trashed on another's advice.
    let is_keeper = found
        .iter()
        .any(|p| p.keep_one_of.is_some() && p.suggested.is_none());
    let suggestions: Vec<_> = found.iter().filter_map(|p| p.suggested.clone()).collect();
    let mut row = found.into_iter().reduce(|mut row, p| {
        row.reasons.extend(p.reasons);
        row.warnings.extend(p.warnings);
        row.evidence.extend(p.evidence);
        row.allowed.retain(|a| p.allowed.contains(a));
        row.keep_one_of = row.keep_one_of.or(p.keep_one_of);
        row
    })?;
    row.allowed.retain(|a| !forbidden.contains(a));
    row.suggested = suggestions
        .into_iter()
        .find(|a| row.allowed.contains(&a.kind()) && !(is_keeper && *a == Action::Trash));
    Some(row)
}
