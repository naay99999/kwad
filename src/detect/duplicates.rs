//! Files with identical bytes, and numbered names that only look like copies.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use chrono::{DateTime, Local};
use regex::Regex;

use super::{Ctx, Detector, Findings};
use crate::filetype::{self, FileType};
use crate::model::{Action, Proposal};
use crate::scan::{Entry, EntryKind};
use crate::text;

/// `photo (1)` → `photo`
static NUMBERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+) \(\d+\)$").unwrap());

pub struct Duplicates;

impl Detector for Duplicates {
    fn id(&self) -> &'static str {
        "duplicates"
    }

    fn title(&self) -> &'static str {
        text::TITLE_DUPLICATES
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let files: Vec<&Entry> = ctx
            .scan
            .entries
            .iter()
            .filter(|e| e.kind == EntryKind::File && e.project.is_none())
            .collect();
        let groups = identical_groups(&files);

        let mut findings = Findings::default();
        for (id, group) in groups.iter().enumerate() {
            // Sorted so that files which belong to a folder come first: one of
            // them is kept, and the others are not offered at all.
            let first_loose = group.iter().position(|e| stands_alone(e));
            let Some(first_loose) = first_loose else {
                continue;
            };
            let shown = &group[first_loose.saturating_sub(1)..];
            if shown.len() < 2 {
                continue;
            }
            let keeper = shown[0];
            let keeper_name = keeper.path.strip_prefix(&ctx.scan.root);
            let keeper_name = keeper_name.unwrap_or(&keeper.path).to_string_lossy();
            for (i, e) in shown.iter().enumerate() {
                let reason = if i == 0 {
                    text::has_copies(shown.len() - 1)
                } else {
                    text::identical_to(&keeper_name)
                };
                let mut p = Proposal::new(e, self.id(), reason);
                p.suggested = (i > 0).then_some(Action::Trash);
                p.keep_one_of = Some(id as u64);
                findings.proposals.push(p);
            }
        }
        findings
            .proposals
            .extend(misleading_names(&files, self.id()));
        findings
    }
}

/// Groups of two or more files with the same bytes, the one to keep first.
fn identical_groups<'a>(files: &[&'a Entry]) -> Vec<Vec<&'a Entry>> {
    let mut by_size: BTreeMap<u64, Vec<&Entry>> = BTreeMap::new();
    let mut inodes = HashSet::new();
    for &e in files {
        // A second hard link is the same file, not a copy.
        if e.size > 0 && !e.dataless && inodes.insert((e.stamp.dev, e.stamp.ino)) {
            by_size.entry(e.size).or_default().push(e);
        }
    }
    let mut groups = Vec::new();
    for same_size in by_size.into_values().filter(|g| g.len() > 1) {
        let mut by_hash: BTreeMap<[u8; 32], Vec<&Entry>> = BTreeMap::new();
        for e in same_size {
            if let Ok(hash) = hash(&e.path) {
                by_hash.entry(hash).or_default().push(e);
            }
        }
        groups.extend(by_hash.into_values().filter(|g| g.len() > 1));
    }
    for group in &mut groups {
        group.sort_by_key(|e| {
            let numbered = original_name(&e.path).is_some();
            (stands_alone(e), numbered, e.modified, &e.path)
        });
    }
    groups.sort_by_key(|g| &g[0].path);
    groups
}

/// Whether a file makes sense on its own. Text and code inside a folder are part
/// of a set (a kit, a backup, a website) that breaks when one of them goes.
fn stands_alone(e: &Entry) -> bool {
    e.depth == 1
        || filetype::of(&e.path) != FileType::Other
        || matches!(filetype::extension(&e.path).as_str(), "dmg" | "pkg")
}

fn hash(path: &Path) -> io::Result<[u8; 32]> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(File::open(path)?)?;
    Ok(*hasher.finalize().as_bytes())
}

/// For `x (1).png`, the path of `x.png` beside it, whether or not it exists.
fn original_name(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?;
    let base = NUMBERED.captures(stem)?.get(1)?.as_str();
    Some(with_stem(path, base))
}

fn with_stem(path: &Path, stem: &str) -> PathBuf {
    match path.extension() {
        Some(ext) => path.with_file_name(format!("{stem}.{}", ext.to_string_lossy())),
        None => path.with_file_name(stem),
    }
}

/// Suggests a dated name for `x (1).png` when `x.png` holds something else.
fn misleading_names(files: &[&Entry], detector: &'static str) -> Vec<Proposal> {
    let by_path: BTreeMap<&Path, &Entry> = files.iter().map(|e| (e.path.as_path(), *e)).collect();
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let mut proposals = Vec::new();
    for e in files {
        let Some(original) = original_name(&e.path).and_then(|p| by_path.get(p.as_path())) else {
            continue;
        };
        if !known_different(e, original) {
            continue;
        }
        let Some(new_path) = dated_name(e, &original.path, &taken) else {
            continue;
        };
        let name = |p: &Path| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let mut p = Proposal::new(e, detector, text::only_name_matches(&name(&original.path)));
        p.suggested = Some(Action::Rename {
            new_name: name(&new_path),
        });
        taken.insert(new_path);
        proposals.push(p);
    }
    proposals
}

fn known_different(a: &Entry, b: &Entry) -> bool {
    if a.size != b.size {
        return true;
    }
    if a.dataless || b.dataless {
        return false;
    }
    matches!((hash(&a.path), hash(&b.path)), (Ok(x), Ok(y)) if x != y)
}

fn dated_name(e: &Entry, original: &Path, taken: &HashSet<PathBuf>) -> Option<PathBuf> {
    let date = DateTime::<Local>::from(e.modified).format("%Y-%m-%d");
    let base = format!("{} {date}", original.file_stem()?.to_str()?);
    let candidates = (1..100).map(|n| match n {
        1 => with_stem(original, &base),
        n => with_stem(original, &format!("{base} {n}")),
    });
    candidates
        .into_iter()
        .find(|p| !taken.contains(p) && p.symlink_metadata().is_err())
}
