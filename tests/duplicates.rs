mod common;

use std::fs;

use chrono::{Local, TimeZone};
use common::{Fixture, days_ago, file_names, find, set_mtime};
use kwad::detect::Detector;
use kwad::detect::duplicates::Duplicates;
use kwad::detect::installers::Installers;
use kwad::detect::sensitive::Sensitive;
use kwad::model::{Action, ActionKind};

#[test]
fn identical_copy_is_trashed() {
    let f = Fixture::new();
    f.file("Downloads/resume (1).pdf", "same");
    f.file("Downloads/resume.pdf", "same");
    set_mtime(&f.root().join("resume (1).pdf"), days_ago(9)); // older, yet still the copy
    let proposals = f.detect(Duplicates);
    let copy = find(&proposals, "resume (1).pdf");
    let kept = find(&proposals, "resume.pdf");
    assert_eq!(copy.suggested, Some(Action::Trash));
    assert_eq!(copy.reasons, ["Identical to resume.pdf"]);
    assert_eq!(kept.suggested, None);
    assert_eq!(kept.reasons, ["1 other identical copy"]);
    assert!(kept.keep_one_of.is_some());
    assert_eq!(kept.keep_one_of, copy.keep_one_of);
}

#[test]
fn identical_with_unrelated_names() {
    let f = Fixture::new();
    set_mtime(&f.file("Downloads/cv-a.pdf", "same"), days_ago(5));
    f.file("Downloads/sub/b-resume.pdf", "same");
    let proposals = f.detect(Duplicates);
    let copy = find(&proposals, "b-resume.pdf");
    assert_eq!(copy.suggested, Some(Action::Trash));
    assert_eq!(find(&proposals, "cv-a.pdf").suggested, None);
}

#[test]
fn reason_shows_folder_of_kept_file() {
    let f = Fixture::new();
    set_mtime(&f.file("Downloads/sub/a.pdf", "same"), days_ago(5));
    f.file("Downloads/b.pdf", "same");
    let proposals = f.detect(Duplicates);
    let copy = find(&proposals, "b.pdf");
    assert_eq!(copy.reasons, ["Identical to sub/a.pdf"]);
}

#[test]
fn all_numbered_keeps_oldest() {
    let f = Fixture::new();
    f.file("Downloads/c (1).pdf", "same");
    set_mtime(&f.file("Downloads/c (2).pdf", "same"), days_ago(5));
    f.file("Downloads/c (1) (1).pdf", "same");
    let proposals = f.detect(Duplicates);
    assert_eq!(proposals.len(), 3);
    assert_eq!(find(&proposals, "c (2).pdf").suggested, None);
    assert_eq!(find(&proposals, "c (1).pdf").suggested, Some(Action::Trash));
    assert_eq!(
        find(&proposals, "c (1) (1).pdf").suggested,
        Some(Action::Trash)
    );
}

#[test]
fn same_size_different_bytes() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "1234");
    f.file("Downloads/b.txt", "5678");
    assert!(f.detect(Duplicates).is_empty());
}

fn nov_7() -> std::time::SystemTime {
    let time = Local.with_ymd_and_hms(2026, 11, 7, 12, 0, 0).unwrap();
    time.into()
}

#[test]
fn numbered_but_different_is_renamed() {
    let f = Fixture::new();
    f.file("Downloads/photo.png", "one");
    set_mtime(&f.file("Downloads/photo (1).png", "two!"), nov_7());
    let proposals = f.detect(Duplicates);
    assert_eq!(file_names(&proposals), ["photo (1).png"]);
    let new_name = "photo 2026-11-07.png".to_string();
    assert_eq!(proposals[0].suggested, Some(Action::Rename { new_name }));
    assert_eq!(
        proposals[0].reasons,
        ["Named like photo.png, but the content is different"]
    );
    assert!(proposals[0].allowed.contains(&ActionKind::Trash));
}

#[test]
fn rename_target_taken() {
    let f = Fixture::new();
    f.file("Downloads/photo.png", "one");
    f.file("Downloads/photo 2026-11-07.png", "three");
    set_mtime(&f.file("Downloads/photo (1).png", "two!"), nov_7());
    set_mtime(&f.file("Downloads/photo (2).png", "four!!"), nov_7());
    let proposals = f.detect(Duplicates);
    let name = |n: &str| match &find(&proposals, n).suggested {
        Some(Action::Rename { new_name }) => new_name.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(name("photo (1).png"), "photo 2026-11-07 2.png");
    assert_eq!(name("photo (2).png"), "photo 2026-11-07 3.png");
}

#[test]
fn ignores_empty_hardlinks_and_projects() {
    let f = Fixture::new();
    f.file("Downloads/empty1", "");
    f.file("Downloads/empty2", "");
    let a = f.file("Downloads/a.txt", "same");
    fs::hard_link(&a, f.root().join("a-link.txt")).unwrap();
    f.file("Downloads/p/package.json", "{}");
    f.file("Downloads/p/a.txt", "same");
    assert!(f.detect(Duplicates).is_empty());
}

#[test]
fn sensitive_duplicate_is_never_trashed() {
    let f = Fixture::new();
    f.file("Downloads/backup-codes.txt", "1234");
    f.file("Downloads/backup-codes (1).txt", "1234");
    let proposals = f.detect_at(&f.root(), vec![Box::new(Sensitive), Box::new(Duplicates)]);
    assert_eq!(proposals.len(), 2);
    for p in &proposals {
        assert!(!p.allowed.contains(&ActionKind::Trash));
        assert!(matches!(p.suggested, Some(Action::Move { .. })));
    }
}

#[test]
fn hard_link_of_a_copy_is_not_called_different() {
    let f = Fixture::new();
    let a = f.file("Downloads/a.txt", "same");
    fs::hard_link(&a, f.root().join("x (1).txt")).unwrap();
    f.file("Downloads/x.txt", "same");
    for p in f.detect(Duplicates) {
        assert!(!matches!(p.suggested, Some(Action::Rename { .. })), "{p:?}");
    }
}

#[test]
fn nested_text_and_code_belong_to_their_folder() {
    let f = Fixture::new();
    f.file("Downloads/kit-a/ref/guide.md", "same");
    f.file("Downloads/kit-b/guide.md", "same");
    assert!(f.detect(Duplicates).is_empty());
}

#[test]
fn loose_copy_of_a_nested_file_is_the_one_to_go() {
    let f = Fixture::new();
    set_mtime(&f.file("Downloads/guide.md", "same"), days_ago(9));
    f.file("Downloads/kit-a/guide.md", "same");
    let proposals = f.detect(Duplicates);
    let loose = proposals
        .iter()
        .find(|p| p.path.parent().unwrap() == f.root());
    assert_eq!(loose.unwrap().suggested, Some(Action::Trash));
    assert_eq!(loose.unwrap().reasons, ["Identical to kit-a/guide.md"]);
}

#[test]
fn another_detector_cannot_turn_the_kept_copy_into_trash() {
    let f = Fixture::new();
    f.file("Downloads/ExampleApp.dmg", "same");
    f.file("Downloads/ExampleApp (1).dmg", "same");
    f.file("Applications/ExampleApp.app/Contents/x", "1");
    let detectors: Vec<Box<dyn Detector>> = vec![Box::new(Duplicates), Box::new(Installers)];
    let proposals = f.detect_at(&f.root(), detectors);
    let kept = find(&proposals, "ExampleApp.dmg");
    assert_eq!(kept.suggested, None);
    assert_eq!(kept.reasons[0], "1 other identical copy");
    let copy = find(&proposals, "ExampleApp (1).dmg");
    assert_eq!(copy.suggested, Some(Action::Trash));
}

#[test]
fn copies_of_a_sensitive_file_are_not_offered_for_trash() {
    let f = Fixture::new();
    f.file("Downloads/recovery-codes.txt", "1234");
    f.file("Downloads/download.txt", "1234");
    let proposals = f.detect_at(&f.root(), vec![Box::new(Sensitive), Box::new(Duplicates)]);
    for p in &proposals {
        assert!(!p.allowed.contains(&ActionKind::Trash), "{p:?}");
        assert_ne!(p.suggested, Some(Action::Trash));
    }
}
