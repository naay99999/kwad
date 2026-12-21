//! The interactive screens.

mod app;
mod view;

use std::io;
use std::path::Path;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers};

pub use app::{App, Event, Screen};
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
                    if let Some(bytes) = fsops::free_space(app.root()) {
                        app.update_free_space(bytes);
                    }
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
