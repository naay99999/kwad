//! Deleting for good. Every folder here is inside a temporary home.

mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use common::{Fixture, confirm, git};
use kwad::detect::leftovers;
use kwad::exec::{OpResult, Outcome, execute};
use kwad::fsops::PARKED_PREFIX;
use kwad::journal::{self, Journal, Record};
use kwad::model::{Action, FileStamp, Proposal, Risk};
use kwad::plan::{ConfirmedPlan, draft};
use kwad::undo;

fn project(f: &Fixture, name: &str) -> PathBuf {
    f.file(&format!("w/{name}/package.json"), "{}");
    f.file(&format!("w/{name}/bun.lock"), "");
    f.file(&format!("w/{name}/node_modules/m/i.js"), "123");
    f.repo(&format!("w/{name}"));
    f.home().join(format!("w/{name}/node_modules"))
}

/// A confirmed plan that deletes every row.
fn delete_all(f: &Fixture, rows: &[Proposal]) -> ConfirmedPlan {
    let choices: Vec<_> = (0..rows.len()).map(|i| (i, Action::Delete)).collect();
    confirm(draft(f.home(), rows, &choices))
}

fn run(f: &Fixture, plan: ConfirmedPlan) -> Vec<OpResult> {
    execute(plan, &f.trash(), &f.journal()).unwrap()
}

fn parked(f: &Fixture) -> Vec<Proposal> {
    let mut rows = vec![];
    leftovers::add(&mut rows, &f.scan_generated(), &f.journal(), f.home()).unwrap();
    rows
}

#[test]
fn deletes_only_the_folder_and_not_through_symlinks() {
    let f = Fixture::new();
    let folder = project(&f, "a");
    let outside = f.file("precious/file", "keep");
    symlink(f.home().join("precious"), folder.join("link")).unwrap();
    symlink(&outside, folder.join("file-link")).unwrap();
    let results = run(&f, delete_all(&f, &f.generated()));
    assert_eq!(results[0].outcome, Outcome::Deleted);
    assert!(!folder.exists());
    assert_eq!(fs::read(outside).unwrap(), b"keep");
    assert!(f.home().join("w/a/package.json").exists());
    let left = fs::read_dir(f.home().join("w/a")).unwrap().flatten();
    let is_parked = |e: fs::DirEntry| e.file_name().to_string_lossy().starts_with(PARKED_PREFIX);
    assert_eq!(left.map(is_parked).filter(|p| *p).count(), 0);
    assert_eq!(fs::read_dir(f.trash().dir).unwrap().count(), 0);
    assert!(parked(&f).is_empty());
}

#[test]
fn records_the_intent_before_deleting() {
    let f = Fixture::new();
    project(&f, "a");
    run(&f, delete_all(&f, &f.generated()));
    let batch = journal::batches(&f.journal()).unwrap().remove(0);
    let records = journal::read(&batch).unwrap();
    assert!(matches!(records[0], Record::Batch { .. }));
    assert!(matches!(records[1], Record::DeleteIntent { .. }));
    assert_eq!(records[2], Record::Deleted { seq: 0 });
}

#[test]
fn anything_that_changed_is_kept() {
    type Change = fn(&Fixture);
    let changes: [(&str, Change); 4] = [
        ("a file deep inside", |f| {
            f.file("w/a/node_modules/m/i.js", "patched by hand");
        }),
        ("a new file", |f| {
            f.file("w/a/node_modules/m/new.js", "");
        }),
        ("the lockfile", |f| {
            fs::remove_file(f.home().join("w/a/bun.lock")).unwrap();
        }),
        ("git", |f| {
            let dir = f.home().join("w/a");
            git(&dir, &["add", "-f", "node_modules/m/i.js"]);
        }),
    ];
    for (what, change) in changes {
        let f = Fixture::new();
        let folder = project(&f, "a");
        let plan = delete_all(&f, &f.generated());
        change(&f);
        let results = run(&f, plan);
        assert!(matches!(results[0].outcome, Outcome::Skipped(_)), "{what}");
        assert!(folder.join("m/i.js").exists(), "{what}");
    }
}

/// Package managers link the same files into several projects.
#[test]
fn folders_that_share_hard_links() {
    let f = Fixture::new();
    let (a, b) = (project(&f, "a"), project(&f, "b"));
    fs::hard_link(a.join("m/i.js"), b.join("m/shared.js")).unwrap();
    let results = run(&f, delete_all(&f, &f.generated()));
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r.outcome == Outcome::Deleted));
}

#[test]
fn needs_a_proof() {
    let f = Fixture::new();
    project(&f, "a");
    let mut rows = f.generated();
    rows[0].proof = None;
    let plan = draft(f.home(), &rows, &[(0, Action::Delete)]);
    assert_eq!(plan.issues().len(), 1);

    // Organising never offers it, and drafting refuses it.
    f.file("Downloads/a", "1");
    let plan = draft(&f.root(), &f.all_files(), &[(0, Action::Delete)]);
    assert_eq!(plan.issues().len(), 1);
}

#[test]
fn failing_to_trash_never_deletes() {
    let f = Fixture::new();
    let folder = project(&f, "a");
    let plan = confirm(draft(f.home(), &f.generated(), &[(0, Action::Trash)]));
    let mut trash = f.trash();
    trash.fail_on = Some(folder.clone());
    let results = execute(plan, &trash, &f.journal()).unwrap();
    assert!(matches!(results[0].outcome, Outcome::Failed(_)));
    assert!(folder.join("m/i.js").exists());
}

#[test]
fn unwritable_journal_deletes_nothing() {
    let f = Fixture::new();
    let folder = project(&f, "a");
    let plan = delete_all(&f, &f.generated());
    let not_a_dir = f.file("journal", "a file");
    assert!(execute(plan, &f.trash(), &not_a_dir).is_err());
    assert!(folder.exists());
}

#[test]
fn an_interrupted_deletion_can_be_finished() {
    let f = Fixture::new();
    let folder = project(&f, "a");
    let left = folder.with_file_name(format!("{PARKED_PREFIX}1-0"));
    // A folder that only looks like a leftover is none of our business.
    f.file(&format!("w/a/{PARKED_PREFIX}fake/node_modules/x"), "");
    let mut journal = Journal::create(&f.journal()).unwrap();
    let intent = Record::DeleteIntent {
        seq: 0,
        from: folder.clone(),
        stamp: FileStamp::of(&folder).unwrap(),
        parked: left.clone(),
    };
    journal.write(&intent).unwrap();
    assert!(parked(&f).is_empty(), "stopped before renaming it");

    fs::rename(&folder, &left).unwrap();
    let rows = parked(&f);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].path, left);
    assert_eq!(rows[0].risk, Some(Risk::Free));
    assert!(rows[0].reasons[0].contains("~/w/a/node_modules"));
    assert!(f.generated().is_empty(), "not found twice");

    let results = run(&f, delete_all(&f, &rows));
    assert_eq!(results[0].outcome, Outcome::Deleted);
    assert!(!left.exists());
    assert!(parked(&f).is_empty());
}

#[test]
fn a_deletion_that_fails_says_where_the_rest_is() {
    let f = Fixture::new();
    let folder = project(&f, "a");
    let locked = folder.join("m");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let results = run(&f, delete_all(&f, &f.generated()));
    let Outcome::Failed(why) = &results[0].outcome else {
        panic!("{results:?}");
    };
    assert!(why.contains(PARKED_PREFIX), "{why}");
    let rows = parked(&f);
    assert_eq!(rows.len(), 1, "offered again");
    fs::set_permissions(rows[0].path.join("m"), fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn undo_restores_the_rest_and_counts_what_is_gone() {
    let f = Fixture::new();
    let (a, b) = (project(&f, "a"), project(&f, "b"));
    let rows = f.generated();
    let choices = [(0, Action::Delete), (1, Action::Trash)];
    run(&f, confirm(draft(f.home(), &rows, &choices)));
    assert!(!a.exists() && !b.exists());
    let latest = || undo::latest(&f.journal(), &f.trash().dir).unwrap();
    let plan = latest().unwrap();
    assert_eq!((plan.items().len(), plan.deleted()), (1, 1));
    undo::run(plan, common::yes()).unwrap();
    assert!(!a.exists() && b.exists());

    // A batch that only deleted does not hide older ones or block undo.
    let rows = f.generated();
    run(&f, delete_all(&f, &rows));
    assert!(latest().is_none());
}

#[test]
fn an_app_that_started_after_the_scan_keeps_its_cache() {
    let f = Fixture::new();
    let folder = project(&f, "a");
    let mut rows = f.generated();
    rows[0].owners = vec!["com.apple.".into()]; // something of Apple's always runs
    let plan = confirm(draft(f.home(), &rows, &[(0, Action::Trash)]));
    let results = run(&f, plan);
    assert!(matches!(results[0].outcome, Outcome::Skipped(_)));
    assert!(folder.exists());
}
