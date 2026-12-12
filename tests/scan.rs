mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use common::Fixture;
use kwad::model::FileStamp;
use kwad::scan::{EntryKind, Scan, ScanError, scan};

fn names(scan: &Scan) -> Vec<String> {
    let mut names: Vec<_> = scan
        .entries
        .iter()
        .map(|e| {
            let rel = e.path.strip_prefix(&scan.root).unwrap();
            rel.to_str().unwrap().to_string()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn lists_files_with_depth() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "1");
    f.file("Downloads/x/b.txt", "22");
    let s = f.scan();
    assert_eq!(names(&s), ["a.txt", "x/b.txt"]);
    let depth = |n: &str| s.entries.iter().find(|e| e.path.ends_with(n)).unwrap();
    assert_eq!(depth("a.txt").depth, 1);
    assert_eq!(depth("b.txt").depth, 2);
    assert_eq!(depth("b.txt").size, 2);
}

#[test]
fn stamp_changes_with_content() {
    let f = Fixture::new();
    let p = f.file("Downloads/a.txt", "1");
    let before = FileStamp::of(&p).unwrap();
    assert_eq!(before, FileStamp::of(&p).unwrap());
    fs::write(&p, "22").unwrap();
    assert_ne!(before, FileStamp::of(&p).unwrap());
}

#[test]
fn skips_hidden_and_symlinks() {
    let f = Fixture::new();
    let real = f.file("Downloads/real.txt", "1");
    f.file("Downloads/.hidden", "1");
    f.file("Downloads/.dir/f", "1");
    symlink(&real, f.root().join("link.txt")).unwrap();
    symlink(f.home(), f.root().join("linkdir")).unwrap();
    assert_eq!(names(&f.scan()), ["real.txt"]);
}

#[test]
fn bundle_is_one_entry() {
    let f = Fixture::new();
    f.file("Downloads/A.app/Contents/x", "12345");
    let s = f.scan();
    assert_eq!(names(&s), ["A.app"]);
    assert!(matches!(s.entries[0].kind, EntryKind::Bundle));
    assert_eq!(s.entries[0].size, 5);
}

#[test]
fn node_modules_is_one_entry_even_under_hidden_dir_in_project() {
    let f = Fixture::new();
    f.file("Downloads/p/package.json", "{}");
    f.file("Downloads/p/.agents/notes.txt", "1");
    f.file("Downloads/p/.agents/node_modules/m/i.js", "123");
    f.file("Downloads/p/.git/node_modules/m/i.js", "123");
    let s = f.scan();
    assert_eq!(names(&s), ["p/.agents/node_modules", "p/package.json"]);
    let nm = s
        .entries
        .iter()
        .find(|e| matches!(e.kind, EntryKind::NodeModules))
        .unwrap();
    assert_eq!(nm.size, 3);
}

#[test]
fn project_is_outermost_marker() {
    let f = Fixture::new();
    f.file("Downloads/p/package.json", "{}");
    f.file("Downloads/p/packages/ui/package.json", "{}");
    f.file("Downloads/p/packages/ui/a.png", "1");
    f.file("Downloads/loose.png", "1");
    let s = f.scan();
    let project = |n: &str| {
        let e = s.entries.iter().find(|e| e.path.ends_with(n)).unwrap();
        e.project.clone()
    };
    assert_eq!(project("a.png"), Some(f.root().join("p")));
    assert_eq!(project("loose.png"), None);
}

#[test]
fn root_inside_project() {
    let f = Fixture::new();
    f.dir("p/.git");
    f.file("p/src/a.txt", "1");
    let s = f.scan_at(&f.home().join("p/src"));
    assert_eq!(s.entries[0].project, Some(f.home().join("p")));
}

#[test]
fn home_git_repo_is_not_a_project() {
    let f = Fixture::new();
    f.dir(".git");
    f.file("Downloads/a.txt", "1");
    assert_eq!(f.scan().entries[0].project, None);
    let from_home = f.scan_at(f.home());
    assert_eq!(from_home.entries[0].project, None);
}

#[test]
fn excludes_path() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "1");
    f.file("Downloads/x/b.txt", "1");
    let mut o = f.options();
    o.excludes = vec![f.root().join("x")];
    let s = scan(&f.root(), &o, &|_| {}).unwrap();
    assert_eq!(names(&s), ["a.txt"]);
}

#[test]
fn unreadable_dir_is_counted() {
    let f = Fixture::new();
    f.file("Downloads/a.txt", "1");
    f.file("Downloads/locked/b.txt", "1");
    let locked = f.root().join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let s = f.scan();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(s.unreadable, 1);
    assert_eq!(names(&s), ["a.txt"]);
}

#[test]
fn skips_home_library_when_scanning_home() {
    let f = Fixture::new();
    f.file("Library/x.txt", "1");
    f.file("Downloads/a.txt", "1");
    assert_eq!(names(&f.scan_at(f.home())), ["Downloads/a.txt"]);
}

#[test]
fn forbids_system_roots() {
    let f = Fixture::new();
    let lib = f.dir("Library/x");
    let roots = [
        Path::new("/"),
        Path::new("/System"),
        Path::new("/Library"),
        lib.parent().unwrap(),
        &lib,
    ];
    for root in roots {
        let r = scan(root, &f.options(), &|_| {});
        assert!(matches!(r, Err(ScanError::Forbidden(_))), "{root:?}");
    }
}

#[test]
fn rejects_files_and_missing_roots() {
    let f = Fixture::new();
    let file = f.file("a.txt", "1");
    let r = scan(&file, &f.options(), &|_| {});
    assert!(matches!(r, Err(ScanError::NotADirectory(_))));
    let r = scan(&f.home().join("nope"), &f.options(), &|_| {});
    assert!(matches!(r, Err(ScanError::Io(_))));
}

#[test]
fn compose_and_php_folders_are_projects() {
    for marker in [
        "docker-compose.yml",
        "compose.yaml",
        "composer.json",
        "wp-config.php",
    ] {
        let f = Fixture::new();
        f.file(&format!("Downloads/site/{marker}"), "x");
        let project = f.scan().entries[0].project.clone();
        assert_eq!(project, Some(f.root().join("site")), "{marker}");
    }
}

#[test]
fn standard_home_folders_are_never_projects() {
    let f = Fixture::new();
    f.file("Downloads/docker-compose.yml", "downloaded");
    f.file("Downloads/a.pdf", "1");
    assert!(f.scan().entries.iter().all(|e| e.project.is_none()));
    assert!(
        f.scan_at(f.home())
            .entries
            .iter()
            .all(|e| e.project.is_none())
    );
}

#[test]
fn document_packages_are_one_entry() {
    for name in [
        "Film.imovielibrary",
        "Cut.fcpbundle",
        "Note.rtfd",
        "Talk.key",
        "Doc.pages",
        "Sum.numbers",
        "Song.logicx",
        "Song.band",
        "Disk.sparsebundle",
        "App.xcodeproj",
    ] {
        let f = Fixture::new();
        f.file(&format!("Downloads/{name}/Data/pic.png"), "1");
        assert_eq!(names(&f.scan()), [name]);
    }
}
