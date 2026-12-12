mod common;

use std::fs;
use std::io::Write;

use common::{Fixture, move_to, rename};
use kwad::detect::duplicates::Duplicates;
use kwad::exec::{OpResult, Outcome, execute};
use kwad::journal::{self, Journal, Record};
use kwad::model::Action;

fn outcome<'a>(results: &'a [OpResult], name: &str) -> &'a Outcome {
    let mut results = results.iter();
    &results.find(|r| r.path.ends_with(name)).unwrap().outcome
}

fn records(f: &Fixture) -> Vec<Record> {
    let mut files = fs::read_dir(f.journal()).unwrap();
    journal::read(&files.next().unwrap().unwrap().path()).unwrap()
}

#[test]
fn executes_trash_move_rename() {
    let f = Fixture::new();
    for n in ["a", "b", "c"] {
        f.file(&format!("Downloads/{n}"), n);
    }
    let choices = [
        ("a", Action::Trash),
        ("b", move_to("new/folder")),
        ("c", rename("d")),
    ];
    let plan = f.plan(&f.all_files(), &choices);
    let results = execute(plan, &f.trash(), &f.journal()).unwrap();
    assert!(
        results
            .iter()
            .all(|r| matches!(r.outcome, Outcome::Done { .. }))
    );
    assert_eq!(fs::read(f.home().join(".Trash/a")).unwrap(), b"a");
    assert_eq!(fs::read(f.root().join("new/folder/b")).unwrap(), b"b");
    assert_eq!(fs::read(f.root().join("d")).unwrap(), b"c");
    assert!(!f.root().join("c").exists());

    let records = records(&f);
    assert!(matches!(records[0], Record::Batch { .. }));
    for seq in 0..3 {
        let intent = |r: &Record| matches!(r, Record::Intent { seq: s, .. } if *s == seq);
        let done = |r: &Record| matches!(r, Record::Done { seq: s, .. } if *s == seq);
        let intent = records.iter().position(intent).unwrap();
        assert!(intent < records.iter().position(done).unwrap());
    }
    let dirs = records
        .iter()
        .filter(|r| matches!(r, Record::DirCreated { .. }));
    assert_eq!(dirs.count(), 2, "new and new/folder");
}

#[test]
fn changed_file_is_skipped() {
    let f = Fixture::new();
    let a = f.file("Downloads/a", "1");
    let plan = f.plan(&f.all_files(), &[("a", move_to("new"))]);
    fs::write(&a, "changed").unwrap();
    let results = execute(plan, &f.trash(), &f.journal()).unwrap();
    assert!(matches!(outcome(&results, "a"), Outcome::Skipped(_)));
    assert_eq!(fs::read(&a).unwrap(), b"changed");
    assert!(!f.root().join("new").exists(), "no folder for nothing");
}

#[test]
fn target_created_after_draft() {
    let f = Fixture::new();
    let a = f.file("Downloads/a", "1");
    let plan = f.plan(&f.all_files(), &[("a", rename("b"))]);
    let b = f.file("Downloads/b", "precious");
    let results = execute(plan, &f.trash(), &f.journal()).unwrap();
    assert!(!matches!(outcome(&results, "a"), Outcome::Done { .. }));
    assert_eq!(fs::read(&b).unwrap(), b"precious");
    assert!(a.exists());
}

#[test]
fn duplicate_survivor_gone() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "same");
    let copy = f.file("Downloads/a (1).txt", "same");
    let plan = f.plan(&f.detect(Duplicates), &[("a (1).txt", Action::Trash)]);
    fs::remove_file(f.root().join("a.txt")).unwrap();
    let results = execute(plan, &f.trash(), &f.journal()).unwrap();
    assert!(matches!(
        outcome(&results, "a (1).txt"),
        Outcome::Skipped(_)
    ));
    assert!(copy.exists());
}

#[test]
fn keeper_moved_in_same_batch() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    let choices = [("a.txt", move_to("docs")), ("a (1).txt", Action::Trash)];
    let plan = f.plan(&f.detect(Duplicates), &choices);
    let results = execute(plan, &f.trash(), &f.journal()).unwrap();
    assert!(
        results
            .iter()
            .all(|r| matches!(r.outcome, Outcome::Done { .. }))
    );
    assert_eq!(fs::read(f.root().join("docs/a.txt")).unwrap(), b"same");
}

#[test]
fn one_failure_does_not_stop_others() {
    let f = Fixture::new();
    let a = f.file("Downloads/a", "1");
    f.file("Downloads/b", "1");
    let choices = [("a", Action::Trash), ("b", Action::Trash)];
    let plan = f.plan(&f.all_files(), &choices);
    let mut trash = f.trash();
    trash.fail_on = Some(a.clone());
    let results = execute(plan, &trash, &f.journal()).unwrap();
    assert!(matches!(outcome(&results, "a"), Outcome::Failed(_)));
    assert!(matches!(outcome(&results, "b"), Outcome::Done { .. }));
    assert!(a.exists());
}

#[test]
fn unwritable_journal_touches_nothing() {
    let f = Fixture::new();
    let a = f.file("Downloads/a", "1");
    let plan = f.plan(&f.all_files(), &[("a", Action::Trash)]);
    let not_a_dir = f.file("journal", "a file");
    assert!(execute(plan, &f.trash(), &not_a_dir).is_err());
    assert!(a.exists());
}

#[test]
fn journal_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    Journal::create(&f.journal()).unwrap();
    let mode = |p| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(f.journal()), 0o700);
    let file = fs::read_dir(f.journal()).unwrap().next().unwrap().unwrap();
    assert_eq!(mode(file.path()), 0o600);
}

#[test]
fn truncated_last_line_is_tolerated() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    let plan = f.plan(&f.all_files(), &[("a", Action::Trash)]);
    execute(plan, &f.trash(), &f.journal()).unwrap();
    let file = fs::read_dir(f.journal()).unwrap().next().unwrap().unwrap();
    let file = file.path();
    let before = journal::read(&file).unwrap();
    let mut raw = fs::OpenOptions::new().append(true).open(&file).unwrap();
    raw.write_all(b"{\"Undone\":{\"se").unwrap();
    assert_eq!(journal::read(&file).unwrap(), before);

    // Later records must not be glued to the broken line.
    let mut journal = Journal::append_to(&file).unwrap();
    journal.write(&Record::BatchUndone).unwrap();
    assert_eq!(
        journal::read(&file).unwrap().last(),
        Some(&Record::BatchUndone)
    );
}
