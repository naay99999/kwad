mod common;

use common::Fixture;
use kwad::detect::{Env, caches::Caches};
use kwad::exec::{OpResult, Outcome};
use kwad::model::{Action, Proposal};
use kwad::tui::{Event, FreeApp, FreeScreen, Update, draw_free};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;

const GB: u64 = 1_000_000_000;

fn found(rows: Vec<Proposal>) -> impl Iterator<Item = Update> {
    rows.into_iter().map(|p| Update::Found(Box::new(p)))
}

fn scanning(f: &Fixture) -> FreeApp {
    FreeApp::new(f.home().into(), f.home().into(), 27 * GB)
}

/// `one` has two folders to rebuild, `two` one that costs something, and `three`
/// two that the user has to decide about.
fn app(f: &Fixture) -> FreeApp {
    f.file("w/one/bun.lock", "");
    f.file("w/one/package.json", "");
    f.file("w/one/node_modules/x", vec![1; 50_000]);
    f.file("w/one/next.config.js", "");
    f.file("w/one/.next/x", "1");
    f.file("w/two/package.json", "");
    f.file("w/two/node_modules/x", "1");
    f.file("w/three/a/build/final.mp4", "1");
    f.file("w/three/b/build/final.mp4", "1");
    for name in ["one", "two", "three"] {
        f.repo(&format!("w/{name}"));
    }
    let mut app = scanning(f);
    app.update(found(f.generated())).unwrap();
    app.update([Update::Done(0)]).unwrap();
    app
}

fn code(app: &mut FreeApp, code: KeyCode) -> Event {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn press(app: &mut FreeApp, key: char) -> Event {
    code(app, KeyCode::Char(key))
}

fn buffer(app: &FreeApp) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(110, 30)).unwrap();
    terminal.draw(|f| draw_free(f, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn screen(app: &FreeApp) -> String {
    let buffer = buffer(app);
    let line = |y| {
        (0..110)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
            + "\n"
    };
    (0..30).map(line).collect()
}

fn at(text: &str, s: &str) -> usize {
    text.find(s).unwrap_or_else(|| panic!("{s} not in\n{text}"))
}

fn names(app: &FreeApp) -> Vec<(String, Action)> {
    let selected = app.selected().into_iter();
    let short = |(path, action): (std::path::PathBuf, Action)| {
        let path = path.to_string_lossy();
        (path.split_once("/w/").unwrap().1.to_string(), action)
    };
    selected.map(short).collect()
}

#[test]
fn one_list_by_risk_and_project() {
    let f = Fixture::new();
    let app = app(&f);
    assert!(app.selected().is_empty());
    let text = screen(&app);
    assert!(at(&text, "Free to rebuild") < at(&text, " one "));
    assert!(at(&text, " one ") < at(&text, "Costs something"));
    assert!(at(&text, "Costs something") < at(&text, " two "));
    assert!(at(&text, " two ") < at(&text, "You decide"));
    assert!(!text.contains("three"), "closed at first");
    assert!(text.contains("27.0 GB free"));
    assert!(text.contains(".next, node_modules"), "{text}");
}

#[test]
fn space_selects_a_project_and_right_opens_it() {
    let f = Fixture::new();
    let mut app = app(&f);
    press(&mut app, ' ');
    let both = [
        ("one/.next".to_string(), Action::Delete),
        ("one/node_modules".to_string(), Action::Delete),
    ];
    assert_eq!(names(&app), both);
    assert!(screen(&app).contains("27.0 GB free → up to 27.0 GB"));

    code(&mut app, KeyCode::Right);
    code(&mut app, KeyCode::Right); // into it, on the largest
    press(&mut app, ' ');
    assert_eq!(names(&app), both[..1]);
    assert!(screen(&app).contains("[-]"));

    code(&mut app, KeyCode::Left); // back to the project
    press(&mut app, ' ');
    assert_eq!(names(&app), both);
    press(&mut app, ' ');
    assert!(app.selected().is_empty());
}

#[test]
fn a_title_selects_its_whole_group() {
    let f = Fixture::new();
    let mut app = app(&f);
    code(&mut app, KeyCode::Home);
    press(&mut app, ' ');
    assert_eq!(app.selected().len(), 2);
    assert!(app.selected().iter().all(|(_, a)| *a == Action::Delete));
}

#[test]
fn undecided_items_are_chosen_one_by_one() {
    let f = Fixture::new();
    let mut app = app(&f);
    code(&mut app, KeyCode::End);
    press(&mut app, ' '); // the title only opens
    assert!(app.selected().is_empty());
    code(&mut app, KeyCode::Down);
    press(&mut app, ' '); // so does a project with several
    assert!(app.selected().is_empty());
    code(&mut app, KeyCode::Down);
    press(&mut app, ' ');
    assert_eq!(names(&app), [("three/a/build".into(), Action::Trash)]);
    assert!(screen(&app).contains("in the Trash"));
}

#[test]
fn a_switches_between_deleting_and_the_trash() {
    let f = Fixture::new();
    let mut app = app(&f);
    press(&mut app, ' ');
    press(&mut app, 'a');
    assert!(app.selected().iter().all(|(_, a)| *a == Action::Trash));
    press(&mut app, 'ฟ'); // the same key on a Thai keyboard
    assert!(app.selected().iter().all(|(_, a)| *a == Action::Delete));

    code(&mut app, KeyCode::End);
    press(&mut app, 'a');
    assert!(screen(&app).contains("only go to the Trash"));
}

#[test]
fn only_y_on_the_review_screen_confirms() {
    let f = Fixture::new();
    let mut app = app(&f);
    code(&mut app, KeyCode::Enter);
    assert_eq!(app.screen(), FreeScreen::List, "nothing selected");
    press(&mut app, ' ');
    assert!(matches!(press(&mut app, 'y'), Event::None));
    for _ in 0..2 {
        code(&mut app, KeyCode::Down);
    }
    press(&mut app, ' ');
    code(&mut app, KeyCode::Enter);
    assert_eq!(app.screen(), FreeScreen::Summary);
    let text = screen(&app);
    assert!(at(&text, "Delete 2 items permanently") < at(&text, "w/one/node_modules"));
    assert!(at(&text, "This cannot be undone") < at(&text, "Move 1 item to the Trash"));
    assert!(at(&text, "Move 1 item to the Trash") < at(&text, "w/two/node_modules"));
    assert!(matches!(code(&mut app, KeyCode::Enter), Event::None));
    assert!(matches!(press(&mut app, 'y'), Event::Execute(_)));
}

#[test]
fn rows_arrive_without_disturbing_the_user() {
    let f = Fixture::new();
    app(&f); // makes the files
    let mut rows = f.generated();
    rows.sort_by_key(|p| p.risk);
    let first = rows.split_off(rows.len() - 3); // `two` and `three`
    let mut app = scanning(&f);
    app.update([Update::Scanned(1234)]).unwrap();
    assert!(screen(&app).contains("1234 files"));

    app.update(found(first)).unwrap();
    press(&mut app, ' ');
    let selected = app.selected();
    assert!(selected[0].0.ends_with("w/two/node_modules"));
    code(&mut app, KeyCode::Enter);
    assert_eq!(
        app.screen(),
        FreeScreen::List,
        "not before the scan is done"
    );
    assert!(screen(&app).contains("Still scanning"));

    app.update(found(rows)).unwrap(); // sorts above the cursor
    app.update([Update::Done(0)]).unwrap();
    assert_eq!(app.selected(), selected);
    press(&mut app, ' ');
    assert!(
        app.selected().is_empty(),
        "the cursor is still on the same row"
    );

    let failed = app.update([Update::Failed("no".into())]);
    assert_eq!(failed, Err("no".to_string()));
}

#[test]
fn caches_of_running_apps_cannot_be_selected() {
    let f = Fixture::new();
    f.file("Library/Caches/com.spotify.client/a", "1");
    let running = ["com.spotify.client".to_string()].into();
    let env = Env { running, ..f.env() };
    let mut app = scanning(&f);
    app.update(found(f.free_rows(Caches { min_bytes: 1 }, &env)))
        .unwrap();
    app.update([Update::Done(0)]).unwrap();
    press(&mut app, ' ');
    code(&mut app, KeyCode::Home);
    press(&mut app, ' ');
    assert!(app.selected().is_empty());
    code(&mut app, KeyCode::Down);
    let text = screen(&app);
    assert!(text.contains("app is running"));
    assert!(text.contains("Quit it, then run kwad again"), "{text}");
}

#[test]
fn colors_follow_the_risk() {
    let f = Fixture::new();
    let app = app(&f);
    let (text, buffer) = (screen(&app), buffer(&app));
    let color = |title: &str| {
        let y = text.lines().position(|l| l.contains(title)).unwrap() as u16;
        buffer[(4, y)].fg
    };
    assert_eq!(color("Free to rebuild"), Color::Green);
    assert_eq!(color("Costs something"), Color::Yellow);
    assert_eq!(color("You decide"), Color::Magenta);
}

#[test]
fn help_has_the_rest() {
    let f = Fixture::new();
    let mut app = app(&f);
    press(&mut app, 'ฦ'); // `?` on a Thai keyboard
    assert_eq!(app.screen(), FreeScreen::Help);
    let text = screen(&app);
    assert!(text.contains("kwad tidy <PATH>") && text.contains("kwad undo"));
    code(&mut app, KeyCode::Esc);
    assert_eq!(app.screen(), FreeScreen::List);
}

#[test]
fn results_show_the_space_that_was_freed() {
    let f = Fixture::new();
    let mut app = app(&f);
    let path = f.home().join("w/one/node_modules");
    let outcome = Outcome::Deleted;
    app.show_results(vec![OpResult { path, outcome }], Some(31 * GB));
    let text = screen(&app);
    assert!(text.contains("1 of 1 item done"), "{text}");
    assert!(text.contains("Free space: 27.0 GB → 31.0 GB"));
    assert!(!text.contains("kwad undo before"), "nothing to undo");
}

#[test]
fn survives_tiny_terminals_and_hostile_names() {
    let f = Fixture::new();
    f.file("w/a\x1b[2Jb/build/x.mp4", "1");
    f.repo("w/a\x1b[2Jb");
    let mut app = app(&f);
    code(&mut app, KeyCode::End);
    code(&mut app, KeyCode::Right);
    assert!(!screen(&app).contains('\x1b'));
    for (width, height) in [(1, 1), (20, 5), (40, 8), (300, 100)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw_free(f, &app)).unwrap();
    }
}
