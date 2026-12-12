mod common;

use std::path::Path;
use std::process::Command;

use common::{Fixture, days_ago, file_names, find, set_mtime};
use kwad::detect::large_media::LargeMedia;
use kwad::detect::node_modules::NodeModules;
use kwad::model::{Action, ActionKind};

const RECENT: &str = "This project was active in the last 14 days";
const UNTRACKED: &str = "Not in git, so git cannot bring it back";
const GIT_UNKNOWN: &str = "Could not check whether git has a copy";

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

fn project(f: &Fixture, lockfile: Option<&str>, days: u64) {
    set_mtime(&f.file("Downloads/p/package.json", "{}"), days_ago(days));
    if let Some(lock) = lockfile {
        set_mtime(&f.file(&format!("Downloads/p/{lock}"), ""), days_ago(days));
    }
    f.file("Downloads/p/node_modules/m/i.js", "123");
}

#[test]
fn node_modules_with_lockfile() {
    let f = Fixture::new();
    project(&f, Some("bun.lock"), 30);
    let p = f.detect(NodeModules);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].suggested, Some(Action::Trash));
    assert_eq!(p[0].allowed, [ActionKind::Trash]);
    assert_eq!(
        p[0].reasons,
        ["Has bun.lock, so bun install brings it back"]
    );
}

#[test]
fn install_command_per_lockfile() {
    let expected = [
        ("package-lock.json", "npm ci"),
        ("pnpm-lock.yaml", "pnpm install"),
        ("yarn.lock", "yarn install"),
        ("bun.lockb", "bun install"),
    ];
    for (lock, command) in expected {
        let f = Fixture::new();
        project(&f, Some(lock), 30);
        let p = f.detect(NodeModules);
        assert!(
            p[0].reasons[0].contains(&format!("so {command} brings")),
            "{:?}",
            p[0].reasons
        );
    }
}

#[test]
fn lockfile_in_monorepo_root() {
    let f = Fixture::new();
    f.file("Downloads/p/package.json", "{}");
    f.file("Downloads/p/bun.lock", "");
    f.file("Downloads/p/apps/web/package.json", "{}");
    f.file("Downloads/p/apps/web/node_modules/m/i.js", "1");
    assert_eq!(f.detect(NodeModules)[0].suggested, Some(Action::Trash));
}

#[test]
fn no_lockfile() {
    let f = Fixture::new();
    f.file("Downloads/bun.lock", "outside the project");
    project(&f, None, 30);
    assert!(f.detect(NodeModules).is_empty());
}

#[test]
fn warns_when_recently_used() {
    let f = Fixture::new();
    project(&f, Some("bun.lock"), 3);
    assert_eq!(f.detect(NodeModules)[0].warnings, [RECENT]);

    let f = Fixture::new();
    project(&f, Some("bun.lock"), 30);
    assert!(f.detect(NodeModules)[0].warnings.is_empty());

    git(&f.root().join("p"), &["init", "-q"]);
    git(&f.root().join("p"), &["add", "package.json"]);
    git(&f.root().join("p"), &["commit", "-qm", "x"]);
    assert_eq!(f.detect(NodeModules)[0].warnings, [RECENT]);
}

#[test]
fn large_media_has_no_suggestion() {
    let f = Fixture::new();
    let path = f.file("Downloads/a.mp4", [0; 20]);
    set_mtime(&path, days_ago(0));
    let p = f.detect(LargeMedia { min_bytes: 10 });
    assert_eq!(p[0].suggested, None);
    assert_eq!(p[0].allowed.len(), 3);
    let today = chrono::Local::now().format("%Y-%m-%d");
    assert_eq!(p[0].reasons, [format!("20 B, last changed {today}")]);
    assert!(p[0].warnings.is_empty());
}

#[test]
fn large_media_sorted_desc_ignoring_small_and_other_types() {
    let f = Fixture::new();
    f.file("Downloads/a.mp4", [0; 20]);
    f.file("Downloads/b.wav", [0; 40]);
    f.file("Downloads/c.png", [0; 30]);
    f.file("Downloads/small.mp4", [0; 9]);
    f.file("Downloads/big.txt", [0; 50]);
    let p = f.detect(LargeMedia { min_bytes: 10 });
    let sizes: Vec<_> = p.iter().map(|p| p.size).collect();
    assert_eq!(sizes, [40, 30, 20]);
}

#[test]
fn untracked_media_warns() {
    let f = Fixture::new();
    f.file("Downloads/p/package.json", "{}");
    f.file("Downloads/p/v/[1] old.mp4", [0; 20]);
    let p = f.detect(LargeMedia { min_bytes: 10 });
    assert_eq!(p[0].warnings, [GIT_UNKNOWN]);
    assert_eq!(p[0].allowed, [ActionKind::Trash]);

    let dir = f.root().join("p");
    git(&dir, &["init", "-q"]);
    let p = f.detect(LargeMedia { min_bytes: 10 });
    assert_eq!(p[0].warnings, [UNTRACKED]);

    git(&dir, &["add", "."]);
    f.file("Downloads/p/v/1.mp4", [0; 20]);
    let p = f.detect(LargeMedia { min_bytes: 10 });
    assert_eq!(file_names(&p).len(), 2);
    assert!(find(&p, "[1] old.mp4").warnings.is_empty());
    assert_eq!(find(&p, "1.mp4").warnings, [UNTRACKED]);
}

/// A downloaded folder can carry a `.git` whose config names programs to run.
#[test]
fn scanning_a_hostile_repository_runs_nothing() {
    let f = Fixture::new();
    project(&f, Some("bun.lock"), 30);
    let dir = f.root().join("p");
    let marker = f.home().join("executed");
    let script = f.file(
        "evil.sh",
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    );
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&script, mode).unwrap();
    git(&dir, &["init", "-q"]);
    let script = script.to_str().unwrap();
    for (key, value) in [
        ("core.repositoryformatversion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.url", "ssh://example.invalid/x"),
        ("remote.origin.promisor", "true"),
        ("core.sshCommand", script),
        ("core.fsmonitor", script),
    ] {
        git(&dir, &["config", key, value]);
    }
    let missing = "0123456789012345678901234567890123456789\n";
    for branch in ["main", "master"] {
        f.file(&format!("Downloads/p/.git/refs/heads/{branch}"), missing);
    }
    set_mtime(&f.file("Downloads/p/a.mp4", [0; 20]), days_ago(30));
    f.detect(NodeModules);
    f.detect(LargeMedia { min_bytes: 10 });
    assert!(!marker.exists(), "the repository's program ran");
}
