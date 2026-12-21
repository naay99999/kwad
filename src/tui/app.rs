//! What the screens show and how keys change it. Knows nothing about drawing,
//! and nothing about particular detectors.

use std::cell::Cell;
use std::cmp::Reverse;
use std::ops::Range;
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::exec::OpResult;
use crate::model::{Action, ActionKind, Proposal};
use crate::plan::{ConfirmedPlan, DraftPlan, UserConfirmation, draft};
use crate::text;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    List,
    Edit,
    Summary,
    Results,
}

#[derive(Debug)]
pub enum Event {
    None,
    Quit,
    Execute(ConfirmedPlan),
}

pub(super) enum Edit {
    /// Choosing among the allowed actions.
    Menu { index: usize },
    /// Typing a folder or a new name.
    Input { kind: ActionKind, text: String },
}

/// The half of the list screen that the arrow keys act on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    Groups,
    Files,
}

pub(super) struct Group {
    pub(super) title: &'static str,
    /// Indexes into the proposals. Never empty.
    pub(super) rows: Range<usize>,
}

pub struct App {
    pub(super) root: PathBuf,
    pub(super) home: PathBuf,
    pub(super) proposals: Vec<Proposal>,
    pub(super) groups: Vec<Group>,
    pub(super) pane: Pane,
    /// The action each row would take: suggested at first, then the user's.
    pub(super) actions: Vec<Option<Action>>,
    pub(super) chosen: Vec<bool>,
    /// The current file, which also decides the current group.
    pub(super) cursor: usize,
    pub(super) screen: Screen,
    pub(super) edit: Edit,
    pub(super) plan: Option<DraftPlan>,
    /// Drawing limits this to the length of the text.
    pub(super) scroll: Cell<usize>,
    pub(super) results: Vec<OpResult>,
    /// When freeing space: how much was free at the start, and is now.
    pub(super) free_space: Option<(u64, u64)>,
    pub(super) message: Option<&'static str>,
}

impl App {
    /// `titles` maps detector ids to headings. Groups keep that order where
    /// `grouped` has no preference.
    pub fn new(
        root: PathBuf,
        home: PathBuf,
        proposals: Vec<Proposal>,
        titles: Vec<(&'static str, &'static str)>,
    ) -> Self {
        let (proposals, groups) = grouped(proposals, &titles);
        App {
            root,
            home,
            actions: proposals.iter().map(|p| p.suggested.clone()).collect(),
            chosen: vec![false; proposals.len()],
            proposals,
            groups,
            pane: Pane::Groups,
            cursor: 0,
            screen: Screen::List,
            edit: Edit::Menu { index: 0 },
            plan: None,
            scroll: Cell::new(0),
            results: vec![],
            free_space: None,
            message: None,
        }
    }

    /// Shows how much space is free, for the mode that is about freeing it.
    pub fn with_free_space(mut self, bytes: u64) -> Self {
        self.free_space = Some((bytes, bytes));
        self
    }

    pub fn update_free_space(&mut self, bytes: u64) {
        if let Some((_, now)) = &mut self.free_space {
            *now = bytes;
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// Indexes into the displayed rows, with the action chosen for each.
    pub fn selected(&self) -> Vec<(usize, Action)> {
        let rows = self.actions.iter().zip(&self.chosen).enumerate();
        rows.filter(|(_, (_, chosen))| **chosen)
            .filter_map(|(i, (action, _))| Some((i, action.clone()?)))
            .collect()
    }

    pub fn show_results(&mut self, results: Vec<OpResult>) {
        self.results = results;
        self.scroll.set(0);
        self.screen = Screen::Results;
    }

    pub fn on_key(&mut self, k: KeyEvent) -> Event {
        if k.kind == KeyEventKind::Release {
            return Event::None;
        }
        self.message = None;
        if k.modifiers == KeyModifiers::CONTROL && k.code == KeyCode::Char('c') {
            return Event::Quit;
        }
        if self.screen == Screen::Edit && matches!(self.edit, Edit::Input { .. }) {
            self.on_input_key(k);
            return Event::None;
        }
        let code = from_thai_layout(k.code);
        if code == KeyCode::Char('q') {
            return Event::Quit;
        }
        match self.screen {
            Screen::List => self.on_list_key(code),
            Screen::Edit => self.on_menu_key(code),
            Screen::Summary => return self.on_summary_key(k, code),
            Screen::Results => match code {
                KeyCode::Enter | KeyCode::Esc => return Event::Quit,
                _ => self.on_scroll_key(code),
            },
        }
        Event::None
    }

    fn on_list_key(&mut self, code: KeyCode) {
        if self.proposals.is_empty() {
            return;
        }
        match code {
            KeyCode::Enter => self.open_summary(),
            KeyCode::Char('g') => self.toggle_group(),
            KeyCode::Left | KeyCode::Esc => self.pane = Pane::Groups,
            KeyCode::Right => self.pane = Pane::Files,
            KeyCode::Tab => {
                self.pane = match self.pane {
                    Pane::Groups => Pane::Files,
                    Pane::Files => Pane::Groups,
                }
            }
            _ if self.pane == Pane::Groups => self.on_groups_key(code),
            _ => self.on_files_key(code),
        }
    }

    fn on_groups_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char(' ') {
            return self.toggle_group();
        }
        let current = self.current_group();
        let group = moved(current, 0..self.groups.len(), code);
        if group != current {
            self.cursor = self.groups[group].rows.start;
        }
    }

    fn on_files_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char(' ') => self.toggle(),
            KeyCode::Char('a') => self.open_edit(),
            _ => {
                let rows = self.groups[self.current_group()].rows.clone();
                self.cursor = moved(self.cursor, rows, code);
            }
        }
    }

    pub(super) fn current_group(&self) -> usize {
        let holds_cursor = |g: &Group| g.rows.contains(&self.cursor);
        self.groups.iter().position(holds_cursor).unwrap_or(0)
    }

    fn toggle(&mut self) {
        let i = self.cursor;
        match self.actions[i].clone() {
            _ if self.chosen[i] => self.chosen[i] = false,
            None => self.open_edit(),
            Some(action) => self.choose(i, action),
        }
    }

    /// Selects every row of the group that has an action, or clears the group if
    /// there is nothing more to select.
    fn toggle_group(&mut self) {
        let rows = self.groups[self.current_group()].rows.clone();
        let before = self.selected().len();
        for i in rows.clone() {
            if let (false, Some(action)) = (self.chosen[i], self.actions[i].clone()) {
                self.choose(i, action);
            }
        }
        self.message = None;
        if self.selected().len() == before {
            if !self.chosen[rows.clone()].contains(&true) {
                self.message = Some(text::NO_SUGGESTION);
            }
            for i in rows {
                self.chosen[i] = false;
            }
        }
    }

    fn choose(&mut self, i: usize, action: Action) {
        if action == Action::Trash && self.is_last_copy(i) {
            self.message = Some(text::KEEP_ONE);
            return;
        }
        self.actions[i] = Some(action);
        self.chosen[i] = true;
    }

    fn is_last_copy(&self, i: usize) -> bool {
        let Some(group) = self.proposals[i].keep_one_of else {
            return false;
        };
        let stays = |j: usize| !(self.chosen[j] && self.actions[j] == Some(Action::Trash));
        !(0..self.proposals.len())
            .any(|j| j != i && self.proposals[j].keep_one_of == Some(group) && stays(j))
    }

    fn open_edit(&mut self) {
        if self.proposals[self.cursor].allowed.is_empty() {
            self.message = Some(text::NOT_NOW);
            return;
        }
        self.edit = Edit::Menu { index: 0 };
        self.screen = Screen::Edit;
    }

    fn on_menu_key(&mut self, code: KeyCode) {
        let Edit::Menu { index } = &mut self.edit else {
            return;
        };
        let allowed = &self.proposals[self.cursor].allowed;
        match code {
            KeyCode::Up => *index = index.saturating_sub(1),
            KeyCode::Down => *index = (*index + 1).min(allowed.len().saturating_sub(1)),
            KeyCode::Esc => self.screen = Screen::List,
            KeyCode::Enter => match allowed.get(*index) {
                Some(ActionKind::Delete) => {
                    self.screen = Screen::List;
                    self.choose(self.cursor, Action::Delete);
                }
                Some(ActionKind::Trash) => {
                    self.screen = Screen::List;
                    self.choose(self.cursor, Action::Trash);
                }
                Some(&kind) => {
                    let text = self.initial_input(kind);
                    self.edit = Edit::Input { kind, text };
                }
                None => {}
            },
            _ => {}
        }
    }

    fn initial_input(&self, kind: ActionKind) -> String {
        let p = &self.proposals[self.cursor];
        if kind == ActionKind::Rename {
            return match &self.actions[self.cursor] {
                Some(Action::Rename { new_name }) => new_name.clone(),
                _ => p
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            };
        }
        // Without a folder of its own, a row starts from where its group goes.
        let destination = |a: &Option<Action>| match a {
            Some(Action::Move { to_dir }) => Some(to_dir.clone()),
            _ => None,
        };
        let in_group = |(other, a): (&Proposal, &Option<Action>)| {
            (other.detector == p.detector)
                .then(|| destination(a))
                .flatten()
        };
        let dir = destination(&self.actions[self.cursor])
            .or_else(|| self.proposals.iter().zip(&self.actions).find_map(in_group))
            .unwrap_or_else(|| self.root.clone());
        text::home_path(&dir, &self.home)
    }

    fn on_input_key(&mut self, k: KeyEvent) {
        let Edit::Input { kind, text } = &mut self.edit else {
            return;
        };
        let control = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.edit = Edit::Menu { index: 0 },
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char('u') if control => text.clear(),
            KeyCode::Char(c) if !control => text.push(c),
            KeyCode::Enter if text.trim().is_empty() => self.message = Some(text::INPUT_EMPTY),
            KeyCode::Enter => {
                let action = match kind {
                    ActionKind::Rename => Action::Rename {
                        new_name: text.trim().to_string(),
                    },
                    _ => Action::Move {
                        to_dir: expand(text.trim(), &self.root, &self.home),
                    },
                };
                self.screen = Screen::List;
                self.choose(self.cursor, action);
            }
            _ => {}
        }
    }

    fn open_summary(&mut self) {
        let choices = self.selected();
        if choices.is_empty() {
            self.message = Some(text::NOTHING_SELECTED);
            return;
        }
        self.plan = Some(draft(&self.root, &self.proposals, &choices));
        self.scroll.set(0);
        self.screen = Screen::Summary;
    }

    fn on_summary_key(&mut self, k: KeyEvent, code: KeyCode) -> Event {
        if let Some(confirmation) = UserConfirmation::from_key(&k)
            && let Some(plan) = self.plan.take()
        {
            match plan.confirm(confirmation) {
                Ok(plan) => return Event::Execute(plan),
                Err(plan) => self.plan = Some(plan),
            }
        } else if code == KeyCode::Esc {
            self.plan = None;
            self.screen = Screen::List;
        } else {
            self.on_scroll_key(code);
        }
        Event::None
    }

    fn on_scroll_key(&mut self, code: KeyCode) {
        self.scroll.set(scrolled(self.scroll.get(), code));
    }
}

/// Splits the proposals into groups, and sorts them to match. Rows with a risk
/// keep the order they came in. The others are grouped by detector:
/// what frees the most space comes first. What may not be trashed comes last,
/// followed by rows that stand out of their group because they have no suggestion.
fn grouped(
    proposals: Vec<Proposal>,
    titles: &[(&'static str, &'static str)],
) -> (Vec<Proposal>, Vec<Group>) {
    let mut sections: Vec<(&'static str, Vec<Proposal>)> =
        titles.iter().map(|(_, title)| (*title, vec![])).collect();
    for p in proposals {
        if let Some(i) = titles.iter().position(|(id, _)| *id == p.group()) {
            sections[i].1.push(p);
        }
    }
    let by_risk = |rows: &[Proposal]| rows.iter().any(|p| p.risk.is_some());
    let mut undecided = Vec::new();
    for (_, rows) in &mut sections {
        if !by_risk(rows) && rows.iter().any(|p| p.suggested.is_some()) {
            let stands_out = |p: &mut Proposal| p.suggested.is_none() && p.keep_one_of.is_none();
            undecided.extend(rows.extract_if(.., stands_out));
        }
    }
    sections.sort_by_key(|(_, rows)| {
        if by_risk(rows) {
            return (false, Reverse(0));
        }
        let to_trash = rows.iter().filter(|p| p.suggested == Some(Action::Trash));
        let bytes: u64 = to_trash.map(|p| p.size).sum();
        let can_trash = |p: &Proposal| p.allowed.contains(&ActionKind::Trash);
        (!rows.iter().any(can_trash), Reverse(bytes))
    });
    sections.push((text::TITLE_NEEDS_A_LOOK, undecided));

    let (mut sorted, mut groups) = (Vec::new(), Vec::new());
    for (title, rows) in sections.into_iter().filter(|(_, rows)| !rows.is_empty()) {
        let start = sorted.len();
        sorted.extend(rows);
        let rows = start..sorted.len();
        groups.push(Group { title, rows });
    }
    (sorted, groups)
}

/// Where a cursor at `at` goes, without leaving `range`.
fn moved(at: usize, range: Range<usize>, code: KeyCode) -> usize {
    let last = range.end - 1;
    match code {
        KeyCode::Up => at.saturating_sub(1).max(range.start),
        KeyCode::Down => (at + 1).min(last),
        KeyCode::PageUp => at.saturating_sub(10).max(range.start),
        KeyCode::PageDown => (at + 10).min(last),
        KeyCode::Home => range.start,
        KeyCode::End => last,
        _ => at,
    }
}

pub(super) fn scrolled(scroll: usize, code: KeyCode) -> usize {
    match code {
        KeyCode::Up => scroll.saturating_sub(1),
        KeyCode::Down => scroll.saturating_add(1),
        KeyCode::PageUp => scroll.saturating_sub(10),
        KeyCode::PageDown => scroll.saturating_add(10),
        KeyCode::Home => 0,
        KeyCode::End => usize::MAX,
        _ => scroll,
    }
}

/// The same physical keys, when the keyboard is set to Thai.
pub(super) fn from_thai_layout(code: KeyCode) -> KeyCode {
    match code {
        KeyCode::Char('ฟ') => KeyCode::Char('a'),
        KeyCode::Char('ๆ') => KeyCode::Char('q'),
        KeyCode::Char('เ') => KeyCode::Char('g'),
        code => code,
    }
}

fn expand(input: &str, root: &Path, home: &Path) -> PathBuf {
    match input.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => root.join(input),
    }
}
