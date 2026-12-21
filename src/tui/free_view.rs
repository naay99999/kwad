//! Draws the screen for freeing space. Uses only the terminal's own 16 colors, so
//! that it fits every theme, and never says anything with color alone.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line as Row, Span};
use unicode_width::UnicodeWidthStr;

use super::free::{Check, FreeApp, FreeScreen, Line};
use super::view::{
    body_text, centered, draw_rule, fit, frame, pad, printable, results, right_side, say_hidden,
    summary, wrapped, yellow,
};
use crate::model::{Action, Risk};
use crate::text;

const DETAIL_LINES: u16 = 4;
const NAME_WIDTH: usize = 30;
const BIG: u64 = 1_000_000_000;

fn color(risk: Risk) -> Color {
    match risk {
        Risk::Free => Color::Green,
        Risk::Costly => Color::Yellow,
        Risk::Unsure => Color::Magenta,
    }
}

pub fn draw_free(f: &mut Frame, app: &FreeApp) {
    let place = text::home_path(&app.root, &app.home);
    let width = f.area().width as usize;
    let footer = |keys: &'static str| match app.message {
        Some(message) => Row::from(message).yellow().bold(),
        None => keys_line(keys),
    };
    let (lines, keys) = match app.screen {
        FreeScreen::List => return list(f, app, &place, footer(text::KEYS_FREE)),
        FreeScreen::Help => (help(width), text::KEYS_HELP),
        FreeScreen::Summary => {
            let plan = app.plan.as_ref();
            let lines = plan.map(|p| summary(p, &app.root, &app.home, width));
            (lines.unwrap_or_default(), text::KEYS_SUMMARY)
        }
        FreeScreen::Results => {
            let space = Some(app.space);
            let lines = results(&app.results, &app.root, &app.home, space, width);
            (lines, text::KEYS_RESULTS)
        }
    };
    let scroll = frame(f, &place, (lines, app.scroll.get()), footer(keys));
    app.scroll.set(scroll);
}

/// Keys stand out from what they do: `key action · key action`.
fn keys_line(keys: &'static str) -> Row<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, part) in keys.trim().split(" · ").enumerate() {
        if i > 0 {
            spans.push(" · ".dim());
        }
        let (key, action) = part.split_once(' ').unwrap_or((part, ""));
        spans.push(key.cyan().bold());
        spans.push(format!(" {action}").dim());
    }
    Row::from(spans)
}

fn list(f: &mut Frame, app: &FreeApp, place: &str, footer: Row) {
    let details = details(app, f.area().width as usize);
    let height = (details.len() as u16).max(DETAIL_LINES);
    let height = height.min(f.area().height.saturating_sub(6) / 2);
    let parts = [
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(height),
        Constraint::Length(1),
    ];
    let [title, status, body, rule, below, bottom] = Layout::vertical(parts).areas(f.area());

    let space = space(app);
    let room = (title.width as usize).saturating_sub(space.width() + 8);
    let name = Row::from(vec![" kwad  ".cyan().bold(), fit(place, room).into()]);
    f.render_widget(printable(name), title);
    let right = right_side(title, &" ".repeat(space.width()));
    f.render_widget(space, right);
    if let Some(files) = app.scanning {
        f.render_widget(Row::from(text::scanning_files(files)).cyan(), status);
    } else {
        draw_rule(f, status);
    }

    let lines = app.lines();
    if lines.is_empty() {
        if app.scanning.is_none() {
            f.render_widget(Row::from(text::NOTHING_TO_CLEAR), body);
        }
    } else {
        let current = lines.iter().position(|l| Some(l) == app.cursor.as_ref());
        let width = body.width as usize;
        let mut rows = Vec::new();
        let mut at = 0;
        for (i, line) in lines.iter().enumerate() {
            if i > 0 && matches!(line, Line::Section(_)) {
                rows.push(Row::default());
            }
            if Some(i) == current {
                at = rows.len();
            }
            rows.push(row(app, line, Some(i) == current, width));
        }
        let scroll = centered(at, body, rows.len());
        let hidden = rows.len().saturating_sub(scroll + body.height as usize);
        body_text(f, body, rows, scroll);
        draw_rule(f, rule);
        say_hidden(f, rule, hidden);
    }
    if lines.is_empty() {
        draw_rule(f, rule);
    }
    body_text(f, below, details, 0);
    f.render_widget(printable(footer), bottom);
}

/// Free space now, and after deleting what is selected.
fn space(app: &FreeApp) -> Row<'static> {
    let mut spans = vec![Span::raw(text::free_space(app.space.1))];
    let deleted = app.selected_bytes(&Action::Delete);
    let trashed = app.selected_bytes(&Action::Trash);
    if deleted > 0 {
        let after = text::up_to(app.space.1 + deleted);
        spans.push(format!(" → {after}").green().bold());
    }
    if trashed > 0 {
        spans.push(text::after_trash(trashed).yellow());
    }
    spans.push(Span::raw(" "));
    Row::from(spans)
}

fn row(app: &FreeApp, line: &Line, is_current: bool, width: usize) -> Row<'static> {
    let items = app.items(line);
    let first = &app.rows[items[0]];
    let color = color(first.risk.unwrap_or(Risk::Unsure));
    let bytes = app.bytes(&items);
    let size = format!("{:>8} ", text::human_size(bytes));
    let marker = if is_current { "▸" } else { " " };
    let arrow = match (app.can_open(line), app.is_open(line)) {
        (false, _) => " ",
        (true, true) => "▾",
        (true, false) => "▸",
    };
    let check = app.check(&items);
    let selected = matches!(check, Check::Some | Check::All);
    let mut spans: Vec<Span> = match line {
        Line::Section(risk) => {
            let title = format!("{marker}{arrow} {}", text::risk_title(*risk));
            let note = format!("  {}", text::risk_note(*risk));
            vec![title.fg(color).bold(), note.dim()]
        }
        Line::Group(..) | Line::Item(_) => {
            let check = match check {
                Check::None => "[ ]",
                Check::Some => "[-]",
                Check::All => "[x]",
                Check::Blocked => " · ",
            };
            let (indent, name, kind) = match line {
                Line::Group(_, key) => {
                    let groups = app.groups(first.risk.unwrap_or(Risk::Unsure));
                    let group = groups.into_iter().find(|g| g.key == *key);
                    let name = group.map(|g| g.name).unwrap_or_default();
                    ("  ", name, app.kinds(&items))
                }
                _ => {
                    let inside = first.project.as_deref().unwrap_or(&app.root);
                    ("      ", first.kind.clone(), {
                        let path = first.path.strip_prefix(inside).unwrap_or(&first.path);
                        path.to_string_lossy().into_owned()
                    })
                }
            };
            let name_width = (NAME_WIDTH + 2 - indent.width()).min(width / 3);
            let name = pad(&fit(&text::safe(&name), name_width), name_width);
            let name = if selected {
                name.fg(color).bold()
            } else {
                name.into()
            };
            let check = if selected {
                check.fg(color).bold()
            } else {
                check.dim()
            };
            vec![
                format!("{marker}{indent}").into(),
                check,
                format!(" {arrow} ").dim(),
                name,
                format!("  {}", text::safe(&kind)).dim(),
            ]
        }
    };
    let note = note(app, line, &items);
    let used: usize = spans.iter().map(Span::width).sum();
    let room = width.saturating_sub(size.width() + note.width() + 1);
    if used > room {
        // Only the last part, which is the least important, gives way.
        let last = spans.pop().unwrap_or_default();
        let left = room.saturating_sub(used - last.width());
        spans.push(Span::styled(fit(&last.content, left), last.style));
    }
    let used: usize = spans.iter().map(Span::width).sum();
    spans.push(" ".repeat(room.saturating_sub(used) + 1).into());
    // Yellow is for what gets in the way, so that it keeps standing out.
    spans.push(if note == text::NOTE_RECENT {
        note.dim()
    } else {
        note.yellow()
    });
    spans.push(match line {
        Line::Section(_) => size.fg(color).bold(),
        _ if bytes >= BIG => size.bold(),
        _ => size.dim(),
    });
    if is_current {
        // One look for the whole line, or the colors fight with the highlight.
        let plain = spans.into_iter().map(|s| Span::raw(s.content));
        return Row::from(plain.collect::<Vec<_>>()).bold().reversed();
    }
    Row::from(spans)
}

/// A few words about what to watch out for.
fn note(app: &FreeApp, line: &Line, items: &[usize]) -> &'static str {
    let rows = || items.iter().map(|i| &app.rows[*i]);
    if matches!(line, Line::Section(_)) {
        ""
    } else if rows().all(|p| p.allowed.is_empty()) {
        text::NOTE_RUNNING
    } else if items.iter().any(|i| app.uses_trash_instead(*i)) {
        text::NOTE_TRASH
    } else if rows().any(|p| p.warnings.iter().any(|w| text::is_recent(w))) {
        text::NOTE_RECENT
    } else {
        ""
    }
}

fn details(app: &FreeApp, width: usize) -> Vec<Row<'static>> {
    let mut lines = Vec::new();
    let Some(line) = &app.cursor else {
        return lines;
    };
    let items = app.items(line);
    let bold = Style::new().bold();
    if let Line::Section(risk) = line {
        wrapped(
            &mut lines,
            text::risk_title(*risk),
            1,
            width,
            bold.fg(color(*risk)),
        );
        wrapped(&mut lines, text::risk_help(*risk), 1, width, Style::new());
        return lines;
    }
    if let (Line::Group(_, key), true) = (line, items.len() > 1) {
        wrapped(&mut lines, &text::home_path(key, &app.home), 1, width, bold);
        wrapped(
            &mut lines,
            &text::open_to_see(items.len()),
            1,
            width,
            Style::new(),
        );
        return lines;
    }
    let p = &app.rows[items[0]];
    wrapped(
        &mut lines,
        &text::home_path(&p.path, &app.home),
        1,
        width,
        bold,
    );
    // Warnings first, in case there is no room for everything.
    for warning in &p.warnings {
        wrapped(&mut lines, &text::warning(warning), 1, width, yellow());
    }
    for reason in &p.reasons {
        wrapped(&mut lines, &text::safe(reason), 1, width, Style::new());
    }
    lines
}

fn help(width: usize) -> Vec<Row<'static>> {
    let mut lines = Vec::new();
    for risk in Risk::ALL {
        let title = Style::new().bold().fg(color(risk));
        wrapped(&mut lines, text::risk_title(risk), 1, width, title);
        wrapped(&mut lines, text::risk_help(risk), 3, width, Style::new());
    }
    lines.push(Row::default());
    for (key, action) in text::HELP_KEYS {
        lines.push(Row::from(vec![
            format!("   {key:<18}").cyan().bold(),
            (*action).into(),
        ]));
    }
    lines
}
