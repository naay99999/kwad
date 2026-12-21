mod common;

use common::Fixture;
use kwad::detect::duplicates::Duplicates;
use kwad::detect::large_media::LargeMedia;
use kwad::detect::sensitive::Sensitive;
use kwad::detect::{self, Ctx, Detector};
use kwad::exec::{OpResult, Outcome};
use kwad::model::{Action, ActionKind, Risk};
use kwad::tui::{App, Event, Screen, draw};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::UnicodeWidthStr;

fn app(f: &Fixture) -> App {
    let detectors: Vec<Box<dyn Detector>> = vec![
        Box::new(Sensitive),
        Box::new(Duplicates),
        Box::new(LargeMedia { min_bytes: 10 }),
    ];
    let (scan, env) = (f.scan(), f.env());
    let ctx = Ctx {
        scan: &scan,
        env: &env,
    };
    let titles = detectors.iter().map(|d| (d.id(), d.title())).collect();
    let mut proposals = detect::run(&detectors, &ctx);
    // Stands in for a detector without suggestions among those that organise.
    for p in proposals.iter_mut().filter(|p| p.risk.is_some()) {
        p.risk = None;
        p.allowed = vec![ActionKind::Trash, ActionKind::Move, ActionKind::Rename];
    }
    App::new(f.root(), f.home().to_path_buf(), proposals, titles)
}

/// Like `app`, but with the cursor already among the files.
fn app_in_files(f: &Fixture) -> App {
    let mut app = app(f);
    code(&mut app, KeyCode::Right);
    app
}

fn code(app: &mut App, code: KeyCode) -> Event {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// Presses keys; `\n` is Enter.
fn press(app: &mut App, keys: &str) -> Event {
    let mut last = Event::None;
    for c in keys.chars() {
        last = code(
            app,
            match c {
                '\n' => KeyCode::Enter,
                c => KeyCode::Char(c),
            },
        );
    }
    last
}

fn screen_text(app: &App) -> String {
    screen_text_sized(app, 30)
}

fn screen_text_sized(app: &App, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(100, height)).unwrap();
    terminal.draw(|f| draw(f, app)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..height {
        let mut x = 0;
        while x < 100 {
            let symbol = buffer[(x, y)].symbol();
            out.push_str(symbol);
            x += symbol.width().max(1) as u16;
        }
        out.push('\n');
    }
    out
}

/// Rows: `a.txt` (kept), `a (1).txt` (suggested for the trash).
fn copies(f: &Fixture) -> App {
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    app_in_files(f)
}

#[test]
fn starts_with_nothing_selected() {
    let f = Fixture::new();
    let app = copies(&f);
    assert!(app.selected().is_empty());
    let text = screen_text(&app);
    assert!(text.contains("a (1).txt") && text.contains("[ ]"));
    assert!(!text.contains("[x]"));
}

#[test]
fn space_selects_suggestion() {
    let f = Fixture::new();
    let mut app = copies(&f);
    code(&mut app, KeyCode::Down);
    press(&mut app, " ");
    assert_eq!(app.selected(), [(1, Action::Trash)]);
    assert!(screen_text(&app).contains("[x]"));
    press(&mut app, " ");
    assert!(app.selected().is_empty());
}

#[test]
fn space_without_suggestion_opens_edit() {
    let f = Fixture::new();
    f.file("Downloads/big.mp4", [0; 20]);
    let mut app = app_in_files(&f);
    press(&mut app, " ");
    assert_eq!(app.screen(), Screen::Edit);
    assert!(app.selected().is_empty());
}

#[test]
fn g_selects_group_but_never_every_copy() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "g");
    assert_eq!(app.selected(), [(1, Action::Trash)]);
    press(&mut app, "g");
    assert!(app.selected().is_empty());
}

#[test]
fn cannot_select_last_copy_for_trash() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "g");
    press(&mut app, "a\n"); // the kept file: first action is trash
    assert_eq!(app.selected(), [(1, Action::Trash)]);
    assert!(screen_text(&app).contains("At least one copy has to stay"));
}

#[test]
fn kept_copy_can_be_swapped() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "a\n");
    assert_eq!(app.selected(), [(0, Action::Trash)]);
    code(&mut app, KeyCode::Down);
    press(&mut app, " ");
    assert_eq!(app.selected(), [(0, Action::Trash)], "now the last copy");
}

#[test]
fn edit_shows_only_allowed_actions() {
    let f = Fixture::new();
    f.file("Downloads/recovery-codes.txt", "1");
    let mut app = app_in_files(&f);
    press(&mut app, "a");
    let text = screen_text(&app);
    assert!(text.contains("Move") && text.contains("Rename"), "{text}");
    assert!(!text.contains("Trash"), "{text}");
}

#[test]
fn edit_custom_destination() {
    let f = Fixture::new();
    f.file("Downloads/recovery-codes.txt", "1");
    let mut app = app_in_files(&f);
    press(&mut app, "a\n");
    app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    press(&mut app, "~/Documents/งาน ฟๆ\n"); // Thai letters stay letters here
    let to_dir = f.home().join("Documents/งาน ฟๆ");
    assert_eq!(app.selected(), [(0, Action::Move { to_dir })]);
    assert_eq!(app.screen(), Screen::List);
}

#[test]
fn edit_rename_starts_from_current_name() {
    let f = Fixture::new();
    f.file("Downloads/recovery-codes.txt", "1");
    let mut app = app_in_files(&f);
    press(&mut app, "a");
    code(&mut app, KeyCode::Down);
    press(&mut app, "\n");
    code(&mut app, KeyCode::Backspace);
    press(&mut app, "T\n");
    let new_name = "recovery-codes.txT".into();
    assert_eq!(app.selected(), [(0, Action::Rename { new_name })]);
}

#[test]
fn escape_leaves_edit_without_changes() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "a");
    code(&mut app, KeyCode::Esc);
    assert_eq!(app.screen(), Screen::List);
    assert!(app.selected().is_empty());
}

#[test]
fn thai_layout_keys_work() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "ฟ");
    assert_eq!(app.screen(), Screen::Edit);
    code(&mut app, KeyCode::Esc);
    press(&mut app, "เ");
    assert_eq!(app.selected().len(), 1);
    press(&mut app, "\n");
    assert!(matches!(press(&mut app, "ั"), Event::Execute(_)));
    assert!(matches!(press(&mut copies(&f), "ๆ"), Event::Quit));
}

#[test]
fn y_confirms_summary() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "g\n");
    assert_eq!(app.screen(), Screen::Summary);
    assert!(matches!(press(&mut app, "y"), Event::Execute(_)));
}

#[test]
fn enter_enter_does_not_execute() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "g");
    assert!(matches!(press(&mut app, "\n\n\n"), Event::None));
    assert_eq!(app.screen(), Screen::Summary);
}

#[test]
fn enter_with_nothing_selected_stays() {
    let f = Fixture::new();
    let mut app = copies(&f);
    press(&mut app, "\n");
    assert_eq!(app.screen(), Screen::List);
}

#[test]
fn y_outside_summary_does_nothing() {
    let f = Fixture::new();
    let mut app = copies(&f);
    assert!(matches!(press(&mut app, "gy"), Event::None));
    assert!(matches!(press(&mut app, "ay"), Event::None));
}

#[test]
fn ctrl_c_quits_everywhere() {
    let f = Fixture::new();
    for keys in ["", "a", "g\n"] {
        let mut app = copies(&f);
        press(&mut app, keys);
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(matches!(app.on_key(ctrl_c), Event::Quit));
    }
}

#[test]
fn summary_lists_every_change() {
    let f = Fixture::new();
    f.file("Downloads/backup/app.env", "1");
    f.file("Downloads/recovery-codes.txt", "1");
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    let mut app = app(&f);
    press(&mut app, " "); // duplicates
    code(&mut app, KeyCode::Down);
    press(&mut app, " "); // the loose recovery codes
    code(&mut app, KeyCode::Down);
    code(&mut app, KeyCode::Right);
    press(&mut app, "a\n\n\n"); // app.env: accept the default folder, then review
    let text = screen_text(&app);
    for expected in [
        "a (1).txt",
        "recovery-codes.txt",
        "_Sensitive/app.env",
        "New folders",
        "leaves that folder incomplete",
        "after you empty the Trash",
    ] {
        assert!(text.contains(expected), "{expected} not in\n{text}");
    }
}

#[test]
fn summary_with_issue_blocks_y() {
    let f = Fixture::new();
    f.file("Downloads/recovery-codes.txt", "1");
    f.file("Downloads/_Sensitive/recovery-codes.txt", "2");
    let mut app = app_in_files(&f);
    press(&mut app, " \n");
    assert!(matches!(press(&mut app, "y"), Event::None));
    assert_eq!(app.screen(), Screen::Summary);
    let text = screen_text(&app);
    assert!(text.contains("_Sensitive/recovery-codes.txt"), "{text}");
    assert!(text.contains("already exists"), "{text}");
    code(&mut app, KeyCode::Esc);
    assert_eq!(app.selected().len(), 1, "choices survive going back");
}

#[test]
fn results_show_each_outcome() {
    let f = Fixture::new();
    let mut app = copies(&f);
    let result = |name: &str, outcome| OpResult {
        path: f.root().join(name),
        outcome,
    };
    let to = f.home().join(".Trash/one");
    app.show_results(vec![
        result("one", Outcome::Done { to }),
        result("two", Outcome::Skipped("because".into())),
        result("three", Outcome::Failed("broken".into())),
    ]);
    let text = screen_text(&app);
    for expected in ["one", "two", "because", "three", "broken"] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(matches!(press(&mut app, "q"), Event::Quit));
}

#[test]
fn empty_list_message() {
    let f = Fixture::new();
    let mut app = app_in_files(&f);
    assert!(screen_text(&app).contains("Nothing to clean up"));
    press(&mut app, " ag\n"); // must not panic
    assert!(matches!(press(&mut app, "q"), Event::Quit));
}

#[test]
fn cursor_stays_visible_in_long_lists() {
    let f = Fixture::new();
    for i in 0..60 {
        f.file(&format!("Downloads/password-{i:02}.txt"), format!("{i}"));
    }
    let mut app = app_in_files(&f);
    for _ in 0..40 {
        code(&mut app, KeyCode::Down);
    }
    assert!(screen_text(&app).contains("password-40.txt"));
    code(&mut app, KeyCode::End);
    assert!(screen_text(&app).contains("password-59.txt"));
}

#[test]
fn hostile_names_are_escaped() {
    let f = Fixture::new();
    f.file("Downloads/password\x1b[2J.txt", "1");
    let mut app = app_in_files(&f);
    assert!(!screen_text(&app).contains('\x1b'));
    press(&mut app, " \n");
    assert!(!screen_text(&app).contains('\x1b'));
}

#[test]
fn cursor_stays_visible_in_short_terminals() {
    let f = Fixture::new();
    for i in 0..20 {
        f.file(&format!("Downloads/password-{i:02}.txt"), format!("{i}"));
    }
    let mut app = app_in_files(&f);
    for _ in 0..10 {
        code(&mut app, KeyCode::Down);
    }
    assert!(screen_text_sized(&app, 8).contains("password-10.txt"));
}

#[test]
fn scrolling_past_the_end_does_not_pile_up() {
    let f = Fixture::new();
    for i in 0..60 {
        f.file(&format!("Downloads/password-{i:02}.txt"), format!("{i}"));
    }
    let mut app = app_in_files(&f);
    press(&mut app, "g\n");
    let first = screen_text(&app);
    for _ in 0..500 {
        code(&mut app, KeyCode::PageDown);
        screen_text(&app);
    }
    for _ in 0..20 {
        code(&mut app, KeyCode::PageUp);
    }
    assert_eq!(screen_text(&app), first);
}

/// Terminals disagree on how wide a consonant with `ำ` is, which leaves stray
/// marks behind when the screen changes.
#[test]
fn thai_text_uses_one_column_per_cell() {
    let f = Fixture::new();
    f.file("Downloads/password น้ำที่ทำ.txt", "1");
    let mut app = app_in_files(&f);
    for keys in ["", "a", "\n"] {
        press(&mut app, keys);
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        for cell in terminal.backend().buffer().content() {
            assert_eq!(cell.symbol().width(), 1, "{:?}", cell.symbol());
        }
    }
    assert!(screen_text(&app).contains("น\u{e4d}\u{e49}าที่ทํา"));
}

#[test]
fn summary_shows_warnings_first_and_says_when_there_is_more() {
    let f = Fixture::new();
    f.file("Downloads/backup/app.env", "1");
    for i in 0..40 {
        f.file(&format!("Downloads/password-{i:02}.txt"), format!("{i}"));
    }
    let mut app = app_in_files(&f);
    press(&mut app, "g");
    code(&mut app, KeyCode::Left);
    code(&mut app, KeyCode::Down);
    code(&mut app, KeyCode::Right);
    press(&mut app, "a\n\n\n");
    assert_eq!(app.screen(), Screen::Summary);
    let text = screen_text_sized(&app, 24);
    assert!(text.contains("leaves that folder incomplete"), "{text}");
    assert!(text.contains(" more lines"), "{text}");
    code(&mut app, KeyCode::End);
    assert!(!screen_text_sized(&app, 24).contains(" more lines"));
}

/// Three groups: duplicates, a loose secret, and a secret inside a backup.
fn mixed(f: &Fixture) -> App {
    f.file("Downloads/backup/app.env", "1");
    f.file("Downloads/recovery-codes.txt", "1234");
    f.file("Downloads/a.txt", "same");
    f.file("Downloads/a (1).txt", "same");
    app(f)
}

#[test]
fn groups_are_listed_with_what_can_go_first() {
    let f = Fixture::new();
    let text = screen_text(&mixed(&f));
    let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s} not in\n{text}"));
    assert!(at("Duplicates") < at("Sensitive"));
    assert!(at("Sensitive") < at("Needs a look"));
}

#[test]
fn only_the_current_group_shows_its_files() {
    let f = Fixture::new();
    let mut app = mixed(&f);
    let text = screen_text(&app);
    assert!(text.contains("a (1).txt") && !text.contains("recovery-codes.txt"));
    code(&mut app, KeyCode::Down);
    let text = screen_text(&app);
    assert!(text.contains("recovery-codes.txt") && !text.contains("a (1).txt"));
    assert!(!text.contains("app.env"), "{text}");
    code(&mut app, KeyCode::Down);
    assert!(screen_text(&app).contains("backup/app.env"));
}

#[test]
fn large_media_keeps_its_own_group() {
    let f = Fixture::new();
    f.file("Downloads/big.mp4", [0; 20]);
    let text = screen_text(&mixed(&f));
    assert!(text.contains("Large media"), "{text}");
}

#[test]
fn moving_among_files_stays_inside_the_group() {
    let f = Fixture::new();
    let mut app = mixed(&f);
    code(&mut app, KeyCode::Right);
    for _ in 0..5 {
        code(&mut app, KeyCode::Down);
    }
    press(&mut app, " ");
    assert_eq!(app.selected(), [(1, Action::Trash)]);
    code(&mut app, KeyCode::Left);
    code(&mut app, KeyCode::Down);
    assert!(screen_text(&app).contains("recovery-codes.txt"));
}

#[test]
fn space_on_a_group_selects_it_and_choices_add_up() {
    let f = Fixture::new();
    let mut app = mixed(&f);
    press(&mut app, " ");
    assert_eq!(app.selected(), [(1, Action::Trash)]);
    code(&mut app, KeyCode::Down);
    press(&mut app, " ");
    assert_eq!(app.selected().len(), 2);
    press(&mut app, " ");
    assert_eq!(app.selected().len(), 1, "a second press clears the group");
}

#[test]
fn group_without_suggestions_says_to_choose_per_file() {
    let f = Fixture::new();
    let mut app = mixed(&f);
    code(&mut app, KeyCode::End);
    press(&mut app, " ");
    assert!(app.selected().is_empty());
    assert!(screen_text(&app).contains("No suggested action here"));
}

#[test]
fn reasons_show_only_for_the_current_file() {
    let f = Fixture::new();
    let mut app = copies(&f);
    let text = screen_text(&app);
    assert!(text.contains("1 other identical copy"), "{text}");
    assert!(!text.contains("Identical to a.txt"), "{text}");
    code(&mut app, KeyCode::Down);
    let text = screen_text(&app);
    assert!(text.contains("Identical to a.txt"), "{text}");
    assert!(!text.contains("1 other identical copy"), "{text}");
}

#[test]
fn any_terminal_size_can_be_drawn() {
    let f = Fixture::new();
    for keys in ["", "a", "g\n"] {
        let mut app = mixed(&f);
        code(&mut app, KeyCode::Right);
        press(&mut app, keys);
        for (width, height) in [(1, 1), (5, 3), (20, 6), (40, 9), (300, 80)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|f| draw(f, &app)).unwrap();
        }
    }
}

/// One generated folder per risk, in repositories with different evidence.
fn free_app(f: &Fixture) -> App {
    f.file("w/a/bun.lock", "");
    f.file("w/a/package.json", "");
    f.file("w/a/node_modules/x", "1");
    f.repo("w/a");
    f.file("w/b/package.json", "");
    f.file("w/b/node_modules/x", "1");
    f.repo("w/b");
    f.file("w/c/build/final.mp4", "1");
    f.repo("w/c");
    let titles = Risk::ALL.map(|r| (r.id(), kwad::text::risk_title(r)));
    let mut rows = f.generated();
    rows.sort_by_key(|p| p.risk);
    let home = f.home().to_path_buf();
    App::new(home.clone(), home, rows, titles.to_vec()).with_free_space(27_000_000_000)
}

#[test]
fn freeing_space_groups_by_risk() {
    let f = Fixture::new();
    let app = free_app(&f);
    assert!(app.selected().is_empty());
    let text = screen_text(&app);
    let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s} not in {text}"));
    assert!(at("Free to rebuild") < at("Costs something"));
    assert!(at("Costs something") < at("You decide"));
    assert!(text.contains("27.0 GB free"));
    assert!(text.contains("kwad tidy <PATH> · kwad undo"), "{text}");

    let f = Fixture::new();
    assert!(!screen_text(&copies(&f)).contains("kwad tidy"));
}

#[test]
fn summary_puts_permanent_deletion_first() {
    let f = Fixture::new();
    let mut app = free_app(&f);
    press(&mut app, " ");
    code(&mut app, KeyCode::Down);
    press(&mut app, " \n");
    let text = screen_text(&app);
    let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s} not in {text}"));
    assert!(at("Delete 1 item permanently") < at("w/a/node_modules"));
    assert!(at("This cannot be undone") < at("Move 1 item to the Trash"));
    assert!(at("Move 1 item to the Trash") < at("w/b/node_modules"));
    assert!(
        matches!(press(&mut app, "\n"), Event::None),
        "Enter does not confirm"
    );
    assert!(matches!(press(&mut app, "y"), Event::Execute(_)));
}

#[test]
fn free_rows_can_go_to_the_trash_instead() {
    let f = Fixture::new();
    let mut app = free_app(&f);
    code(&mut app, KeyCode::Right);
    press(&mut app, "a");
    code(&mut app, KeyCode::Down);
    press(&mut app, "\n");
    assert_eq!(app.selected(), [(0, Action::Trash)]);
}

#[test]
fn undecided_rows_only_offer_the_trash() {
    let f = Fixture::new();
    let mut app = free_app(&f);
    code(&mut app, KeyCode::End);
    press(&mut app, " ");
    assert!(app.selected().is_empty(), "no selecting them all at once");
    code(&mut app, KeyCode::Right);
    press(&mut app, " ");
    assert_eq!(app.screen(), Screen::Edit);
    assert!(!screen_text(&app).contains("Delete"));
    press(&mut app, "\n");
    assert_eq!(app.selected(), [(2, Action::Trash)]);
}

#[test]
fn caches_of_running_apps_cannot_be_selected() {
    let f = Fixture::new();
    f.file("Library/Caches/com.spotify.client/a", "1");
    let env = detect::Env {
        running: ["com.spotify.client".to_string()].into(),
        ..f.env()
    };
    let rows = f.free_rows(detect::caches::Caches { min_bytes: 1 }, &env);
    let titles = vec![("costly", "Costs something")];
    let home = f.home().to_path_buf();
    let mut app = App::new(home.clone(), home, rows, titles);
    code(&mut app, KeyCode::Right);
    for key in [" ", "a", "g"] {
        press(&mut app, key);
        assert_eq!(app.screen(), Screen::List);
        assert!(app.selected().is_empty());
    }
    assert!(screen_text(&app).contains("Quit it, then run kwad again"));
}

#[test]
fn results_show_the_space_that_was_freed() {
    let f = Fixture::new();
    let mut app = free_app(&f);
    app.show_results(vec![OpResult {
        path: f.home().join("w/a/node_modules"),
        outcome: Outcome::Deleted,
    }]);
    app.update_free_space(31_000_000_000);
    let text = screen_text(&app);
    assert!(text.contains("1 of 1 item done"), "{text}");
    assert!(text.contains("Free space: 27.0 GB → 31.0 GB"));
    assert!(!text.contains("kwad undo before"), "nothing to undo");
}
