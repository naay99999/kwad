mod common;

use common::{Fixture, days_ago, file_names, find, git, set_mtime};
use kwad::detect::generated::Generated;
use kwad::detect::large_media::LargeMedia;
use kwad::detect::{self, Ctx};
use kwad::model::{Action, ActionKind, Proposal, Risk};

const RECENT: &str = "This project was active in the last 14 days";
const UNTRACKED: &str = "Not in git, so git cannot bring it back";
const GIT_UNKNOWN: &str = "Could not check whether git has a copy";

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
    let p = f.generated();
    assert_eq!(p.len(), 1);
    // Without git there is no telling whether it holds the only copy of something.
    assert_eq!(p[0].risk, Some(Risk::Costly));
    assert_eq!(p[0].suggested, Some(Action::Trash));
    assert_eq!(p[0].allowed, [ActionKind::Trash]);
    assert!(p[0].proof.is_none());

    f.repo("Downloads/p");
    let p = f.generated();
    assert_eq!(p[0].risk, Some(Risk::Free));
    assert_eq!(p[0].suggested, Some(Action::Delete));
    assert_eq!(p[0].allowed, [ActionKind::Delete, ActionKind::Trash]);
    assert_eq!(
        p[0].reasons,
        [
            "Has bun.lock, so bun install brings it back",
            "Git tracks nothing inside"
        ]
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
        let p = f.generated();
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
    f.repo("Downloads/p");
    f.file("Downloads/p/apps/web/package.json", "{}");
    f.file("Downloads/p/apps/web/node_modules/m/i.js", "1");
    assert_eq!(f.generated()[0].risk, Some(Risk::Free));
}

#[test]
fn no_lockfile() {
    let f = Fixture::new();
    f.file("Downloads/bun.lock", "outside the project");
    project(&f, None, 30);
    f.repo("Downloads/p");
    let p = f.generated();
    assert_eq!(p[0].risk, Some(Risk::Costly));
    assert_eq!(p[0].allowed, [ActionKind::Trash]);
}

#[test]
fn warns_when_recently_used() {
    let recent = |f: &Fixture| f.generated()[0].warnings.contains(&RECENT.to_string());
    let f = Fixture::new();
    project(&f, Some("bun.lock"), 3);
    assert!(recent(&f));

    let f = Fixture::new();
    project(&f, Some("bun.lock"), 30);
    assert!(!recent(&f));

    git(&f.root().join("p"), &["init", "-q"]);
    git(&f.root().join("p"), &["add", "package.json"]);
    git(&f.root().join("p"), &["commit", "-qm", "x"]);
    assert!(recent(&f));
}

/// The only generated folder in a repository with these files.
fn only(files: &[&str]) -> Option<Proposal> {
    let f = Fixture::new();
    for file in files {
        f.file(&format!("w/p/{file}"), "x");
    }
    f.repo("w/p");
    let mut rows = f.generated();
    assert!(rows.len() < 2, "{rows:?}");
    rows.pop()
}

fn risk(files: &[&str]) -> Option<Risk> {
    let p = only(files)?;
    let deletes = p.allowed.contains(&ActionKind::Delete);
    assert_eq!(deletes, p.risk == Some(Risk::Free));
    assert_eq!(deletes, p.proof.is_some());
    p.risk
}

#[test]
fn risk_follows_the_evidence() {
    let env = ".venv/pyvenv.cfg";
    for (files, expected) in [
        (&["node_modules/a", "x"][..], None),
        (&[".next/a", "next.config.ts"], Some(Risk::Free)),
        (&[".next/a", "x"], Some(Risk::Unsure)),
        (&[env, "uv.lock"], Some(Risk::Free)),
        (&[env, "poetry.lock"], Some(Risk::Free)),
        (&[env, "requirements.txt"], Some(Risk::Costly)),
        (&[env, "pyproject.toml"], Some(Risk::Costly)),
        (&[env, ".venv/lib/cacert.pem"], Some(Risk::Unsure)),
        (&[".venv/not-an-environment"], None),
        (&["build/a"], Some(Risk::Unsure)),
        (&["dist/a", "package.json", "bun.lock"], Some(Risk::Unsure)),
        (&["out/a"], Some(Risk::Unsure)),
        (&["target/a", "pom.xml"], Some(Risk::Unsure)),
        (&["target/a", "Cargo.toml"], Some(Risk::Unsure)),
        (&["build/server.pem"], None),
    ] {
        assert_eq!(risk(files), expected, "{files:?}");
    }
}

#[test]
fn only_what_cargo_built_in_target() {
    let f = Fixture::new();
    f.file("w/p/Cargo.toml", "");
    f.file("w/p/target/CACHEDIR.TAG", "");
    f.file("w/p/target/debug/.cargo-lock", "");
    f.file("w/p/target/aarch64-apple-darwin/release/.cargo-lock", "");
    f.file("w/p/target/dist/mine.zip", "");
    f.repo("w/p");
    let p = f.generated();
    assert_eq!(file_names(&p), ["debug", "release"]);
    assert!(p.iter().all(|p| p.risk == Some(Risk::Free)));
}

/// Generated videos can cost money to make again, whatever their folder is called.
#[test]
fn ignored_build_with_videos_is_never_deleted_for_good() {
    let p = only(&[
        "build/voice.wav",
        "build/picture.mp4",
        "build/out/final.mp4",
    ])
    .unwrap();
    assert_eq!(p.risk, Some(Risk::Unsure));
    assert_eq!(p.suggested, None);
    assert_eq!(p.allowed, [ActionKind::Trash]);
    assert!(
        p.reasons
            .contains(&"Contains 2 videos, 1 audio file".into())
    );
}

#[test]
fn small_build_folders_are_left_out() {
    let f = Fixture::new();
    f.file("w/p/build/a", "x");
    f.repo("w/p");
    let detector = Generated {
        min_bytes: 1_000_000,
    };
    assert!(f.free_rows(detector, &f.env()).is_empty());
}

#[test]
fn folders_with_tracked_files_or_their_own_repository_are_left_out() {
    let f = Fixture::new();
    project(&f, Some("bun.lock"), 30);
    f.repo("Downloads/p");
    let dir = f.root().join("p");
    git(&dir, &["add", "-f", "node_modules/m/i.js"]);
    assert!(f.generated().is_empty());
    git(&dir, &["rm", "-q", "--cached", "node_modules/m/i.js"]);
    assert_eq!(f.generated().len(), 1);

    // Such as a worktree for publishing.
    f.file("Downloads/p/dist/.git", "gitdir: ../elsewhere");
    f.file("Downloads/p/node_modules/m/.git/HEAD", "");
    assert!(f.generated().is_empty());
}

#[test]
fn packages_of_apps_are_left_out() {
    let f = Fixture::new();
    for lock in ["package.json", "bun.lock", "node_modules/a"] {
        f.file(&format!(".vscode/extensions/x/{lock}"), "");
        f.file(&format!("Library/app/{lock}"), "");
    }
    assert!(f.generated().is_empty());
}

#[test]
fn freeing_space_never_offers_secrets() {
    let f = Fixture::new();
    for name in ["recovery-codes.png", "holiday.png"] {
        let file = std::fs::File::create(f.root().join(name)).unwrap();
        file.set_len(200_000_000).unwrap(); // takes no space on disk
    }
    let (scan, env) = (f.scan_generated(), f.env());
    let rows = detect::free_space(&Ctx {
        scan: &scan,
        env: &env,
    });
    assert_eq!(file_names(&rows), ["holiday.png"]);
}

#[test]
fn large_media_has_no_suggestion() {
    let f = Fixture::new();
    let path = f.file("Downloads/a.mp4", [0; 20]);
    set_mtime(&path, days_ago(0));
    let p = f.detect(LargeMedia { min_bytes: 10 });
    assert_eq!(p[0].suggested, None);
    assert_eq!(p[0].allowed, [ActionKind::Trash]);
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
    f.generated();
    f.detect(LargeMedia { min_bytes: 10 });
    assert!(!marker.exists(), "the repository's program ran");
}
