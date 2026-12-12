mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{Fixture, move_to, rename, yes};
use kwad::exec::{OpResult, Outcome, execute};
use kwad::fsops::{Trash, rename_excl};
use kwad::journal::{Journal, Record};
use kwad::model::{Action, FileStamp};
use kwad::undo::{UndoPlan, UndoStatus, latest, run};

fn act(f: &Fixture, choices: &[(&str, Action)]) {
    let plan = f.plan(&f.all_files(), choices);
    let results = execute(plan, &f.trash(), &f.journal()).unwrap();
    let done = |r: &OpResult| matches!(r.outcome, Outcome::Done { .. });
    assert!(results.iter().all(done), "{results:?}");
}

fn plan(f: &Fixture) -> Option<UndoPlan> {
    latest(&f.journal(), &f.home().join(".Trash")).unwrap()
}

fn undo(f: &Fixture) -> Vec<OpResult> {
    run(plan(f).expect("something to undo"), yes()).unwrap()
}

fn outcome<'a>(results: &'a [OpResult], path: &Path) -> &'a Outcome {
    &results.iter().find(|r| r.path == path).unwrap().outcome
}

fn abc(f: &Fixture) -> [PathBuf; 3] {
    ["a", "b", "c"].map(|n| f.file(&format!("Downloads/{n}"), n))
}

#[test]
fn round_trip() {
    let f = Fixture::new();
    let files = abc(&f);
    let choices = [
        ("a", Action::Trash),
        ("b", move_to("new/folder")),
        ("c", rename("d")),
    ];
    act(&f, &choices);
    assert_eq!(undo(&f).len(), 3);
    for (path, content) in files.iter().zip(["a", "b", "c"]) {
        assert_eq!(fs::read_to_string(path).unwrap(), content);
    }
    assert!(!f.root().join("new").exists());
    assert!(!f.root().join("d").exists());
    assert!(plan(&f).is_none(), "nothing left to undo");
}

#[test]
fn restores_a_name_that_was_taken_over() {
    let f = Fixture::new();
    let [a, b, _] = abc(&f);
    act(&f, &[("a", Action::Trash), ("b", rename("a"))]);
    assert_eq!(fs::read(&a).unwrap(), b"b");
    undo(&f);
    assert_eq!(fs::read(&a).unwrap(), b"a");
    assert_eq!(fs::read(&b).unwrap(), b"b");
}

#[test]
fn keeps_created_dir_if_not_empty() {
    let f = Fixture::new();
    abc(&f);
    act(&f, &[("a", move_to("new"))]);
    let mine = f.file("Downloads/new/mine", "1");
    undo(&f);
    assert!(mine.exists());
}

#[test]
fn recreates_missing_original_folder() {
    let f = Fixture::new();
    let a = f.file("Downloads/sub/a", "1");
    act(&f, &[("a", Action::Trash)]);
    fs::remove_dir(f.root().join("sub")).unwrap();
    undo(&f);
    assert!(a.exists());
}

#[test]
fn blocked_cases() {
    let f = Fixture::new();
    let [a, b, c] = abc(&f);
    let d = f.file("Downloads/d", "d");
    let choices = [
        ("a", Action::Trash),
        ("b", move_to("new")),
        ("c", move_to("new")),
        ("d", Action::Trash),
    ];
    act(&f, &choices);
    fs::remove_file(f.home().join(".Trash/a")).unwrap(); // trash emptied
    fs::write(f.root().join("new/b"), "edited").unwrap();
    fs::write(&c, "new file in the old place").unwrap();

    let p = plan(&f).unwrap();
    for item in p.items() {
        let ready = matches!(item.status, UndoStatus::Ready { .. });
        assert_eq!(ready, item.original == d, "{item:?}");
    }
    let results = run(p, yes()).unwrap();
    for path in [&a, &b, &c] {
        assert!(matches!(outcome(&results, path), Outcome::Skipped(_)));
    }
    assert!(matches!(outcome(&results, &d), Outcome::Done { .. }));
    assert_eq!(fs::read(&c).unwrap(), b"new file in the old place");
    assert_eq!(fs::read(f.root().join("new/b")).unwrap(), b"edited");
}

#[test]
fn second_undo_goes_to_previous_batch() {
    let f = Fixture::new();
    let [a, b, _] = abc(&f);
    act(&f, &[("a", Action::Trash)]);
    act(&f, &[("b", Action::Trash)]);
    undo(&f);
    assert!(b.exists() && !a.exists());
    undo(&f);
    assert!(a.exists());
    assert!(plan(&f).is_none());
}

#[test]
fn none_without_history() {
    assert!(plan(&Fixture::new()).is_none());
}

#[test]
fn failed_restore_can_be_retried() {
    let f = Fixture::new();
    let locked = f.file("Downloads/locked/x", "1");
    let free = f.file("Downloads/free", "1");
    act(&f, &[("x", Action::Trash), ("free", Action::Trash)]);
    let dir = locked.parent().unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
    let results = undo(&f);
    fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(outcome(&results, &locked), Outcome::Failed(_)));
    assert!(matches!(outcome(&results, &free), Outcome::Done { .. }));

    let retry = undo(&f);
    assert_eq!(retry.len(), 1);
    assert!(locked.exists());
}

/// A journal that ends right after `Intent`, as if kwad was killed there.
fn crashed(f: &Fixture, from: &Path, to: Option<PathBuf>) {
    let mut journal = Journal::create(&f.journal()).unwrap();
    let batch = Record::Batch {
        root: f.root(),
        started_ms: 0,
    };
    journal.write(&batch).unwrap();
    let intent = Record::Intent {
        seq: 0,
        from: from.to_path_buf(),
        stamp: FileStamp::of(from).unwrap(),
        to,
    };
    journal.write(&intent).unwrap();
}

#[test]
fn crash_before_the_change() {
    let f = Fixture::new();
    let [a, b, _] = abc(&f);
    crashed(&f, &a, Some(f.root().join("new-a")));
    assert!(plan(&f).is_none());
    crashed(&f, &b, None);
    assert!(plan(&f).is_none());
}

#[test]
fn crash_after_move_before_done() {
    let f = Fixture::new();
    let [a, _, _] = abc(&f);
    let to = f.root().join("new-a");
    crashed(&f, &a, Some(to.clone()));
    rename_excl(&a, &to).unwrap();
    undo(&f);
    assert_eq!(fs::read(&a).unwrap(), b"a");
}

#[test]
fn crash_after_trash_before_done() {
    let f = Fixture::new();
    let [a, _, _] = abc(&f);
    f.file(".Trash/a", "another file that was also called a");
    crashed(&f, &a, None);
    let trashed = f.trash().trash(&a).unwrap();
    assert!(!trashed.ends_with("a"), "stored under another name");
    undo(&f);
    assert_eq!(fs::read(&a).unwrap(), b"a");
}

#[test]
fn taken_place_can_be_retried_and_does_not_hide_older_batches() {
    let f = Fixture::new();
    let [a, b, _] = abc(&f);
    act(&f, &[("b", Action::Trash)]);
    act(&f, &[("a", Action::Trash)]);
    fs::write(&a, "newer file").unwrap();

    // Nothing in the newest batch can be restored now, so the older one is next.
    undo(&f);
    assert_eq!(fs::read(&b).unwrap(), b"b");

    let p = plan(&f).expect("the blocked batch is still offered");
    let UndoStatus::Blocked { why, .. } = &p.items()[0].status else {
        panic!("{p:?}");
    };
    assert!(why.contains(".Trash/a"), "says where the file is: {why}");
    run(p, yes()).unwrap();

    fs::remove_file(&a).unwrap();
    undo(&f);
    assert_eq!(fs::read(&a).unwrap(), b"a");
    assert!(plan(&f).is_none());
}

#[test]
fn emptied_trash_is_settled_after_confirming() {
    let f = Fixture::new();
    abc(&f);
    act(&f, &[("a", Action::Trash)]);
    fs::remove_file(f.home().join(".Trash/a")).unwrap();
    assert!(matches!(undo(&f)[0].outcome, Outcome::Skipped(_)));
    assert!(plan(&f).is_none());
}
