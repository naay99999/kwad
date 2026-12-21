mod common;

use std::process::{Command, Output, Stdio};

use common::{Fixture, snapshot};

fn kwad(f: &Fixture, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kwad"))
        .args(args)
        .env("HOME", f.home())
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn scan_changes_nothing() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    f.file("Downloads/recovery-codes.txt", "1234");
    let before = snapshot(f.home());
    let root = f.root();
    let out = kwad(&f, &["scan", "--tidy", root.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("a (1).txt"), "{stdout}");
    assert_eq!(snapshot(f.home()), before);
}

#[test]
fn scan_takes_path_and_excludes() {
    let f = Fixture::new();
    f.file("stuff/recovery-codes.txt", "1");
    f.file("stuff/skip/backup-codes.txt", "1");
    let root = f.home().join("stuff");
    let skip = root.join("skip");
    let args = [
        "scan",
        "--tidy",
        root.to_str().unwrap(),
        "--exclude",
        skip.to_str().unwrap(),
    ];
    let stdout = String::from_utf8(kwad(&f, &args).stdout).unwrap();
    assert!(stdout.contains("recovery-codes.txt"));
    assert!(!stdout.contains("backup-codes.txt"));
}

#[test]
fn has_no_yes_flag() {
    let f = Fixture::new();
    for args in [
        &["--yes", "."][..],
        &["undo", "--yes"],
        &["-y", "."],
        &["tidy", "--yes", "."],
        &["scan", "--yes"],
    ] {
        assert!(!kwad(&f, args).status.success());
    }
}

#[test]
fn changing_files_requires_a_terminal() {
    let f = Fixture::new();
    for args in [vec![], vec!["undo"], vec!["tidy", "."]] {
        let out = kwad(&f, &args);
        assert!(!out.status.success());
        assert!(String::from_utf8(out.stderr).unwrap().contains("terminal"));
    }
}

#[test]
fn explains_bad_paths() {
    let f = Fixture::new();
    for path in ["/no/such/folder", "/System"] {
        let out = kwad(&f, &["scan", path]);
        assert!(!out.status.success());
        assert!(String::from_utf8(out.stderr).unwrap().contains(path));
    }
}

#[test]
fn speaks_english() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    f.file("Downloads/recovery-codes.txt", "1234");
    for args in [
        &["--help"][..],
        &["scan", "--help"],
        &["tidy", "--help"],
        &["scan"],
        &["undo"],
        &[],
    ] {
        let out = kwad(&f, args);
        let text = [out.stdout, out.stderr].concat();
        let text = String::from_utf8(text).unwrap();
        assert!(!text.is_empty());
        let thai = |c: char| ('\u{e00}'..='\u{e7f}').contains(&c);
        assert!(!text.contains(thai), "{args:?}: {text}");
    }
}

#[test]
fn tidy_needs_a_folder() {
    let f = Fixture::new();
    for args in [&["tidy"][..], &["scan", "--tidy"]] {
        let out = kwad(&f, args);
        assert!(!out.status.success());
        assert!(String::from_utf8(out.stderr).unwrap().contains("PATH"));
    }
}

#[test]
fn scans_home_for_space_by_default() {
    let f = Fixture::new();
    f.file("w/p/package.json", "{}");
    f.file("w/p/bun.lock", "");
    f.file("w/p/node_modules/big.js", vec![b'x'; 2_000_000]);
    f.file("w/p/node_modules/m/node_modules/tiny.js", "1");
    f.repo("w/p");
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    let before = snapshot(f.home());
    let out = kwad(&f, &["scan"]);
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.starts_with("Free to rebuild\n  w/p/node_modules"),
        "{stdout}"
    );
    assert!(stdout.contains("Delete permanently"));
    assert!(!stdout.contains("a (1).txt"), "that is for kwad tidy");
    assert_eq!(snapshot(f.home()), before);
}
