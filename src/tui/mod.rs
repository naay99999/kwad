//! The interactive screens.

mod app;
mod free;
mod free_view;
mod view;

use std::io;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers};

pub use app::{App, Event, Screen};
pub use free::{FreeApp, FreeScreen, Update};
pub use free_view::draw_free;
pub use view::draw;

use crate::exec::OpResult;
use crate::fsops;
use crate::plan::{ConfirmedPlan, UserConfirmation};
use crate::text;
use crate::undo::UndoPlan;

/// Restores the terminal even if `body` panics.
fn with_terminal<T>(body: impl FnOnce(&mut DefaultTerminal) -> io::Result<T>) -> io::Result<T> {
    let mut terminal = ratatui::try_init()?;
    let result = body(&mut terminal);
    ratatui::restore();
    result
}

/// The next key; resizing and other events only cause a redraw.
fn next_key() -> io::Result<Option<KeyEvent>> {
    Ok(match event::read()? {
        event::Event::Key(k) => Some(k),
        _ => None,
    })
}

pub fn run(
    mut app: App,
    mut execute: impl FnMut(ConfirmedPlan) -> io::Result<Vec<OpResult>>,
) -> io::Result<()> {
    with_terminal(|terminal| {
        loop {
            terminal.draw(|f| draw(f, &app))?;
            let Some(k) = next_key()? else { continue };
            match app.on_key(k) {
                Event::None => {}
                Event::Quit => return Ok(()),
                Event::Execute(plan) => {
                    terminal.draw(|f| view::draw_notice(f, text::WORKING))?;
                    app.show_results(execute(plan)?);
                }
            }
        }
    })
}

/// Opens at once and adds what the scan finds as it arrives. The inner error is
/// why the scan failed. Otherwise returns how many items could not be read.
pub fn run_free(
    mut app: FreeApp,
    updates: &Receiver<Update>,
    mut execute: impl FnMut(ConfirmedPlan) -> io::Result<Vec<OpResult>>,
) -> io::Result<Result<usize, String>> {
    /// Often enough to look alive while scanning.
    const REFRESH: Duration = Duration::from_millis(100);
    with_terminal(|terminal| {
        loop {
            if app.is_scanning()
                && let Err(why) = app.update(updates.try_iter())
            {
                return Ok(Err(why));
            }
            terminal.draw(|f| draw_free(f, &app))?;
            if app.is_scanning() && !event::poll(REFRESH)? {
                continue;
            }
            let Some(k) = next_key()? else { continue };
            match app.on_key(k) {
                Event::None => {}
                Event::Quit => return Ok(Ok(app.unreadable())),
                Event::Execute(plan) => {
                    terminal.draw(|f| view::draw_notice(f, text::WORKING))?;
                    let results = execute(plan)?;
                    app.show_results(results, fsops::free_space(app.root()));
                }
            }
        }
    })
}

/// Shows what would be undone and waits for the user to confirm or leave.
pub fn confirm_undo(plan: &UndoPlan, home: &Path) -> io::Result<Option<UserConfirmation>> {
    with_terminal(|terminal| {
        let mut scroll = 0;
        loop {
            terminal.draw(|f| scroll = view::draw_undo(f, plan, home, scroll))?;
            let Some(k) = next_key()? else { continue };
            if let Some(confirmation) = UserConfirmation::from_key(&k) {
                return Ok(Some(confirmation));
            }
            let code = app::from_thai_layout(k.code);
            let ctrl_c = k.modifiers == KeyModifiers::CONTROL && code == KeyCode::Char('c');
            if ctrl_c || matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
                return Ok(None);
            }
            scroll = app::scrolled(scroll, code);
        }
    })
}
