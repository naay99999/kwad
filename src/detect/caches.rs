//! Caches in the home folder. Everything here goes to the Trash at most, because
//! an app may keep something in its cache that it cannot get back.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::{Ctx, Detector, Env, Findings, sensitive};
use crate::apps;
use crate::measure::{self, Contents};
use crate::model::{Action, ActionKind, FileStamp, Proposal, Risk};
use crate::scan::{Entry, EntryKind};
use crate::text;

const FOLDERS: [&str; 2] = ["Library/Caches", ".cache"];

struct Known {
    path: &'static str,
    name: &'static str,
    /// Bundle IDs; one that ends in a dot covers a whole family.
    owners: &'static [&'static str],
    cost: &'static str,
}

const KNOWN: [Known; 5] = [
    Known {
        path: "Library/Caches/com.spotify.client",
        name: "Spotify",
        owners: &["com.spotify.client"],
        cost: text::COST_SPOTIFY,
    },
    Known {
        path: "Library/Caches/Dia",
        name: "Dia",
        owners: &["company.thebrowser.dia"],
        cost: text::COST_BROWSER,
    },
    Known {
        path: "Library/Caches/ms-playwright",
        name: "Playwright",
        owners: &[],
        cost: text::COST_PLAYWRIGHT,
    },
    Known {
        path: "Library/Caches/JetBrains",
        name: "JetBrains",
        owners: &["com.jetbrains."],
        cost: text::COST_JETBRAINS,
    },
    Known {
        path: ".cache/whisper",
        name: "Whisper",
        owners: &[],
        cost: text::COST_WHISPER,
    },
];

pub struct Caches {
    pub min_bytes: u64,
}

impl Detector for Caches {
    fn id(&self) -> &'static str {
        "caches"
    }

    fn title(&self) -> &'static str {
        text::TITLE_CACHES
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let found = Mutex::new(Vec::new());
        self.each(&ctx.scan.root, &ctx.scan.excludes, ctx.env, &|p| {
            found.lock().unwrap().push(p);
        });
        let mut proposals = found.into_inner().unwrap();
        proposals.sort_by(|a, b| a.path.cmp(&b.path));
        Findings {
            proposals,
            forbids: vec![],
        }
    }
}

impl Caches {
    /// Calls `emit` with each finding as soon as it is measured, from any thread.
    /// Does not need a scan, because caches are always in the same places.
    pub fn each(
        &self,
        root: &Path,
        excludes: &[PathBuf],
        env: &Env,
        emit: &(dyn Fn(Proposal) + Sync),
    ) {
        if root != env.home {
            return;
        }
        let children = FOLDERS.iter().flat_map(|folder| {
            let children = fs::read_dir(env.home.join(folder));
            children.into_iter().flatten().flatten()
        });
        let is_dir = |e: &fs::DirEntry| e.file_type().is_ok_and(|t| t.is_dir());
        let mut folders: Vec<PathBuf> = children.filter(is_dir).map(|e| e.path()).collect();
        folders.retain(|path| !excludes.iter().any(|x| path.starts_with(x)));
        measure::each(&folders, &|i, contents| {
            let proposal = contents.and_then(|c| self.proposal(&folders[i], &c, env));
            if let Some(p) = proposal {
                emit(p);
            }
        });
    }

    fn proposal(&self, path: &Path, contents: &Contents, env: &Env) -> Option<Proposal> {
        let meta = fs::symlink_metadata(path).ok().filter(|m| m.is_dir())?;
        if contents.bytes < self.min_bytes || contents.has_git {
            return None;
        }
        let entry = Entry {
            path: path.to_path_buf(),
            kind: EntryKind::Generated,
            stamp: FileStamp::from_metadata(&meta),
            size: contents.bytes,
            modified: meta.modified().ok()?,
            depth: 1,
            project: None,
            dataless: false,
        };
        let relative = path.strip_prefix(&env.home).ok()?;
        let known = KNOWN.iter().find(|k| relative == Path::new(k.path));
        let name = path.file_name()?.to_string_lossy();
        let mut p = match known {
            Some(known) => {
                let mut p = Proposal::new(&entry, self.id(), text::known_cache(known.name));
                p.reasons.push(known.cost.into());
                p.risk = Some(Risk::Costly);
                p.suggested = Some(Action::Trash);
                p.owners = known.owners.iter().map(|id| id.to_string()).collect();
                p
            }
            None => {
                if sensitive::any_inside(path) {
                    return None;
                }
                let mut p = Proposal::new(&entry, self.id(), text::UNKNOWN_CACHE.into());
                p.reasons.extend(text::holds(contents));
                p.risk = Some(Risk::Unsure);
                if name.matches('.').count() >= 2 {
                    p.owners.push(name.to_string());
                } else {
                    p.warnings.push(text::OWNER_UNKNOWN.into());
                }
                p
            }
        };
        p.name = known.map_or(name.into_owned(), |k| k.name.into());
        p.kind = text::KIND_CACHE.into();
        p.allowed = vec![ActionKind::Trash];
        if apps::any_running(&p.owners, &env.running) {
            p.allowed.clear();
            p.suggested = None;
            p.warnings.push(text::APP_RUNNING.into());
        }
        Some(p)
    }
}
