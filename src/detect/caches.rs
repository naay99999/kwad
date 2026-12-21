//! Caches in the home folder. Everything here goes to the Trash at most, because
//! an app may keep something in its cache that it cannot get back.

use std::fs;
use std::path::Path;

use super::{Ctx, Detector, Findings, sensitive};
use crate::apps;
use crate::measure;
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
        let mut findings = Findings::default();
        if ctx.scan.root != ctx.env.home {
            return findings;
        }
        for folder in FOLDERS {
            let folder = ctx.env.home.join(folder);
            let excluded = |path: &Path| ctx.scan.excludes.iter().any(|x| path.starts_with(x));
            for child in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = child.path();
                if !excluded(&path) {
                    findings.proposals.extend(self.proposal(&path, ctx));
                }
            }
        }
        findings
    }
}

impl Caches {
    fn proposal(&self, path: &Path, ctx: &Ctx) -> Option<Proposal> {
        let meta = fs::symlink_metadata(path).ok().filter(|m| m.is_dir())?;
        let contents = measure::contents(path)?;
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
            contents: None,
        };
        let relative = path.strip_prefix(&ctx.env.home).ok()?;
        let known = KNOWN.iter().find(|k| relative == Path::new(k.path));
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
                p.reasons.extend(text::holds(&contents));
                p.risk = Some(Risk::Unsure);
                let name = path.file_name()?.to_string_lossy();
                if name.matches('.').count() >= 2 {
                    p.owners.push(name.into_owned());
                } else {
                    p.warnings.push(text::OWNER_UNKNOWN.into());
                }
                p
            }
        };
        p.allowed = vec![ActionKind::Trash];
        if apps::any_running(&p.owners, &ctx.env.running) {
            p.allowed.clear();
            p.suggested = None;
            p.warnings.push(text::APP_RUNNING.into());
        }
        Some(p)
    }
}
