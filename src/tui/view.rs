//! Draws the app. Every path and reason goes through `text::safe` first.

use std::path::Path;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::app::{App, Edit, Pane, Screen};
use crate::exec::{OpResult, Outcome};
use crate::model::{Action, ActionKind};
use crate::plan::DraftPlan;
use crate::text;
use crate::undo::{UndoPlan, UndoStatus};

const INDENT: usize = 6;
/// Room for a path and the usual number of reasons.
const DETAIL_LINES: u16 = 4;

pub fn draw(f: &mut Frame, app: &App) {
    let place = text::home_path(&app.root, &app.home);
    let width = f.area().width as usize;
    let footer = |keys: &'static str| match app.message {
        Some(message) => Line::from(message).yellow(),
        None => Line::from(keys).dim(),
    };
    match app.screen {
        Screen::List => {
            let keys = match app.pane {
                _ if app.groups.is_empty() => text::KEYS_EMPTY,
                Pane::Groups => text::KEYS_GROUPS,
                Pane::Files => text::KEYS_FILES,
            };
            list(f, app, &place, footer(keys));
        }
        Screen::Edit => {
            let keys = match app.edit {
                Edit::Menu { .. } => text::KEYS_MENU,
                Edit::Input { .. } => text::KEYS_INPUT,
            };
            frame(f, &place, (edit(app, width), 0), footer(keys));
        }
        Screen::Summary => {
            let plan = app.plan.as_ref();
            let ready = plan.is_some_and(|p| p.issues().is_empty());
            let lines = plan
                .map(|p| summary(p, &app.root, &app.home, width))
                .unwrap_or_default();
            let keys = if ready {
                text::KEYS_SUMMARY
            } else {
                text::KEYS_BLOCKED
            };
            let scroll = frame(f, &place, (lines, app.scroll.get()), footer(keys));
            app.scroll.set(scroll);
        }
        Screen::Results => {
            let body = (
                results(&app.results, &app.root, &app.home, None, width),
                app.scroll.get(),
            );
            let scroll = frame(f, &place, body, footer(text::KEYS_RESULTS));
            app.scroll.set(scroll);
        }
    }
}

/// Returns `scroll`, limited to the length of the text.
pub(super) fn draw_undo(f: &mut Frame, plan: &UndoPlan, home: &Path, scroll: usize) -> usize {
    let width = f.area().width as usize;
    let mut lines = vec![Line::from(text::undo_heading(plan.started_ms())).bold()];
    for item in plan.items() {
        let path = text::short_path(&item.original, plan.root(), home);
        match &item.status {
            UndoStatus::Ready { .. } => wrapped(&mut lines, &path, 2, width, Style::new()),
            UndoStatus::Blocked { why, .. } => {
                wrapped(&mut lines, &path, 2, width, Style::new().dim());
                wrapped(&mut lines, &text::warning(why), INDENT, width, yellow());
            }
        }
    }
    if plan.deleted() > 0 {
        lines.push(Line::default());
        let lost = text::deleted_for_good(plan.deleted());
        wrapped(&mut lines, &text::warning(&lost), 0, width, yellow());
    }
    let place = text::home_path(plan.root(), home);
    let footer = Line::from(text::KEYS_UNDO).dim();
    frame(f, &place, (lines, scroll), footer)
}

pub(super) fn draw_notice(f: &mut Frame, notice: &str) {
    f.render_widget(printable(Line::from(notice)), f.area());
}

/// Title bar, scrolled body and footer. Returns how far it really scrolled.
pub(super) fn frame(
    f: &mut Frame,
    place: &str,
    (lines, scroll): (Vec<Line>, usize),
    footer: Line,
) -> usize {
    let (body, rule) = chrome(f, place, "", footer);
    let scroll = scroll.min(lines.len().saturating_sub(body.height as usize));
    let hidden = lines.len().saturating_sub(scroll + body.height as usize);
    body_text(f, body, lines, scroll);
    say_hidden(f, rule, hidden);
    scroll
}

/// Draws everything around the body. Returns the body and the rule below it.
fn chrome(f: &mut Frame, place: &str, right: &str, footer: Line) -> (Rect, Rect) {
    let bars = [
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ];
    let [title, rule, body, rule2, bottom] = Layout::vertical(bars).areas(f.area());
    let place_width = (title.width as usize).saturating_sub(right.width() + 8);
    let place = fit(place, place_width);
    let title_line = Line::from(vec![" kwad  ".bold(), place.into()]);
    f.render_widget(printable(title_line), title);
    f.render_widget(
        Line::from(format!("{right} ")).right_aligned(),
        right_side(title, right),
    );
    for area in [rule, rule2] {
        draw_rule(f, area);
    }
    f.render_widget(printable(footer), bottom);
    (body, rule2)
}

pub(super) fn draw_rule(f: &mut Frame, area: Rect) {
    f.render_widget(Line::from("─".repeat(area.width as usize)).dim(), area);
}

pub(super) fn body_text(f: &mut Frame, area: Rect, lines: Vec<Line>, scroll: usize) {
    let visible = lines.into_iter().skip(scroll).take(area.height as usize);
    let visible: Vec<Line> = visible.map(printable).collect();
    f.render_widget(Paragraph::new(visible), area);
}

pub(super) fn say_hidden(f: &mut Frame, rule: Rect, hidden: usize) {
    if hidden > 0 {
        let more = text::more_lines(hidden);
        let area = right_side(rule, &more);
        f.render_widget(Line::from(more).yellow(), area);
    }
}

pub(super) fn right_side(area: Rect, right: &str) -> Rect {
    let width = (right.width() as u16 + 1).min(area.width);
    Rect {
        x: area.right() - width,
        width,
        ..area
    }
}

pub(super) fn yellow() -> Style {
    Style::new().fg(Color::Yellow)
}

fn selection(app: &App) -> String {
    let rows = app.proposals.iter().zip(&app.chosen);
    let sizes: Vec<u64> = rows.filter(|(_, c)| **c).map(|(p, _)| p.size).collect();
    text::selection(sizes.len(), sizes.iter().sum())
}

/// Groups on the left, the current group's files on the right, and details of
/// whatever the cursor is on below both.
fn list(f: &mut Frame, app: &App, place: &str, footer: Line) {
    let (body, _) = chrome(f, place, &selection(app), footer);
    if app.groups.is_empty() {
        f.render_widget(Line::from(text::NOTHING_TO_CLEAR), body);
        return;
    }
    let widest = app.groups.iter().map(|g| g.title.width()).max();
    let left = (widest.unwrap_or(0) + 12).min(body.width as usize / 2) as u16;

    // A steady height, so that the lists do not jump while the cursor moves.
    let details = details(app, body.width as usize);
    let most = body.height.saturating_sub(1) / 2;
    let height = (details.len() as u16).max(DETAIL_LINES).min(most);
    let parts = [
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(height),
    ];
    let [lists, rule, below] = Layout::vertical(parts).areas(body);
    let panes = [
        Constraint::Length(left),
        Constraint::Length(1),
        Constraint::Min(0),
    ];
    let [groups, divider, files] = Layout::horizontal(panes).areas(lists);

    let current = app.current_group();
    let rows = (0..app.groups.len()).map(|i| group_row(app, i, groups.width as usize));
    body_text(
        f,
        groups,
        rows.collect(),
        centered(current, groups, app.groups.len()),
    );
    let bar = vec![Line::from("│").dim(); divider.height as usize];
    f.render_widget(Paragraph::new(bar), divider);

    let range = app.groups[current].rows.clone();
    let count = range.len();
    let scroll = centered(app.cursor - range.start, files, count);
    let rows = range.map(|i| file_row(app, i, files.width as usize));
    body_text(f, files, rows.collect(), scroll);
    draw_rule(f, rule);
    say_hidden(
        f,
        rule,
        count.saturating_sub(scroll + files.height as usize),
    );

    let cut = details.len() > below.height as usize;
    body_text(f, below, details, 0);
    if cut && below.height > 0 {
        let last = Rect {
            y: below.bottom() - 1,
            height: 1,
            ..below
        };
        f.render_widget(Line::from("…").right_aligned(), last);
    }
}

/// How far to scroll `len` rows so that `at` is in view, with some around it.
pub(super) fn centered(at: usize, area: Rect, len: usize) -> usize {
    let height = area.height as usize;
    at.saturating_sub(height / 2)
        .min(len.saturating_sub(height))
}

fn group_row(app: &App, i: usize, width: usize) -> Line<'static> {
    let group = &app.groups[i];
    let is_current = i == app.current_group();
    let marker = if is_current { "▸ " } else { "  " };
    let chosen = app.chosen[group.rows.clone()].iter().filter(|c| **c);
    let count = match chosen.count() {
        0 => group.rows.len().to_string(),
        chosen => format!("{chosen}/{}", group.rows.len()),
    };
    let room = width.saturating_sub(marker.width() + count.width() + 2);
    let title = pad(&fit(group.title, room), room);
    let line = Line::from(format!("{marker}{title} {count} "));
    match (is_current, app.pane) {
        (true, Pane::Groups) => line.bold().reversed(),
        (true, Pane::Files) => line.bold(),
        _ => line,
    }
}

fn file_row(app: &App, i: usize, width: usize) -> Line<'static> {
    let p = &app.proposals[i];
    let is_current = i == app.cursor && app.pane == Pane::Files;
    let marker = if is_current { "▸" } else { " " };
    let check = if app.chosen[i] { "[x]" } else { "[ ]" };
    let action = app.actions[i].as_ref();
    let verb = pad(text::action_verb(action.map(Action::kind)), 6);
    let verb = match action {
        Some(Action::Delete) => verb.red().bold(),
        Some(Action::Trash) => verb.red(),
        _ => verb.into(),
    };
    let size = format!(" {:>7} ", text::human_size(p.size));
    let head = format!("{marker}{check} ");
    let room = width.saturating_sub(head.width() + verb.width() + 1 + size.width());
    let path = text::short_path(&p.path, &app.root, &app.home);
    let name = pad(&fit(&format!("{path}{}", target(app, i)), room), room);
    let row = Line::from(vec![head.into(), verb, " ".into(), name.into(), size.dim()]);
    if is_current {
        row.bold().reversed()
    } else {
        row
    }
}

/// ` → folder/` or ` → new name`, or nothing.
fn target(app: &App, i: usize) -> String {
    match &app.actions[i] {
        Some(Action::Move { to_dir }) => {
            format!(" → {}/", text::short_path(to_dir, &app.root, &app.home))
        }
        Some(Action::Rename { new_name }) => format!(" → {}", text::safe(new_name)),
        _ => String::new(),
    }
}

fn details(app: &App, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if app.pane == Pane::Groups {
        let group = &app.groups[app.current_group()];
        let bytes = app.proposals[group.rows.clone()].iter().map(|p| p.size);
        let heading = text::group_size(group.rows.len(), bytes.sum());
        let heading = format!("{} · {heading}", group.title);
        wrapped(&mut lines, &heading, 1, width, Style::new().bold());
        let actions = &app.actions[group.rows.clone()];
        let suggested = actions.iter().filter(|a| a.is_some()).count();
        let hint = text::group_suggestions(suggested);
        wrapped(&mut lines, &hint, 1, width, Style::new());
        return lines;
    }
    let p = &app.proposals[app.cursor];
    let path = text::short_path(&p.path, &app.root, &app.home);
    let heading = format!("{path}{}", target(app, app.cursor));
    wrapped(&mut lines, &heading, 1, width, Style::new().bold());
    // Warnings first, in case there is no room for everything.
    for warning in &p.warnings {
        wrapped(&mut lines, &text::warning(warning), 1, width, yellow());
    }
    for reason in &p.reasons {
        wrapped(&mut lines, &text::safe(reason), 1, width, Style::new());
    }
    lines
}

fn edit(app: &App, width: usize) -> Vec<Line<'static>> {
    let p = &app.proposals[app.cursor];
    let mut lines = Vec::new();
    let path = text::short_path(&p.path, &app.root, &app.home);
    wrapped(&mut lines, &path, 0, width, Style::new().bold());
    lines.push(Line::default());
    match &app.edit {
        Edit::Menu { index } => {
            for (i, kind) in p.allowed.iter().enumerate() {
                let marker = if i == *index { "▸ " } else { "  " };
                let verb = text::action_verb(Some(*kind));
                let more = if matches!(kind, ActionKind::Delete | ActionKind::Trash) {
                    ""
                } else {
                    "…"
                };
                let line = Line::from(format!("{marker}{verb}{more}"));
                lines.push(if i == *index { line.bold() } else { line });
            }
        }
        Edit::Input { kind, text } => {
            let prompt = match kind {
                ActionKind::Rename => text::PROMPT_RENAME,
                _ => text::PROMPT_MOVE,
            };
            lines.push(Line::from(prompt));
            let input = format!("{}▏", text::safe(text));
            wrapped(&mut lines, &input, 2, width, Style::new().bold());
        }
    }
    lines
}

pub(super) fn summary(
    plan: &DraftPlan,
    root: &Path,
    home: &Path,
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let short = |path| text::short_path(path, root, home);
    if !plan.issues().is_empty() {
        lines.push(Line::from(text::HEADING_ISSUES).bold().red());
        for issue in plan.issues() {
            let issue = text::issue(issue, root, home);
            wrapped(&mut lines, &issue, 2, width, Style::new().fg(Color::Red));
        }
        lines.push(Line::default());
    }
    let (deleted, rest): (Vec<_>, Vec<_>) = plan
        .ops()
        .iter()
        .partition(|op| op.action == Action::Delete);
    let deleting = text::heading_delete(deleted.len(), plan.bytes(&Action::Delete));
    if !deleted.is_empty() {
        // On top, where no list or warning can push it off the screen.
        wrapped(&mut lines, &deleting, 0, width, Style::new().bold().red());
        for op in deleted {
            wrapped(&mut lines, &short(&op.path), 2, width, Style::new());
        }
        wrapped(&mut lines, text::LOSES_EDITS, 2, width, yellow());
        lines.push(Line::default());
    }
    // Before the file lists, which can be longer than the screen.
    if !plan.warnings().is_empty() {
        lines.push(Line::from(text::HEADING_WARNINGS).bold());
        for warning in plan.warnings() {
            wrapped(&mut lines, &text::warning(warning), 2, width, yellow());
        }
        lines.push(Line::default());
    }
    let (trashed, kept): (Vec<_>, Vec<_>) =
        rest.into_iter().partition(|op| op.action == Action::Trash);
    if !trashed.is_empty() {
        let heading = text::heading_trash(trashed.len(), plan.bytes(&Action::Trash));
        lines.push(Line::from(heading).bold());
        for op in trashed {
            wrapped(&mut lines, &short(&op.path), 2, width, Style::new());
        }
        wrapped(&mut lines, text::SPACE_AFTER_EMPTYING, 2, width, yellow());
        lines.push(Line::default());
    }
    if !kept.is_empty() {
        lines.push(Line::from(text::heading_moves(kept.len())).bold());
        for op in kept {
            let target = op.target.as_deref().unwrap_or(&op.path);
            wrapped(&mut lines, &short(&op.path), 2, width, Style::new());
            let target = format!("→ {}", short(target));
            wrapped(&mut lines, &target, INDENT, width, Style::new());
        }
        lines.push(Line::default());
    }
    if !plan.new_dirs().is_empty() {
        lines.push(Line::from(text::HEADING_NEW_DIRS).bold());
        for dir in plan.new_dirs() {
            wrapped(&mut lines, &short(dir), 2, width, Style::new());
        }
        lines.push(Line::default());
    }
    lines
}

pub(super) fn results(
    results: &[OpResult],
    root: &Path,
    home: &Path,
    space: Option<(u64, u64)>,
    width: usize,
) -> Vec<Line<'static>> {
    let done = |o: &Outcome| matches!(o, Outcome::Done { .. } | Outcome::Deleted);
    let succeeded = results.iter().filter(|r| done(&r.outcome)).count();
    let heading = text::heading_results(succeeded, results.len());
    let mut lines = vec![Line::from(heading).bold()];
    if let Some((before, now)) = space {
        wrapped(
            &mut lines,
            &text::freed(before, now),
            0,
            width,
            Style::new(),
        );
    }
    for r in results {
        let path = text::short_path(&r.path, root, home);
        let (label, why) = text::outcome(&r.outcome);
        let style = match r.outcome {
            Outcome::Done { .. } | Outcome::Deleted => Style::new(),
            Outcome::Skipped(_) => yellow(),
            Outcome::Failed(_) => Style::new().fg(Color::Red),
        };
        wrapped(&mut lines, &format!("{label}  {path}"), 2, width, style);
        if let Some(why) = why {
            wrapped(&mut lines, &text::safe(why), INDENT, width, style);
        }
    }
    let can_undo = |r: &OpResult| matches!(r.outcome, Outcome::Done { .. });
    if results.iter().any(can_undo) {
        lines.push(Line::default());
        wrapped(&mut lines, text::HOW_TO_UNDO, 0, width, Style::new().dim());
    }
    lines
}

/// Splits `ำ` into its two halves, which look the same but have a width that all
/// terminals agree on. The circle goes below any tone mark, where fonts expect it.
fn split_sara_am(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c != 'ำ' {
            out.push(c);
            continue;
        }
        let tone = out
            .chars()
            .last()
            .filter(|c| ('\u{e48}'..='\u{e4b}').contains(c));
        if tone.is_some() {
            out.pop();
        }
        out.push('\u{e4d}');
        out.extend(tone);
        out.push('า');
    }
    out
}

pub(super) fn printable(line: Line) -> Line<'static> {
    let spans = line.spans.into_iter();
    let spans = spans.map(|s| Span::styled(split_sara_am(&s.content), s.style));
    Line::from(spans.collect::<Vec<_>>()).style(line.style)
}

/// Adds `s` as one or more indented lines, so that nothing is cut off.
pub(super) fn wrapped(
    lines: &mut Vec<Line<'static>>,
    s: &str,
    indent: usize,
    width: usize,
    style: Style,
) {
    let room = width.saturating_sub(indent + 1).max(8);
    let mut line = String::new();
    for c in s.chars() {
        if line.width() + c.width().unwrap_or(0) > room {
            let full = std::mem::take(&mut line);
            lines.push(Line::styled(format!("{:indent$}{full}", ""), style));
        }
        line.push(c);
    }
    lines.push(Line::styled(format!("{:indent$}{line}", ""), style));
}

/// Shortens `s` in the middle, keeping the start and the extension.
pub(super) fn fit(s: &str, width: usize) -> String {
    if s.width() <= width {
        return s.to_string();
    }
    let room = width.saturating_sub(1);
    let take = |chars: &mut dyn Iterator<Item = char>, room: usize| {
        let mut used = 0;
        let mut taken = Vec::new();
        for c in chars {
            used += c.width().unwrap_or(0);
            if used > room {
                break;
            }
            taken.push(c);
        }
        taken
    };
    let start: String = take(&mut s.chars(), room / 2).into_iter().collect();
    let end = take(&mut s.chars().rev(), room - room / 2);
    let end: String = end.into_iter().rev().collect();
    format!("{start}…{end}")
}

pub(super) fn pad(s: &str, width: usize) -> String {
    format!("{s}{:1$}", "", width.saturating_sub(s.width()))
}
