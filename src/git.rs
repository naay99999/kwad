//! Read-only questions to git, asked so that no repository can run code during a
//! scan. Downloaded folders can bring a `.git/config` that names programs, so this
//! uses plumbing commands only, turns off the file system monitor, and forbids
//! fetching missing objects, which would run the configured ssh command.

use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tracked {
    Yes,
    No,
    /// Not a repository, or git is unavailable.
    Unknown,
}

/// Runs git in `dir`, not looking for repositories above `project`.
fn git(dir: &Path, project: &Path, args: &[&str]) -> Option<Output> {
    Command::new("git")
        .args(["--literal-pathspecs", "-c", "core.fsmonitor=false", "-C"])
        .arg(dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_CEILING_DIRECTORIES", project.parent()?)
        .output()
        .ok()
}

pub fn last_commit(dir: &Path, project: &Path) -> Option<SystemTime> {
    let out = git(dir, project, &["rev-list", "-1", "--timestamp", "HEAD"])?;
    let out = String::from_utf8(out.stdout).ok()?;
    let seconds = out.split_whitespace().next()?.parse().ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}

pub fn tracked(file: &Path, project: &Path) -> Tracked {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name().and_then(|n| n.to_str())) else {
        return Tracked::Unknown;
    };
    let args = ["ls-files", "--error-unmatch", "--", name];
    match git(dir, project, &args).and_then(|out| out.status.code()) {
        Some(0) => Tracked::Yes,
        Some(1) => Tracked::No,
        _ => Tracked::Unknown,
    }
}

/// Whether git tracks anything inside `folder`.
pub fn tracks_inside(folder: &Path, project: &Path) -> Tracked {
    let (Some(dir), Some(name)) = (folder.parent(), folder.file_name().and_then(|n| n.to_str()))
    else {
        return Tracked::Unknown;
    };
    match git(dir, project, &["ls-files", "--", name]) {
        Some(out) if out.status.success() && out.stdout.is_empty() => Tracked::No,
        Some(out) if out.status.success() => Tracked::Yes,
        _ => Tracked::Unknown,
    }
}
