mod common;

use std::collections::HashSet;

use common::{Fixture, find};
use kwad::apps;
use kwad::detect::caches::Caches;
use kwad::detect::{self, Ctx, Env};
use kwad::model::{Action, ActionKind, Proposal, Risk};
use kwad::scan::{ScanOptions, scan};

fn caches(f: &Fixture, running: &[&str]) -> Vec<Proposal> {
    let running = running.iter().map(|id| id.to_string()).collect();
    let env = Env { running, ..f.env() };
    f.free_rows(Caches { min_bytes: 1 }, &env)
}

#[test]
fn known_caches_only_go_to_the_trash() {
    let f = Fixture::new();
    f.file("Library/Caches/com.spotify.client/a", "1");
    f.file(".cache/whisper/base.pt", "1");
    let rows = caches(&f, &[]);
    assert_eq!(rows.len(), 2);
    for p in &rows {
        assert_eq!(p.risk, Some(Risk::Costly));
        assert_eq!(p.suggested, Some(Action::Trash));
        assert_eq!(p.allowed, [ActionKind::Trash]);
        assert_eq!(p.reasons.len(), 2, "says what it costs");
    }
}

#[test]
fn unknown_caches_are_for_the_user_to_decide() {
    let f = Fixture::new();
    f.file("Library/Caches/thing/a", "1");
    f.file("Library/Caches/org.example.app/a", "1");
    f.file("Library/Caches/loose-file", "1");
    f.file(".cache/keys/server.pem", "1");
    let rows = caches(&f, &[]);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|p| p.risk == Some(Risk::Unsure)));
    assert!(rows.iter().all(|p| p.suggested.is_none()));
    assert_eq!(find(&rows, "thing").warnings.len(), 1, "owner not checked");
    assert_eq!(find(&rows, "org.example.app").owners, ["org.example.app"]);
}

#[test]
fn running_apps_keep_their_caches() {
    let f = Fixture::new();
    f.file("Library/Caches/com.spotify.client/a", "1");
    f.file("Library/Caches/JetBrains/a", "1");
    f.file("Library/Caches/ms-playwright/a", "1");
    let rows = caches(&f, &["com.spotify.client", "com.jetbrains.goland"]);
    assert!(find(&rows, "com.spotify.client").allowed.is_empty());
    assert!(find(&rows, "JetBrains").allowed.is_empty());
    assert_eq!(find(&rows, "ms-playwright").allowed, [ActionKind::Trash]);
}

#[test]
fn respects_excludes_and_the_chosen_folder() {
    let f = Fixture::new();
    f.file("Library/Caches/com.spotify.client/a", "1");
    let env = f.env();
    for (root, exclude, expected) in [
        (f.home().to_path_buf(), None, 1),
        (f.home().to_path_buf(), Some("Library/Caches"), 0),
        (f.root(), None, 0),
    ] {
        let options = ScanOptions {
            excludes: exclude.iter().map(|x| f.home().join(x)).collect(),
            generated: true,
            ..f.options()
        };
        let scan = scan(&root, &options, &|_| {}).unwrap();
        let detectors: Vec<Box<dyn detect::Detector>> = vec![Box::new(Caches { min_bytes: 1 })];
        let ctx = Ctx {
            scan: &scan,
            env: &env,
        };
        assert_eq!(detect::run(&detectors, &ctx).len(), expected);
    }
}

#[test]
fn matches_apps_by_id_or_family() {
    let running = HashSet::from(["com.jetbrains.intellij".to_string()]);
    let any = |id: &str| apps::any_running(&[id.to_string()], &running);
    assert!(any("com.jetbrains.intellij"));
    assert!(any("com.JetBrains."));
    assert!(!any("com.jetbrains"));
    assert!(!apps::any_running(&[], &running));
}
