mod common;

use std::fs::File;
use std::io::Write;

use common::{Fixture, file_names};
use kwad::detect::installers::{Installers, app_key};
use kwad::model::Action;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn zip(f: &Fixture, rel: &str, files: &[(&str, &str)]) {
    let mut z = ZipWriter::new(File::create(f.file(rel, "")).unwrap());
    for (name, content) in files {
        z.start_file(*name, SimpleFileOptions::default()).unwrap();
        z.write_all(content.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}

fn install(f: &Fixture, name: &str, version: &str) {
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
        <key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
    );
    f.file(
        &format!("Applications/{name}.app/Contents/Info.plist"),
        plist,
    );
}

#[test]
fn fully_extracted_zip() {
    let f = Fixture::new();
    zip(&f, "Downloads/kit.zip", &[("a.txt", "1"), ("d/b.txt", "2")]);
    let a = f.file("Downloads/kit/a.txt", "1");
    let b = f.file("Downloads/kit/d/b.txt", "2");
    let p = f.detect(Installers);
    assert_eq!(p[0].suggested, Some(Action::Trash));
    assert_eq!(p[0].reasons, ["Already extracted to kit/ (2 of 2 files)"]);
    assert_eq!(p[0].evidence, [a, b]);
}

#[test]
fn extracted_beside_zip() {
    let f = Fixture::new();
    zip(&f, "Downloads/kit-2026.zip", &[("kit/a.txt", "1")]);
    f.file("Downloads/kit/a.txt", "1");
    let p = f.detect(Installers);
    assert_eq!(p[0].suggested, Some(Action::Trash));
    assert_eq!(p[0].reasons, ["Already extracted to kit/ (1 of 1 files)"]);
}

#[test]
fn missing_or_edited_file_means_no_proposal() {
    let f = Fixture::new();
    zip(&f, "Downloads/a.zip", &[("1.txt", "1"), ("2.txt", "2")]);
    f.file("Downloads/a/1.txt", "1");
    zip(&f, "Downloads/b.zip", &[("1.txt", "old")]);
    f.file("Downloads/b/1.txt", "new");
    assert!(f.detect(Installers).is_empty());
}

#[test]
fn ignores_macosx_metadata() {
    let f = Fixture::new();
    let files = [
        ("a.txt", "1"),
        ("__MACOSX/._a.txt", "x"),
        (".DS_Store", "x"),
    ];
    zip(&f, "Downloads/kit.zip", &files);
    f.file("Downloads/kit/a.txt", "1");
    let p = f.detect(Installers);
    assert_eq!(p[0].reasons, ["Already extracted to kit/ (1 of 1 files)"]);
}

#[test]
fn thai_names_are_matched() {
    let f = Fixture::new();
    zip(&f, "Downloads/งาน.zip", &[("สรุป.txt", "1")]);
    f.file("Downloads/งาน/สรุป.txt", "1");
    assert_eq!(f.detect(Installers).len(), 1);
}

#[test]
fn empty_corrupt_or_traversal_zip() {
    let f = Fixture::new();
    zip(&f, "Downloads/empty.zip", &[]);
    f.file("Downloads/corrupt.zip", "not a zip");
    zip(&f, "Downloads/up.zip", &[("../x", "1")]);
    f.file("x", "1");
    assert!(f.detect(Installers).is_empty());
}

#[test]
fn app_key_strips_version_and_arch() {
    assert_eq!(app_key("ExampleApp-0.78.0-arm64"), "exampleapp");
    assert_eq!(app_key("Visual Studio Code"), "visualstudiocode");
    assert_eq!(app_key("Figma_v12 (1)"), "figma");
    assert_eq!(app_key("Zoom Installer"), "zoom");
    assert_eq!(app_key("1Password-8.10.1"), "1password");
}

#[test]
fn dmg_of_installed_app() {
    let f = Fixture::new();
    f.file("Downloads/ExampleApp-0.78.0-arm64.dmg", "x");
    install(&f, "ExampleApp", "0.78.0");
    let p = f.detect(Installers);
    assert_eq!(p[0].suggested, Some(Action::Trash));
    let reason = "ExampleApp.app 0.78.0 is installed (matched by name)";
    assert_eq!(p[0].reasons, [reason]);
}

#[test]
fn dmg_newer_than_installed_or_not_installed() {
    let f = Fixture::new();
    f.file("Downloads/ExampleApp-0.78.0.dmg", "x");
    f.file("Downloads/Other-1.0.dmg", "x");
    f.file("Downloads/1.0.dmg", "x");
    install(&f, "ExampleApp", "0.9.0");
    assert!(f.detect(Installers).is_empty(), "0.9 is older than 0.78");
}

#[test]
fn pkg_without_version() {
    let f = Fixture::new();
    f.file("Downloads/zoom.pkg", "x");
    install(&f, "Zoom", "6.1");
    assert_eq!(file_names(&f.detect(Installers)), ["zoom.pkg"]);
}

#[test]
fn zip_with_only_app() {
    let f = Fixture::new();
    let files = [
        ("Sample App.app/Contents/Info.plist", "x"),
        ("Sample App.app/Contents/MacOS/Sample", "y"),
    ];
    zip(&f, "Downloads/sample-app-darwin-arm64.zip", &files);
    assert!(f.detect(Installers).is_empty());
    install(&f, "Sample App", "1.0");
    let p = f.detect(Installers);
    assert_eq!(p[0].suggested, Some(Action::Trash));
}
