mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::{Fixture, snapshot, yes};
use kwad::detect::{self, Ctx};
use kwad::exec::{Outcome, execute};
use kwad::tui::{App, Event};
use kwad::undo;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Paths and contents, without times: folders get new ones along the way.
fn contents(f: &Fixture) -> BTreeMap<PathBuf, Vec<u8>> {
    let all = snapshot(&f.root()).into_iter();
    all.map(|(path, (_, content))| (path, content)).collect()
}

#[test]
fn scan_choose_confirm_undo() {
    let f = Fixture::new();
    f.dir("Pictures");
    f.file("Downloads/recovery-codes.txt", "1234");
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    f.file("Downloads/photo.png", "image");
    f.file("Downloads/b.txt", "one");
    f.file("Downloads/b (1).txt", "two!");
    let before = contents(&f);

    let detectors = detect::tidy();
    let (scan, env) = (f.scan(), f.env());
    let ctx = Ctx {
        scan: &scan,
        env: &env,
    };
    let titles = detectors.iter().map(|d| (d.id(), d.title())).collect();
    let proposals = detect::run(&detectors, &ctx);
    let rows = proposals.len();
    let mut app = App::new(f.root(), f.home().to_path_buf(), proposals, titles);

    let mut press = |code| app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    // Accept every suggestion; the kept copy has none, so leave its menu again.
    for _ in 0..rows {
        press(KeyCode::Char(' '));
        press(KeyCode::Esc);
        press(KeyCode::Down);
    }
    press(KeyCode::Enter);
    let Event::Execute(plan) = press(KeyCode::Char('y')) else {
        panic!("not confirmed");
    };
    let results = execute(plan, &f.trash(), &f.journal()).unwrap();
    assert_eq!(results.len(), 4);
    for r in &results {
        assert!(matches!(r.outcome, Outcome::Done { .. }), "{r:?}");
    }
    assert!(f.root().join("_Sensitive/recovery-codes.txt").exists());
    assert!(f.root().join("a.txt").exists());
    assert!(!f.root().join("a (1).txt").exists());
    assert!(f.home().join("Pictures/photo.png").exists());
    assert!(!f.root().join("b (1).txt").exists());

    let plan = undo::latest(&f.journal(), &f.home().join(".Trash")).unwrap();
    undo::run(plan.unwrap(), yes()).unwrap();
    assert_eq!(contents(&f), before);
}
