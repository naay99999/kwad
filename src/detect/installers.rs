//! Archives that were already extracted and installers of installed apps.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use zip::ZipArchive;

use super::{Ctx, Detector, Findings};
use crate::filetype;
use crate::model::{Action, Proposal};
use crate::scan::{self, Entry, EntryKind};
use crate::text;

/// Words in installer names that are not part of the app's name.
const NOISE: [&str; 14] = [
    "arm64",
    "aarch64",
    "x64",
    "x86",
    "x86_64",
    "universal",
    "intel",
    "mac",
    "macos",
    "darwin",
    "osx",
    "installer",
    "setup",
    "latest",
];
static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(\.\d+)+").unwrap());

pub struct Installers;

impl Detector for Installers {
    fn id(&self) -> &'static str {
        "installers"
    }

    fn title(&self) -> &'static str {
        text::TITLE_INSTALLERS
    }

    fn detect(&self, ctx: &Ctx) -> Findings {
        let apps = installed_apps(&ctx.env.app_dirs);
        let mut findings = Findings::default();
        for e in &ctx.scan.entries {
            if e.kind != EntryKind::File || e.project.is_some() || e.dataless {
                continue;
            }
            let found = match filetype::extension(&e.path).as_str() {
                "zip" => check_zip(e, &apps),
                "dmg" | "pkg" => {
                    let stem = e.path.file_stem().unwrap_or_default().to_string_lossy();
                    installed(&app_key(&stem), &stem, &apps).map(|reason| (reason, vec![]))
                }
                _ => None,
            };
            if let Some((reason, evidence)) = found {
                let mut p = Proposal::new(e, self.id(), reason);
                p.suggested = Some(Action::Trash);
                p.evidence = evidence;
                findings.proposals.push(p);
            }
        }
        findings
    }
}

struct App {
    /// `ExampleApp.app`
    name: String,
    key: String,
    version: Option<String>,
}

fn installed_apps(dirs: &[PathBuf]) -> Vec<App> {
    let mut apps = Vec::new();
    for path in dirs.iter().filter_map(|d| fs::read_dir(d).ok()).flatten() {
        let Ok(path) = path.map(|e| e.path()) else {
            continue;
        };
        let (Some(name), Some(stem)) = (path.file_name(), path.file_stem()) else {
            continue;
        };
        if filetype::extension(&path) != "app" {
            continue;
        }
        let info = plist::Value::from_file(path.join("Contents/Info.plist")).ok();
        let version = info.as_ref().and_then(|v| {
            let version = v.as_dictionary()?.get("CFBundleShortVersionString")?;
            version.as_string().map(str::to_string)
        });
        apps.push(App {
            name: name.to_string_lossy().into_owned(),
            key: letters_and_digits(&stem.to_string_lossy()),
            version,
        });
    }
    apps
}

fn letters_and_digits(s: &str) -> String {
    let kept = s.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

/// `ExampleApp-0.78.0-arm64` → `exampleapp`, comparable with an installed app's name.
pub fn app_key(file_stem: &str) -> String {
    let words = file_stem
        .split(['-', '_', '.', ' '])
        .map(letters_and_digits);
    let is_version = |w: &str| {
        let w = w.strip_prefix('v').unwrap_or(w);
        w.starts_with(|c: char| c.is_ascii_digit())
    };
    words
        .enumerate()
        // The first word is always part of the name: 1Password.
        .take_while(|(i, w)| *i == 0 || !(is_version(w) || NOISE.contains(&w.as_str())))
        .map(|(_, w)| w)
        .collect()
}

/// The reason to trash an installer for `key`, unless it is newer than the app.
fn installed(key: &str, file_stem: &str, apps: &[App]) -> Option<String> {
    let app = apps.iter().find(|a| !key.is_empty() && a.key == key)?;
    let offered = VERSION.find(file_stem).map(|m| m.as_str());
    if let (Some(offered), Some(current)) = (offered, &app.version)
        && numbers(offered) > numbers(current)
    {
        return None;
    }
    Some(text::already_installed(&app.name, app.version.as_deref()))
}

/// `1.10.0` → `[1, 10]`, so that 1.10 = 1.10.0 and 1.9 < 1.10.
fn numbers(version: &str) -> Vec<u64> {
    let parts = version.split(|c: char| !c.is_ascii_digit());
    let mut numbers: Vec<u64> = parts.map_while(|p| p.parse().ok()).collect();
    while numbers.last() == Some(&0) {
        numbers.pop();
    }
    numbers
}

struct Packed {
    path: PathBuf,
    size: u64,
    crc: u32,
}

fn check_zip(e: &Entry, apps: &[App]) -> Option<(String, Vec<PathBuf>)> {
    let files = read_listing(&e.path).ok().flatten()?;
    if files.is_empty() {
        return None;
    }
    let stem = e.path.file_stem()?.to_string_lossy();
    let parent = e.path.parent()?;
    let tops: BTreeSet<_> = files.iter().filter_map(|f| f.path.iter().next()).collect();
    let only_top = match tops.len() {
        1 if files.iter().all(|f| f.path.iter().count() > 1) => tops.first().map(Path::new),
        _ => None,
    };

    for base in [parent.join(&*stem), parent.to_path_buf()] {
        if let Some(extracted) = all_extracted(&files, &base) {
            let folder = if base == parent {
                only_top.map(|t| t.to_string_lossy())
            } else {
                Some(stem.clone())
            };
            let reason = text::already_extracted(folder.as_deref(), files.len());
            return Some((reason, extracted));
        }
    }

    let app = only_top.filter(|t| filetype::extension(t) == "app")?;
    let key = letters_and_digits(&app.file_stem()?.to_string_lossy());
    Some((installed(&key, &stem, apps)?, vec![]))
}

/// The files in an archive, or `None` if it holds anything we cannot verify.
fn read_listing(path: &Path) -> io::Result<Option<Vec<Packed>>> {
    let mut archive = ZipArchive::new(BufReader::new(File::open(path)?))?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index_raw(i)?;
        // macOS often stores UTF-8 names without flagging them as UTF-8.
        let Ok(name) = std::str::from_utf8(file.name_raw()) else {
            return Ok(None);
        };
        let path = PathBuf::from(name);
        let is_safe = path.components().all(|c| matches!(c, Component::Normal(_)));
        if !is_safe || file.is_symlink() {
            return Ok(None);
        }
        let is_metadata = path.starts_with("__MACOSX") || path.ends_with(".DS_Store");
        if !file.is_dir() && !is_metadata {
            files.push(Packed {
                path,
                size: file.size(),
                crc: file.crc32(),
            });
        }
    }
    Ok(Some(files))
}

/// Where every file was extracted to under `base`, if all of them are still intact.
fn all_extracted(files: &[Packed], base: &Path) -> Option<Vec<PathBuf>> {
    let paths: Vec<PathBuf> = files.iter().map(|f| base.join(&f.path)).collect();
    // Compare every size before reading any content.
    let same_size = files.iter().zip(&paths).all(|(f, path)| {
        fs::symlink_metadata(path)
            .is_ok_and(|m| m.is_file() && m.len() == f.size && !scan::is_dataless(&m))
    });
    let same_content = || {
        let mut pairs = files.iter().zip(&paths);
        pairs.all(|(f, path)| crc32(path).is_ok_and(|crc| crc == f.crc))
    };
    (same_size && same_content()).then_some(paths)
}

fn crc32(path: &Path) -> io::Result<u32> {
    let mut file = File::open(path)?;
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hasher.finalize()),
            n => hasher.update(&buffer[..n]),
        }
    }
}
