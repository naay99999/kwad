use std::io;

use kwad::fsops::rename_excl;

#[test]
fn rename_excl_moves_file() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    std::fs::write(&a, "x").unwrap();
    rename_excl(&a, &b).unwrap();
    assert!(!a.exists());
    assert_eq!(std::fs::read(&b).unwrap(), b"x");
}

#[test]
fn rename_excl_never_overwrites() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    std::fs::write(&a, "new").unwrap();
    std::fs::write(&b, "old").unwrap();
    assert_eq!(
        rename_excl(&a, &b).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(std::fs::read(&b).unwrap(), b"old");
    assert!(a.exists());
}
