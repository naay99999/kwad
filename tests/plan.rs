mod common;

use common::{Fixture, find, move_to, rename, yes};
use kwad::detect::duplicates::Duplicates;
use kwad::detect::sensitive::Sensitive;
use kwad::model::Action;
use kwad::plan::{Issue, UserConfirmation, draft};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn only_y_confirms() {
    for c in ['y', 'ั'] {
        assert!(UserConfirmation::from_key(&key(KeyCode::Char(c))).is_some());
    }
    for code in [KeyCode::Enter, KeyCode::Char('Y'), KeyCode::Char(' ')] {
        assert!(UserConfirmation::from_key(&key(code)).is_none());
    }
    let ctrl_y = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL);
    assert!(UserConfirmation::from_key(&ctrl_y).is_none());
    for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
        let k = KeyEvent::new_with_kind(KeyCode::Char('y'), KeyModifiers::NONE, kind);
        assert!(UserConfirmation::from_key(&k).is_none());
    }
}

#[test]
fn trash_runs_before_moves() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    f.file("Downloads/b", "1");
    let choices = [(0, rename("c")), (1, Action::Trash)];
    let d = draft(&f.root(), &f.all_files(), &choices);
    assert_eq!(d.ops()[0].action, Action::Trash);
    assert_eq!(d.ops()[1].target, Some(f.root().join("c")));
    assert!(d.confirm(yes()).is_ok());
}

#[test]
fn nothing_chosen_cannot_be_confirmed() {
    let f = Fixture::new();
    assert!(draft(&f.root(), &[], &[]).confirm(yes()).is_err());
}

#[test]
fn cannot_trash_every_copy() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/b.txt", "same");
    let p = f.detect(Duplicates);
    let d = draft(&f.root(), &p, &[(0, Action::Trash), (1, Action::Trash)]);
    assert!(matches!(&d.issues()[0], Issue::NoSurvivor(files) if files.len() == 2));
    assert!(d.confirm(yes()).is_err());

    let d = draft(&f.root(), &p, &[(0, Action::Trash)]);
    assert!(d.issues().is_empty());
    let survivor = (p[1].path.clone(), p[1].stamp.clone());
    assert_eq!(d.ops()[0].survivors, [survivor]);
}

#[test]
fn disallowed_action() {
    let f = Fixture::new();
    f.file("Downloads/recovery-codes.txt", "1");
    let p = f.detect(Sensitive);
    let d = draft(&f.root(), &p, &[(0, Action::Trash)]);
    assert!(matches!(d.issues(), [Issue::NotAllowed(_)]));
    assert!(d.confirm(yes()).is_err());
}

#[test]
fn conflict_with_existing() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    f.file("Downloads/b", "1");
    let p = f.all_files();
    let d = draft(&f.root(), &p, &[(0, rename("b"))]);
    assert!(matches!(d.issues(), [Issue::NameConflict { .. }]));

    // Taking over the name of a file that goes to the trash first is fine.
    let d = draft(&f.root(), &p, &[(0, rename("b")), (1, Action::Trash)]);
    assert!(d.issues().is_empty());
}

#[test]
fn two_files_same_target() {
    let f = Fixture::new();
    f.file("Downloads/x/a.txt", "1");
    f.file("Downloads/y/A.txt", "2");
    let to = f.home().join("Pictures");
    let choices = [(0, move_to(&to)), (1, move_to(&to))];
    let d = draft(&f.root(), &f.all_files(), &choices);
    assert!(matches!(d.issues(), [Issue::NameConflict { .. }]));
}

#[test]
fn invalid_names() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    f.file("Downloads/file", "1");
    for name in ["", ".", "..", "a/b", "a\0b"] {
        let d = draft(&f.root(), &f.all_files(), &[(0, rename(name))]);
        assert!(matches!(d.issues(), [Issue::InvalidName(_)]), "{name:?}");
    }
    let into_file = move_to(f.root().join("file"));
    let d = draft(&f.root(), &f.all_files(), &[(0, into_file)]);
    assert!(matches!(d.issues(), [Issue::InvalidName(_)]));
}

#[test]
fn missing_dir_is_listed() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    f.file("Downloads/b", "1");
    // Relative folders start at the scanned one.
    let choices = [(0, move_to("_Sensitive")), (1, move_to("_Sensitive"))];
    let d = draft(&f.root(), &f.all_files(), &choices);
    assert_eq!(d.new_dirs(), [f.root().join("_Sensitive")]);
    assert_eq!(d.ops()[0].target, Some(f.root().join("_Sensitive/a")));
}

#[test]
fn warns_when_evidence_is_trashed() {
    let f = Fixture::new();
    let evidence = f.file("Downloads/extracted.png", "1");
    f.file("Downloads/kit.zip", "1");
    let mut p = f.all_files(); // [extracted.png, kit.zip]
    p[1].evidence = vec![evidence];
    let d = draft(&f.root(), &p, &[(1, Action::Trash)]);
    assert!(d.warnings().is_empty());
    let d = draft(&f.root(), &p, &[(0, Action::Trash), (1, Action::Trash)]);
    assert_eq!(d.warnings().len(), 1);
    assert!(d.warnings()[0].contains("kit.zip"));
}

#[test]
fn carries_warnings_of_chosen_items() {
    let f = Fixture::new();
    f.file("Downloads/a", "1");
    f.file("Downloads/b", "1");
    let mut p = f.all_files();
    p[0].warnings.push("careful".into());
    p[1].warnings.push("not chosen".into());
    let d = draft(&f.root(), &p, &[(0, Action::Trash)]);
    assert_eq!(d.warnings(), ["a: careful"]);
}

#[test]
fn trash_bytes_counts_only_trash() {
    let f = Fixture::new();
    f.file("Downloads/a", "123");
    f.file("Downloads/b", "12345");
    let p = f.all_files();
    assert_eq!(find(&p, "a").size, 3);
    let d = draft(&f.root(), &p, &[(0, Action::Trash), (1, rename("c"))]);
    assert_eq!(d.bytes(&Action::Trash), 3);
}
