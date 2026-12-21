//! Every string the user sees, in one place so another language can be added.

use std::io;
use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Local};

use crate::exec::Outcome;
use crate::filetype::FileType;
use crate::measure::Contents;
use crate::model::{Action, ActionKind, Risk};
use crate::plan::Issue;
use crate::scan::ScanError;

pub const TITLE_SENSITIVE: &str = "Sensitive";

pub fn sensitive_name(word: &str) -> String {
    format!("Name suggests a secret ({word})")
}

pub fn sensitive_extension(ext: &str) -> String {
    format!(".{ext} files often hold secrets")
}

pub fn sensitive_header() -> String {
    "Contains a private key".into()
}

pub fn breaks_up_folder(folder: &str) -> String {
    format!("Part of the {folder} folder; moving it out leaves that folder incomplete")
}

pub const TITLE_DUPLICATES: &str = "Duplicates";

/// True whichever of the copies the user decides to keep.
pub fn has_copies(count: usize) -> String {
    let copies = if count == 1 { "copy" } else { "copies" };
    format!("{count} other identical {copies}")
}

pub fn identical_to(name: &str) -> String {
    format!("Identical to {name}")
}

pub fn only_name_matches(name: &str) -> String {
    format!("Named like {name}, but the content is different")
}

pub const TITLE_INSTALLERS: &str = "Installers & zips";

pub fn already_extracted(folder: Option<&str>, files: usize) -> String {
    match folder {
        Some(folder) => format!("Already extracted to {folder}/ ({files} of {files} files)"),
        None => format!("Already extracted next to it ({files} of {files} files)"),
    }
}

pub fn already_installed(app: &str, version: Option<&str>) -> String {
    let version = version.map(|v| format!(" {v}")).unwrap_or_default();
    format!("{app}{version} is installed (matched by name)")
}

pub const TITLE_MISPLACED: &str = "Misplaced files";

pub fn misplaced(file_type: FileType) -> String {
    let what = match file_type {
        FileType::Image => "An image",
        FileType::Video => "A video",
        FileType::Audio => "An audio file",
        FileType::Document => "A document",
        FileType::Archive => "An archive",
        FileType::Font => "A font",
        FileType::Other => "A file",
    };
    format!("{what} outside its usual folder")
}

pub const TITLE_GENERATED: &str = "Generated folders";
pub const TITLE_CACHES: &str = "Caches";

pub fn risk_title(risk: Risk) -> &'static str {
    match risk {
        Risk::Free => "Free to rebuild",
        Risk::Costly => "Costs something",
        Risk::Unsure => "You decide",
    }
}

pub const KIND_CACHE: &str = "cache";
pub const KIND_LEFTOVER: &str = "unfinished deletion";

pub const KIND_CARGO: &str = "cargo build";

pub fn media_kind(file_type: FileType) -> &'static str {
    match file_type {
        FileType::Video => "video",
        FileType::Audio => "audio",
        _ => "image",
    }
}

/// Next to the title of a group.
pub fn risk_note(risk: Risk) -> &'static str {
    match risk {
        Risk::Free => "deleted permanently",
        Risk::Costly => "goes to the Trash",
        Risk::Unsure => "goes to the Trash, choose one by one",
    }
}

pub fn risk_help(risk: Risk) -> &'static str {
    match risk {
        Risk::Free => {
            "One command brings these back. They are deleted permanently, so the space is free at once"
        }
        Risk::Costly => {
            "You can get these back, but it takes a download or some setup. You get the space after you empty the Trash"
        }
        Risk::Unsure => {
            "kwad cannot tell whether you still need these. Look before you select them"
        }
    }
}

pub const NOTE_RUNNING: &str = "app is running ";
pub const NOTE_TRASH: &str = "to the Trash ";
pub const NOTE_RECENT: &str = "used recently ";

pub fn is_recent(warning: &str) -> bool {
    warning.starts_with("This project was active")
}

pub fn open_to_see(count: usize) -> String {
    format!("Press → to see and choose among {}", items(count))
}

pub const NOTHING_TRACKED: &str = "Git tracks nothing inside";
pub const GIT_UNKNOWN_INSIDE: &str = "Could not check whether git tracks anything inside";
pub const NO_PACKAGE_LIST: &str =
    "A Python environment without a lockfile or a list of its packages nearby";
pub const BUILD_NAME: &str =
    "Named like build output, but kwad cannot tell whether it can be rebuilt";

pub fn rebuildable(tool: &str, evidence: &str, command: &str) -> String {
    format!("Looks like {tool} output next to {evidence}, so {command} brings it back")
}

pub fn no_lockfile(list: &str) -> String {
    format!("Has {list} but no lockfile, so you may get other versions back")
}

/// Counts what people tend to make themselves.
pub fn holds(contents: &Contents) -> Option<String> {
    let count = |n: u64, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let found: Vec<_> = [
        count(contents.videos, "video", "videos"),
        count(contents.audio, "audio file", "audio files"),
        count(contents.images, "image", "images"),
        count(contents.documents, "document", "documents"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!found.is_empty()).then(|| format!("Contains {}", found.join(", ")))
}

pub fn known_cache(name: &str) -> String {
    format!("{name} cache")
}

pub const UNKNOWN_CACHE: &str = "In a cache folder, but kwad does not know what it is";
pub const COST_SPOTIFY: &str =
    "Spotify downloads music again, possibly including what you saved for offline use";
pub const COST_BROWSER: &str = "Websites load more slowly at first";
pub const COST_PLAYWRIGHT: &str = "Brought back by playwright install, which downloads browsers";
pub const COST_JETBRAINS: &str = "The IDE indexes your projects again";
pub const COST_WHISPER: &str = "Models have to be downloaded again";
pub const APP_RUNNING: &str = "The app that uses this is running. Quit it, then run kwad again";
pub const OWNER_UNKNOWN: &str = "kwad does not know which app uses this, so quit it yourself first";

pub fn leftover(from: &str) -> String {
    format!("What is left of {from}, which kwad was deleting when it stopped")
}

pub fn reinstallable(lockfile: &str, command: &str) -> String {
    format!("Has {lockfile}, so {command} brings it back")
}

pub fn recently_used(days: u64) -> String {
    format!("This project was active in the last {days} days")
}

pub const TITLE_LARGE_MEDIA: &str = "Large media";
pub const NOT_IN_GIT: &str = "Not in git, so git cannot bring it back";
pub const GIT_UNKNOWN: &str = "Could not check whether git has a copy";

pub fn large_media(size: u64, modified: SystemTime) -> String {
    let date = DateTime::<Local>::from(modified).format("%Y-%m-%d");
    format!("{}, last changed {date}", human_size(size))
}

pub fn items(count: usize) -> String {
    let items = if count == 1 { "item" } else { "items" };
    format!("{count} {items}")
}

/// Decimal units, like Finder.
pub fn human_size(bytes: u64) -> String {
    let units = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < units.len() {
        value /= 1000.0;
        unit += 1;
    }
    // One decimal from GB up, where it is worth a hundred megabytes.
    let decimals = usize::from(unit >= 2);
    format!("{value:.decimals$} {}", units[unit])
}

/// Escapes characters in file names that could drive the terminal or reorder text.
pub fn safe(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let reorders = matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if c.is_control() || reorders || matches!(c, '\u{2028}' | '\u{2029}') {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// Relative to `root`, else with `~`, else in full. Safe to print.
pub fn short_path(path: &Path, root: &Path, home: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(root)
        && rel != Path::new("")
    {
        return safe(&rel.to_string_lossy());
    }
    home_path(path, home)
}

pub fn home_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rel) if rel == Path::new("") => "~".into(),
        Ok(rel) => safe(&format!("~/{}", rel.to_string_lossy())),
        Err(_) => safe(&path.to_string_lossy()),
    }
}

pub fn action_label(action: Option<&Action>, root: &Path, home: &Path) -> String {
    match action {
        None => NO_ACTION.into(),
        Some(Action::Delete) => "Delete permanently".into(),
        Some(Action::Trash) => "Trash".into(),
        Some(Action::Move { to_dir }) => format!("Move → {}/", short_path(to_dir, root, home)),
        Some(Action::Rename { new_name }) => format!("Rename → {}", safe(new_name)),
    }
}

/// For files that only the user can decide about.
pub const TITLE_NEEDS_A_LOOK: &str = "Needs a look";

pub fn group_size(count: usize, bytes: u64) -> String {
    format!("{} · {}", items(count), human_size(bytes))
}

pub fn group_suggestions(count: usize) -> String {
    match count {
        0 => "No suggested action. Press → and choose for each file".into(),
        _ => format!("{count} with a suggested action. Space selects them all"),
    }
}

pub const SCAN_HINT: &str =
    "Nothing was changed. To choose what to clean up, run kwad without \"scan\"";

pub const NO_ACTION: &str = "—";
pub const NOTHING_TO_CLEAR: &str = "Nothing to clean up";
pub const NEEDS_TERMINAL: &str = "run this in a terminal, because you have to confirm every change";
pub const NO_HOME: &str = "cannot find your home folder (HOME is not set)";

pub fn warning(text: &str) -> String {
    format!("! {}", safe(text))
}

pub fn unreadable(count: usize) -> String {
    format!(
        "{} could not be read, so kwad did not check them",
        items(count)
    )
}

pub fn scan_error(error: &ScanError, path: &Path) -> String {
    let path = safe(&path.to_string_lossy());
    match error {
        ScanError::NotADirectory(_) => format!("{path} is not a folder"),
        ScanError::Forbidden(_) => format!("{path} is a system folder, which kwad does not scan"),
        ScanError::Io(e) => format!("cannot open {path}: {e}"),
    }
}

pub const EVIDENCE_TRASHED: &str =
    "The extracted files are also going to the Trash, so neither will be left";

pub const CHANGED_SINCE_SCAN: &str = "It changed or disappeared after the scan";
pub const OTHER_COPY_GONE: &str = "The copy to keep changed or disappeared, so this one stays";
pub const JOURNAL_FAILED: &str =
    "Could not save the undo history, so kwad stopped before changing this";

pub fn cannot_create_folder(e: &io::Error) -> String {
    format!("Could not create the folder: {e}")
}

pub fn cannot_change(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::AlreadyExists => "The destination already has a file with this name".into(),
        io::ErrorKind::PermissionDenied => format!("Permission denied: {e}"),
        _ => e.to_string(),
    }
}

pub fn partly_deleted(parked: &Path, e: &io::Error) -> String {
    format!(
        "Could not delete all of it: {e}. The rest is at {}; run kwad again to retry",
        parked.to_string_lossy()
    )
}

pub const GONE_FROM_TRASH: &str = "No longer in the Trash (it may have been emptied)";
pub const NO_LONGER_THERE: &str = "No longer where kwad moved it";
pub const CHANGED_SINCE_MOVED: &str = "It changed since then, so kwad leaves it where it is";
pub const LOCATION_UNKNOWN: &str =
    "kwad was interrupted and does not know where this is; look in the Trash";

/// `current` is spelled out because the trash may have given the item a new name.
pub fn original_place_taken(current: &Path) -> String {
    let current = current.to_string_lossy();
    format!(
        "Another file took its place. This one is at {current}. \
         Move the new file away, then run kwad undo again"
    )
}

pub fn more_lines(count: usize) -> String {
    let lines = if count == 1 { "line" } else { "lines" };
    format!(" ↓ {count} more {lines} ")
}

pub fn cannot_restore(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::PermissionDenied => format!(
            "No permission to move it back ({e}). Give your terminal Full Disk Access in \
             System Settings > Privacy & Security, then run kwad undo again"
        ),
        _ => cannot_change(e),
    }
}

pub fn action_verb(kind: Option<ActionKind>) -> &'static str {
    match kind {
        None => NO_ACTION,
        Some(ActionKind::Delete) => "Delete",
        Some(ActionKind::Trash) => "Trash",
        Some(ActionKind::Move) => "Move",
        Some(ActionKind::Rename) => "Rename",
    }
}

pub fn selection(count: usize, bytes: u64) -> String {
    format!("{count} selected · {}", human_size(bytes))
}

pub fn free_space(bytes: u64) -> String {
    format!("{} free", human_size(bytes))
}

pub fn freed(before: u64, after: u64) -> String {
    format!("Free space: {} → {}", human_size(before), human_size(after))
}

/// As much as possible, because files can share space.
pub fn up_to(bytes: u64) -> String {
    format!("up to {}", human_size(bytes))
}

pub fn after_trash(bytes: u64) -> String {
    format!(" + {} in the Trash", human_size(bytes))
}

pub fn scanning_files(files: usize) -> String {
    format!(" Scanning… {files} files so far. You can already look around")
}

pub const KEYS_FREE: &str =
    " ↑↓ move · space select · → open · ← close · enter review · ? help · q quit";
pub const KEYS_HELP: &str = " ↑↓ scroll · esc back · q quit";
pub const HELP_KEYS: &[(&str, &str)] = &[
    ("↑ ↓", "Move"),
    ("space", "Select or clear, on a title everything below it"),
    ("→ ←", "Open or close a group or project"),
    ("a", "Switch between deleting permanently and the Trash"),
    ("enter", "Review what you selected. Nothing changes yet"),
    ("y", "Confirm, only on the review screen"),
    ("q", "Quit"),
    ("", ""),
    (
        "kwad tidy <PATH>",
        "Organise a folder: duplicates, installers, misplaced files",
    ),
    (
        "kwad undo",
        "Put back what the latest batch moved to the Trash",
    ),
];
pub const STILL_SCANNING: &str = " Still scanning. You can review as soon as it is done";
pub const ONE_BY_ONE: &str = " Choose these one by one";
pub const ONLY_TRASH: &str = " This can only go to the Trash";
pub const KEYS_GROUPS: &str = " ↑↓ group · → files · space select group · enter review · q quit";
pub const KEYS_FILES: &str =
    " ↑↓ file · ← groups · space select · g whole group · a change action · enter review · q quit";
pub const KEYS_EMPTY: &str = " q quit";
pub const KEYS_MENU: &str = " ↑↓ move · enter choose · esc back";
pub const KEYS_INPUT: &str = " enter accept · ctrl+u clear · esc back";
pub const KEYS_SUMMARY: &str = " y confirm and do it · ↑↓ scroll · esc back · q quit";
pub const KEYS_BLOCKED: &str = " cannot confirm yet · ↑↓ scroll · esc back · q quit";
pub const KEYS_RESULTS: &str = " ↑↓ scroll · q quit";
pub const KEYS_UNDO: &str = " y confirm and undo · ↑↓ scroll · esc cancel";

pub const NOT_NOW: &str = " Cannot select this now. The reason is shown above the keys";
pub const KEEP_ONE: &str = " At least one copy has to stay";
pub const NOTHING_SELECTED: &str = " Nothing selected yet. Press space to select";
pub const NO_SUGGESTION: &str = " No suggested action here. Press → and choose for each file";
pub const INPUT_EMPTY: &str = " Type something first";
pub const PROMPT_MOVE: &str = "Move to folder:";
pub const PROMPT_RENAME: &str = "New name:";
pub const WORKING: &str = "Working…";

pub const HEADING_ISSUES: &str = "Fix before confirming";
pub const HEADING_NEW_DIRS: &str = "New folders";
pub const HEADING_WARNINGS: &str = "Warnings";
pub const SPACE_AFTER_EMPTYING: &str =
    "You get the space back after you empty the Trash, which kwad never does";
pub const HOW_TO_UNDO: &str = "To reverse this, run kwad undo before you empty the Trash";

pub fn heading_trash(count: usize, bytes: u64) -> String {
    format!("Move {} to the Trash ({})", items(count), human_size(bytes))
}

pub fn heading_delete(count: usize, bytes: u64) -> String {
    format!(
        "Delete {} permanently, up to {}. This cannot be undone",
        items(count),
        human_size(bytes)
    )
}

pub const LOSES_EDITS: &str =
    "Anything you changed or added inside these folders goes too; kwad does not check for that";

pub fn deleted_for_good(count: usize) -> String {
    format!(
        "{} of this batch cannot be restored: kwad deleted permanently",
        items(count)
    )
}

pub fn heading_moves(count: usize) -> String {
    format!("Move or rename {}", items(count))
}

pub fn heading_results(succeeded: usize, total: usize) -> String {
    format!("{succeeded} of {} done", items(total))
}

pub fn undo_heading(started_ms: i64) -> String {
    let time = DateTime::from_timestamp_millis(started_ms).unwrap_or_default();
    let time = time.with_timezone(&Local).format("%Y-%m-%d %H:%M");
    format!("Put these back where they were (from {time})")
}

pub fn outcome(outcome: &Outcome) -> (&'static str, Option<&str>) {
    match outcome {
        Outcome::Done { .. } => ("Done", None),
        Outcome::Deleted => ("Deleted", None),
        Outcome::Skipped(why) => ("Skipped", Some(why)),
        Outcome::Failed(why) => ("Failed", Some(why)),
    }
}

pub fn issue(issue: &Issue, root: &Path, home: &Path) -> String {
    let short = |path: &Path| short_path(path, root, home);
    match issue {
        Issue::NameConflict { path, target } => {
            format!("{} → {} already exists", short(path), short(target))
        }
        Issue::NotAllowed(path) => format!("{}: this action is not allowed", short(path)),
        Issue::CrossVolume(path) => format!("{}: cannot move to another drive", short(path)),
        Issue::NoSurvivor(paths) => {
            let names: Vec<_> = paths.iter().map(|p| short(p)).collect();
            format!(
                "{} are identical; at least one has to stay",
                names.join(", ")
            )
        }
        Issue::InvalidName(path) => format!("{}: the new name or folder is not valid", short(path)),
    }
}

pub const INSPECTING: &str = "Checking…";
pub const NOTHING_TO_UNDO: &str = "Nothing to undo";
pub const UNDO_INCOMPLETE: &str =
    "some items were not restored; fix what is listed above, then run kwad undo again";

pub fn scanning(found: usize) -> String {
    format!("Scanning… {found} items")
}
