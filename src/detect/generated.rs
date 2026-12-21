//! Folders that tools generate inside projects: packages, build output and
//! virtual environments. The risk comes from evidence, not from the folder's name.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use super::{Ctx, Detector, Findings, sensitive};
use crate::git::{self, Tracked};
use crate::measure::{self, Contents};
use crate::model::{Action, ActionKind, FileStamp, Proof, Proposal, Risk};
use crate::scan::{Entry, EntryKind};
use crate::text;

const PACKAGE_LOCKS: [(&str, &str); 5] = [
    ("bun.lock", "bun install"),
    ("bun.lockb", "bun install"),
    ("package-lock.json", "npm ci"),
    ("pnpm-lock.yaml", "pnpm install"),
    ("yarn.lock", "yarn install"),
];
const PYTHON_LOCKS: [(&str, &str); 2] = [("uv.lock", "uv sync"), ("poetry.lock", "poetry install")];
const PYTHON_LISTS: [&str; 2] = ["requirements.txt", "pyproject.toml"];
const NEXT_CONFIGS: [&str; 4] = [
    "next.config.js",
    "next.config.mjs",
    "next.config.cjs",
    "next.config.ts",
];
pub const RECENT_DAYS: u64 = 14;

pub struct Generated {
    /// For folders that only their name suggests are build output.
    pub min_bytes: u64,
}

struct Verdict {
    kind: String,
    risk: Risk,
    reason: String,
    evidence: Vec<PathBuf>,
}

impl Verdict {
    fn new(kind: &str, risk: Risk, reason: String, evidence: Vec<PathBuf>) -> Self {
        Verdict {
            kind: kind.into(),
            risk,
            reason,
            evidence,
        }
    }
}

impl Detector for Generated {
    fn id(&self) -> &'static str {
        "generated"
    }

    fn title(&self) -> &'static str {
        text::TITLE_GENERATED
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let found = Mutex::new(Vec::new());
        self.each(ctx, &|p| found.lock().unwrap().push(p));
        let mut proposals = found.into_inner().unwrap();
        proposals.sort_by(|a, b| a.path.cmp(&b.path));
        Findings {
            proposals,
            forbids: vec![],
        }
    }
}

impl Generated {
    /// Calls `emit` with each finding as soon as it is measured, from any thread.
    pub fn each(&self, ctx: &Ctx, emit: &(dyn Fn(Proposal) + Sync)) {
        let mut candidates = Vec::new();
        for e in &ctx.scan.entries {
            if !matches!(e.kind, EntryKind::NodeModules | EntryKind::Generated) {
                continue;
            }
            let profiles = cargo_profiles(e);
            if profiles.is_empty() {
                candidates.extend(judge(e).map(|verdict| (e.clone(), verdict)));
            } else {
                candidates.extend(profiles);
            }
        }
        let folders: Vec<_> = candidates.iter().map(|(e, _)| e.path.clone()).collect();
        measure::each(&folders, &|i, contents| {
            let (e, verdict) = &candidates[i];
            let proposal = contents.and_then(|c| self.proposal(e, verdict, c, ctx));
            if let Some(p) = proposal {
                emit(p);
            }
        });
    }

    fn proposal(
        &self,
        e: &Entry,
        verdict: &Verdict,
        contents: Contents,
        ctx: &Ctx,
    ) -> Option<Proposal> {
        if contents.has_git {
            return None;
        }
        let tracked = match &e.project {
            Some(project) => git::tracks_inside(&e.path, project),
            None => Tracked::Unknown,
        };
        if tracked == Tracked::Yes {
            return None;
        }
        let mut risk = verdict.risk;
        if risk == Risk::Free && tracked == Tracked::Unknown {
            risk = Risk::Costly;
        }
        let mut p = Proposal::new(e, self.id(), verdict.reason.clone());
        p.size = contents.bytes;
        p.kind = verdict.kind.clone();
        p.risk = Some(risk);
        p.allowed = vec![ActionKind::Trash];
        match tracked {
            Tracked::No => p.reasons.push(text::NOTHING_TRACKED.into()),
            _ => p.warnings.push(text::GIT_UNKNOWN_INSIDE.into()),
        }
        match risk {
            Risk::Free => {
                p.allowed.insert(0, ActionKind::Delete);
                p.suggested = Some(Action::Delete);
                p.proof = Some(Proof {
                    project: e.project.clone(),
                    evidence: verdict.evidence.clone(),
                    contents,
                });
            }
            Risk::Costly => p.suggested = Some(Action::Trash),
            Risk::Unsure => {
                let is_environment = e.path.join("pyvenv.cfg").is_file();
                if !is_environment
                    && (contents.bytes < self.min_bytes || sensitive::any_inside(&e.path))
                {
                    return None;
                }
                p.reasons.extend(text::holds(&contents));
            }
        }
        if e.project
            .as_deref()
            .is_some_and(|project| recently_used(e, project, ctx))
        {
            p.warnings.push(text::recently_used(RECENT_DAYS));
        }
        Some(p)
    }
}

fn judge(e: &Entry) -> Option<Verdict> {
    let project = e.project.as_deref().or(e.path.parent())?;
    let beside = e.path.parent()?;
    let folder_name = e.path.file_name()?.to_string_lossy();
    let folder_name = folder_name.as_ref();
    if e.kind == EntryKind::NodeModules {
        if let Some((lock, name, command)) = nearest(&e.path, project, &PACKAGE_LOCKS) {
            let reason = text::reinstallable(name, command);
            return Some(Verdict::new(folder_name, Risk::Free, reason, vec![lock]));
        }
        let list = nearest(&e.path, project, &[("package.json", "")])?.0;
        let reason = text::no_lockfile("package.json");
        return Some(Verdict::new(folder_name, Risk::Costly, reason, vec![list]));
    }
    if e.path.join("pyvenv.cfg").is_file() {
        if let Some((lock, name, command)) = nearest(&e.path, project, &PYTHON_LOCKS) {
            let reason = text::reinstallable(name, command);
            return Some(Verdict::new(folder_name, Risk::Free, reason, vec![lock]));
        }
        let lists = PYTHON_LISTS.map(|name| (name, ""));
        return Some(match nearest(&e.path, project, &lists) {
            Some((list, name, _)) => Verdict::new(
                folder_name,
                Risk::Costly,
                text::no_lockfile(name),
                vec![list],
            ),
            None => Verdict::new(
                folder_name,
                Risk::Unsure,
                text::NO_PACKAGE_LIST.into(),
                vec![],
            ),
        });
    }
    if e.path.ends_with(".next") {
        let mut configs = NEXT_CONFIGS.iter().map(|name| beside.join(name));
        if let Some(config) = configs.find(|c| c.is_file()) {
            let name = config.file_name()?.to_string_lossy().into_owned();
            let reason = text::rebuildable("Next.js", &name, "next build");
            return Some(Verdict::new(folder_name, Risk::Free, reason, vec![config]));
        }
    }
    Some(Verdict::new(
        folder_name,
        Risk::Unsure,
        text::BUILD_NAME.into(),
        vec![],
    ))
}

/// Looks beside the folder and upwards to the project's root, where monorepos
/// keep their lockfile.
fn nearest(
    folder: &Path,
    project: &Path,
    known: &[(&'static str, &'static str)],
) -> Option<(PathBuf, &'static str, &'static str)> {
    folder
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(project))
        .find_map(|dir| {
            let mut found = known
                .iter()
                .map(|(name, command)| (dir.join(name), *name, *command));
            found.find(|(path, ..)| path.is_file())
        })
}

/// What cargo built, as `target/<profile>` or `target/<triple>/<profile>`. The
/// rest of `target` is left alone, because people put files of their own there.
fn cargo_profiles(e: &Entry) -> Vec<(Entry, Verdict)> {
    let Some(beside) = e.path.parent().filter(|_| e.path.ends_with("target")) else {
        return vec![];
    };
    let evidence = [e.path.join("CACHEDIR.TAG"), beside.join("Cargo.toml")];
    if !evidence.iter().all(|path| path.is_file()) {
        return vec![];
    }
    let is_profile = |dir: &PathBuf| dir.join(".cargo-lock").is_file();
    let mut profiles = Vec::new();
    for dir in folders(&e.path) {
        if is_profile(&dir) {
            profiles.push(dir);
        } else {
            profiles.extend(folders(&dir).into_iter().filter(is_profile));
        }
    }
    profiles.sort();
    let entry = |path: PathBuf| {
        let meta = fs::symlink_metadata(&path).ok()?;
        let mut evidence = evidence.to_vec();
        evidence.push(path.join(".cargo-lock"));
        let reason = text::rebuildable("cargo", "Cargo.toml", "cargo build");
        let entry = Entry {
            stamp: FileStamp::from_metadata(&meta),
            modified: meta.modified().unwrap_or(e.modified),
            path,
            ..e.clone()
        };
        Some((
            entry,
            Verdict::new(text::KIND_CARGO, Risk::Free, reason, evidence),
        ))
    };
    profiles.into_iter().filter_map(entry).collect()
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let listing = fs::read_dir(dir).into_iter().flatten().flatten();
    let is_dir = |e: &fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir());
    listing.filter(is_dir).map(|e| e.path()).collect()
}

fn recently_used(e: &Entry, project: &Path, ctx: &Ctx) -> bool {
    let age = Duration::from_secs(RECENT_DAYS * 86_400);
    let Some(since) = ctx.env.now.checked_sub(age) else {
        return false;
    };
    let mut files = ctx
        .scan
        .entries
        .iter()
        .filter(|o| o.kind == EntryKind::File);
    files.any(|o| o.project.as_deref() == Some(project) && o.modified >= since)
        || e.path
            .parent()
            .and_then(|dir| git::last_commit(dir, project))
            .is_some_and(|time| time >= since)
}
