//! Turns the user's choices into a checked plan. The executor accepts only a
//! [`ConfirmedPlan`], and the only way to get one is the user pressing `y`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::model::{Action, FileStamp, Proof, Proposal};
use crate::text;

#[derive(Clone, Debug)]
pub struct PlannedOp {
    pub path: PathBuf,
    pub stamp: FileStamp,
    pub size: u64,
    pub action: Action,
    /// The new path; `None` when trashing or deleting.
    pub target: Option<PathBuf>,
    /// For a copy being trashed: the identical files that stay.
    pub survivors: Vec<(PathBuf, FileStamp)>,
    /// Always there when deleting for good.
    pub proof: Option<Proof>,
    pub owners: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Issue {
    NameConflict { path: PathBuf, target: PathBuf },
    NotAllowed(PathBuf),
    CrossVolume(PathBuf),
    NoSurvivor(Vec<PathBuf>),
    InvalidName(PathBuf),
}

#[derive(Debug)]
pub struct DraftPlan {
    root: PathBuf,
    ops: Vec<PlannedOp>,
    new_dirs: Vec<PathBuf>,
    issues: Vec<Issue>,
    warnings: Vec<String>,
}

/// Proof that the user confirmed what is on screen.
#[derive(Debug)]
pub struct UserConfirmation(());

impl UserConfirmation {
    /// `ั` is the same key on a Thai keyboard. Enter is left out on purpose, so
    /// that pressing it twice never confirms anything.
    pub fn from_key(k: &KeyEvent) -> Option<Self> {
        let pressed = k.kind == KeyEventKind::Press && k.modifiers == KeyModifiers::NONE;
        (pressed && matches!(k.code, KeyCode::Char('y' | 'ั'))).then_some(UserConfirmation(()))
    }
}

/// A plan without issues that the user confirmed.
#[derive(Debug)]
pub struct ConfirmedPlan(DraftPlan);

impl ConfirmedPlan {
    pub(crate) fn into_parts(self) -> (PathBuf, Vec<PlannedOp>) {
        (self.0.root, self.0.ops)
    }
}

impl DraftPlan {
    pub fn ops(&self) -> &[PlannedOp] {
        &self.ops
    }

    pub fn new_dirs(&self) -> &[PathBuf] {
        &self.new_dirs
    }

    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn bytes(&self, action: &Action) -> u64 {
        let ops = self.ops.iter().filter(|op| op.action == *action);
        ops.map(|op| op.size).sum()
    }

    /// Gives the draft back if it has issues or nothing to do.
    pub fn confirm(self, _: UserConfirmation) -> Result<ConfirmedPlan, DraftPlan> {
        if self.ops.is_empty() || !self.issues.is_empty() {
            return Err(self);
        }
        Ok(ConfirmedPlan(self))
    }
}

/// `choices` pairs an index into `proposals` with the action the user picked.
pub fn draft(root: &Path, proposals: &[Proposal], choices: &[(usize, Action)]) -> DraftPlan {
    let trashed: HashSet<&Path> = choices
        .iter()
        .filter(|(_, action)| *action == Action::Trash)
        .map(|(i, _)| proposals[*i].path.as_path())
        .collect();
    let mut plan = DraftPlan {
        root: root.to_path_buf(),
        ops: vec![],
        new_dirs: vec![],
        issues: vec![],
        warnings: vec![],
    };

    let mut targets = HashSet::new();
    for (i, action) in choices {
        let p = &proposals[*i];
        let unproven = *action == Action::Delete && p.proof.is_none();
        if !p.allowed.contains(&action.kind()) || unproven {
            plan.issues.push(Issue::NotAllowed(p.path.clone()));
            continue;
        }
        let target = match target(root, p, action) {
            Ok(target) => target,
            Err(issue) => {
                plan.issues.push(issue);
                continue;
            }
        };
        if let Some(target) = &target {
            let exists = target.symlink_metadata().is_ok() && !trashed.contains(target.as_path());
            // macOS volumes usually ignore case in names.
            let is_new = targets.insert(target.to_string_lossy().to_lowercase());
            if exists || !is_new {
                plan.issues.push(Issue::NameConflict {
                    path: p.path.clone(),
                    target: target.clone(),
                });
            }
            let dir = target.parent().unwrap_or(root).to_path_buf();
            if !dir.exists() && !plan.new_dirs.contains(&dir) {
                plan.new_dirs.push(dir);
            }
        }
        add_warnings(p, action, &trashed, &mut plan.warnings);
        plan.ops.push(PlannedOp {
            path: p.path.clone(),
            stamp: p.stamp.clone(),
            size: p.size,
            action: action.clone(),
            target,
            survivors: vec![],
            proof: p.proof.clone(),
            owners: p.owners.clone(),
        });
    }

    keep_survivors(proposals, &trashed, &mut plan);
    // Copies go first, while the file that stays is still where it was scanned.
    plan.ops.sort_by_key(|op| op.action != Action::Trash);
    plan
}

fn target(root: &Path, p: &Proposal, action: &Action) -> Result<Option<PathBuf>, Issue> {
    let invalid = || Issue::InvalidName(p.path.clone());
    match action {
        Action::Delete | Action::Trash => Ok(None),
        Action::Rename { new_name } => {
            if matches!(new_name.as_str(), "" | "." | "..") || new_name.contains(['/', '\0']) {
                return Err(invalid());
            }
            Ok(Some(p.path.with_file_name(new_name)))
        }
        Action::Move { to_dir } => {
            let dir = root.join(to_dir); // an absolute `to_dir` replaces `root`
            let nearest = dir.ancestors().find_map(|a| fs::metadata(a).ok());
            let nearest = nearest.ok_or_else(invalid)?;
            if !nearest.is_dir() {
                return Err(invalid());
            }
            if nearest.dev() != p.stamp.dev {
                return Err(Issue::CrossVolume(p.path.clone()));
            }
            let name = p.path.file_name().ok_or_else(invalid)?;
            Ok(Some(dir.join(name)))
        }
    }
}

fn add_warnings(p: &Proposal, action: &Action, trashed: &HashSet<&Path>, out: &mut Vec<String>) {
    let name = p.path.file_name().unwrap_or_default().to_string_lossy();
    out.extend(p.warnings.iter().map(|w| format!("{name}: {w}")));
    let evidence_goes = p
        .evidence
        .iter()
        .any(|e| e.ancestors().any(|a| trashed.contains(a)));
    if *action == Action::Trash && evidence_goes {
        out.push(format!("{name}: {}", text::EVIDENCE_TRASHED));
    }
}

fn keep_survivors(proposals: &[Proposal], trashed: &HashSet<&Path>, plan: &mut DraftPlan) {
    let mut groups: BTreeMap<u64, Vec<&Proposal>> = BTreeMap::new();
    for p in proposals {
        if let Some(group) = p.keep_one_of {
            groups.entry(group).or_default().push(p);
        }
    }
    let mut survivors_of: HashMap<&Path, Vec<(PathBuf, FileStamp)>> = HashMap::new();
    for group in groups.into_values() {
        let (gone, kept): (Vec<&Proposal>, Vec<&Proposal>) = group
            .into_iter()
            .partition(|p| trashed.contains(p.path.as_path()));
        if gone.is_empty() {
            continue;
        }
        if kept.is_empty() {
            let paths = gone.iter().map(|p| p.path.clone()).collect();
            plan.issues.push(Issue::NoSurvivor(paths));
        }
        let kept: Vec<_> = kept
            .iter()
            .map(|p| (p.path.clone(), p.stamp.clone()))
            .collect();
        for p in gone {
            survivors_of.insert(&p.path, kept.clone());
        }
    }
    for op in &mut plan.ops {
        if op.action == Action::Trash {
            op.survivors = survivors_of.remove(op.path.as_path()).unwrap_or_default();
        }
    }
}
