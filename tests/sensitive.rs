mod common;

use common::{Fixture, file_names, find};
use kwad::detect::sensitive::Sensitive;
use kwad::detect::{Ctx, Detector};
use kwad::model::{Action, ActionKind};

#[test]
fn recovery_codes_move_to_sensitive() {
    let f = Fixture::new();
    f.file("Downloads/example-recovery-codes.txt", "1234");
    let proposals = f.detect(Sensitive);
    let p = find(&proposals, "example-recovery-codes.txt");
    let to_dir = f.root().join("_Sensitive");
    assert_eq!(p.suggested, Some(Action::Move { to_dir }));
    assert_eq!(p.allowed, [ActionKind::Move, ActionKind::Rename]);
    assert_eq!(p.reasons, ["Name suggests a secret (recovery code)"]);
}

#[test]
fn matches_names() {
    let f = Fixture::new();
    let names = [
        "AWS credentials.csv",
        "id_rsa",
        "my_backup-codes.txt",
        "service-account.json",
        "รหัสผ่าน.txt",
    ];
    for n in names {
        f.file(&format!("Downloads/{n}"), "1");
    }
    f.file("Downloads/holiday.txt", "1");
    assert_eq!(file_names(&f.detect(Sensitive)), names);
}

#[test]
fn matches_extensions() {
    let f = Fixture::new();
    let names = [
        "a.jks",
        "b.keystore",
        "c.ovpn",
        "d.p12",
        "e.P8",
        "f.pem",
        "prod.env",
    ];
    for n in names {
        f.file(&format!("Downloads/{n}"), "1");
    }
    assert_eq!(file_names(&f.detect(Sensitive)), names);
}

#[test]
fn matches_private_key_header() {
    let f = Fixture::new();
    f.file(
        "Downloads/notes.txt",
        "-----BEGIN OPENSSH PRIVATE KEY-----\nabc",
    );
    f.file("Downloads/cert.txt", "-----BEGIN CERTIFICATE-----\nabc");
    assert_eq!(file_names(&f.detect(Sensitive)), ["notes.txt"]);
}

#[test]
fn reason_never_contains_content() {
    let f = Fixture::new();
    f.file("Downloads/password.txt", "HUNTER2-XYZ");
    f.file(
        "Downloads/n.txt",
        "-----BEGIN RSA PRIVATE KEY-----\nHUNTER2-XYZ",
    );
    for p in f.detect(Sensitive) {
        let shown = format!("{:?}{:?}", p.reasons, p.warnings);
        assert!(!shown.contains("HUNTER2"), "{shown}");
    }
}

#[test]
fn keynote_file_is_not_sensitive() {
    let f = Fixture::new();
    f.file("Downloads/slides.key", b"PK\x03\x04rest");
    f.file("Downloads/server.key", "abc");
    assert_eq!(file_names(&f.detect(Sensitive)), ["server.key"]);
}

#[test]
fn already_in_sensitive_dir() {
    let f = Fixture::new();
    let path = f.file("Downloads/_Sensitive/a.txt", "1");
    f.file("Downloads/_Sensitive/recovery-codes.txt", "1");
    let (scan, env) = (f.scan(), f.env());
    let findings = Sensitive.detect(&Ctx {
        scan: &scan,
        env: &env,
    });
    assert!(findings.proposals.is_empty());
    assert!(findings.forbids.contains(&(path, ActionKind::Trash)));
}

#[test]
fn ignores_video_names_and_projects() {
    let f = Fixture::new();
    f.file("Downloads/secret-clerk-ep3.mp4", "1");
    f.file("Downloads/p/package.json", "{}");
    f.file("Downloads/p/credentials.json", "1");
    assert!(f.detect(Sensitive).is_empty());
}

#[test]
fn nested_file_is_shown_without_suggesting_to_break_up_its_folder() {
    let f = Fixture::new();
    f.file("Downloads/backup/env/app.env", "1");
    let p = f.detect(Sensitive);
    assert_eq!(p[0].suggested, None);
    assert_eq!(p[0].allowed, [ActionKind::Move, ActionKind::Rename]);
    assert_eq!(
        p[0].warnings,
        ["Part of the backup folder; moving it out leaves that folder incomplete"]
    );
}
