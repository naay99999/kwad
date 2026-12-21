//! Big media files, listed without judging whether they are still needed.

use std::cmp::Reverse;

use super::{Ctx, Detector, Findings};
use crate::filetype::{self, FileType};
use crate::git::{self, Tracked};
use crate::model::{ActionKind, Proposal, Risk};
use crate::scan::EntryKind;
use crate::text;

pub const MIN_BYTES: u64 = 100_000_000;

pub struct LargeMedia {
    pub min_bytes: u64,
}

impl Detector for LargeMedia {
    fn id(&self) -> &'static str {
        "large_media"
    }

    fn title(&self) -> &'static str {
        text::TITLE_LARGE_MEDIA
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let mut findings = Findings::default();
        for e in &ctx.scan.entries {
            let is_media = matches!(
                filetype::of(&e.path),
                FileType::Image | FileType::Video | FileType::Audio
            );
            if e.kind != EntryKind::File || !is_media || e.size < self.min_bytes {
                continue;
            }
            let mut p = Proposal::new(e, self.id(), text::large_media(e.size, e.modified));
            p.kind = text::media_kind(filetype::of(&e.path)).into();
            p.risk = Some(Risk::Unsure);
            p.allowed = vec![ActionKind::Trash];
            if let Some(project) = &e.project {
                match git::tracked(&e.path, project) {
                    Tracked::Yes => {}
                    Tracked::No => p.warnings.push(text::NOT_IN_GIT.into()),
                    Tracked::Unknown => p.warnings.push(text::GIT_UNKNOWN.into()),
                }
            }
            findings.proposals.push(p);
        }
        findings.proposals.sort_by_key(|p| Reverse(p.size));
        findings
    }
}
