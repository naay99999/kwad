//! Secrets that must never be trashed. Reasons name the rule, never the content.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::{Ctx, Detector, Findings};
use crate::filetype::{self, FileType};
use crate::measure;
use crate::model::{Action, ActionKind, Proposal};
use crate::scan::{Entry, EntryKind, is_dataless};
use crate::text;

const FOLDER: &str = "_Sensitive";
const EXTENSIONS: [&str; 9] = [
    "p8", "p12", "pfx", "pem", "key", "jks", "keystore", "ovpn", "env",
];
/// Keys are small; larger files are not worth opening.
const MAX_KEY_FILE: u64 = 64 * 1024;

static SEPARATORS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[-_. ]+").unwrap());
static NAMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "recovery code|recovery key|recovery kit|backup code|credential|secret|service account\
         |private key|password|seed phrase|id rsa|id ed25519|รหัสผ่าน",
    )
    .unwrap()
});

pub struct Sensitive;

impl Detector for Sensitive {
    fn id(&self) -> &'static str {
        "sensitive"
    }

    fn title(&self) -> &'static str {
        text::TITLE_SENSITIVE
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let mut findings = Findings::default();
        for e in &ctx.scan.entries {
            if e.path.components().any(|c| c.as_os_str() == FOLDER) {
                // Already where it belongs, but still off limits for other detectors.
                findings.forbids.push((e.path.clone(), ActionKind::Trash));
                continue;
            }
            if e.kind != EntryKind::File || e.project.is_some() {
                continue;
            }
            if let Some(reason) = reason(&e.path, e.size, e.dataless) {
                let mut p = Proposal::new(e, self.id(), reason);
                p.allowed.retain(|a| *a != ActionKind::Trash);
                match top_folder(e, &ctx.scan.root) {
                    None => {
                        p.suggested = Some(Action::Move {
                            to_dir: ctx.scan.root.join(FOLDER),
                        });
                    }
                    // Likely part of a set, such as a backup: let the user decide.
                    Some(folder) => p.warnings.push(text::breaks_up_folder(&folder)),
                }
                findings.proposals.push(p);
            }
        }
        findings
    }
}

/// The folder directly inside `root` that contains `e`, if any.
fn top_folder(e: &Entry, root: &Path) -> Option<String> {
    let first = e.path.strip_prefix(root).ok()?.iter().next()?;
    (e.depth > 1).then(|| first.to_string_lossy().into_owned())
}

/// Keeps other detectors from trashing secrets, without rows of its own.
pub struct Guard;

impl Detector for Guard {
    fn id(&self) -> &'static str {
        "guard"
    }

    fn title(&self) -> &'static str {
        text::TITLE_SENSITIVE
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let found = Sensitive.detect(ctx);
        let secrets = found.proposals.into_iter().map(|p| p.path);
        let paths = secrets.chain(found.forbids.into_iter().map(|(path, _)| path));
        let both = |path: PathBuf| {
            [
                (path.clone(), ActionKind::Trash),
                (path, ActionKind::Delete),
            ]
        };
        Findings {
            proposals: vec![],
            forbids: paths.flat_map(both).collect(),
        }
    }
}

/// Whether a folder holds a secret, or could not be checked for one.
pub fn any_inside(folder: &Path) -> bool {
    !measure::walk(folder, &mut |path, meta| {
        path.file_name().is_none_or(|name| name != FOLDER)
            && (!meta.is_file() || reason(path, meta.len(), is_dataless(meta)).is_none())
    })
}

fn reason(path: &Path, size: u64, dataless: bool) -> Option<String> {
    let is_recording = matches!(filetype::of(path), FileType::Video | FileType::Audio);
    if !is_recording {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let name = SEPARATORS.replace_all(&name, " ");
        if let Some(word) = NAMES.find(&name) {
            return Some(text::sensitive_name(word.as_str()));
        }
    }
    let ext = filetype::extension(path);
    if EXTENSIONS.contains(&ext.as_str()) && !is_keynote(path, dataless, &ext) {
        return Some(text::sensitive_extension(&ext));
    }
    if dataless || size > MAX_KEY_FILE {
        return None;
    }
    let head = read_head(path).ok()?;
    let head = String::from_utf8_lossy(&head);
    (head.contains("-----BEGIN") && head.contains("PRIVATE KEY-----")).then(text::sensitive_header)
}

/// Keynote documents also end in `.key`; they are zip archives.
fn is_keynote(path: &Path, dataless: bool, ext: &str) -> bool {
    let mut magic = [0; 4];
    ext == "key"
        && !dataless
        && File::open(path)
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_ok()
        && &magic == b"PK\x03\x04"
}

fn read_head(path: &Path) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    File::open(path)?.take(4096).read_to_end(&mut head)?;
    Ok(head)
}
