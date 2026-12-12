//! Loose files that have a folder waiting for them. Never invents new folders.

use std::fs;
use std::path::PathBuf;

use super::{Ctx, Detector, Findings};
use crate::filetype::{self, FileType};
use crate::model::{Action, Proposal};
use crate::scan::EntryKind;
use crate::text;

pub struct Misplaced;

impl Detector for Misplaced {
    fn id(&self) -> &'static str {
        "misplaced"
    }

    fn title(&self) -> &'static str {
        text::TITLE_MISPLACED
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let folders = Folders::of(ctx);
        let mut findings = Findings::default();
        for e in &ctx.scan.entries {
            if e.kind != EntryKind::File || e.depth != 1 || e.project.is_some() {
                continue;
            }
            let file_type = filetype::of(&e.path);
            let Some(to_dir) = folders.for_type(file_type) else {
                continue;
            };
            let mut p = Proposal::new(e, self.id(), text::misplaced(file_type));
            p.suggested = Some(Action::Move { to_dir });
            findings.proposals.push(p);
        }
        findings
    }
}

struct Folders {
    /// Folders directly inside the scanned one.
    existing: Vec<PathBuf>,
    /// `~/Pictures`, when scanning `~/Downloads`.
    pictures: Option<PathBuf>,
}

impl Folders {
    fn of(ctx: &Ctx) -> Self {
        let listing = fs::read_dir(&ctx.scan.root).into_iter().flatten().flatten();
        let mut existing: Vec<PathBuf> = listing
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        existing.sort();
        let pictures = ctx.env.home.join("Pictures");
        let is_downloads = ctx.scan.root == ctx.env.home.join("Downloads");
        Folders {
            existing,
            pictures: (is_downloads && pictures.is_dir()).then_some(pictures),
        }
    }

    fn for_type(&self, file_type: FileType) -> Option<PathBuf> {
        if file_type == FileType::Image && self.pictures.is_some() {
            return self.pictures.clone();
        }
        let names: &[&str] = match file_type {
            FileType::Image => &["images", "pictures", "photos"],
            FileType::Video => &["videos", "movies"],
            FileType::Audio => &["audio", "music"],
            FileType::Document => &["documents"],
            FileType::Archive => &["archives"],
            FileType::Font => &["fonts"],
            FileType::Other => &[],
        };
        names
            .iter()
            .find_map(|name| {
                let mut folders = self.existing.iter();
                folders.find(|f| f.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            })
            .cloned()
    }
}
