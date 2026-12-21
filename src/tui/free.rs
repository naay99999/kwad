//! The screen for freeing space: one list, by risk and then by project. State and
//! keys only. Rows keep arriving while the scan runs, so everything the user did
//! is remembered by path, never by position.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::{Event, from_thai_layout, scrolled};
use crate::detect::space;
use crate::exec::OpResult;
use crate::model::{Action, ActionKind, Proposal, Risk};
use crate::plan::{DraftPlan, UserConfirmation, draft};
use crate::text;

/// What the scan reports while the screen is already open.
pub enum Update {
    /// How many files it has looked at so far.
    Scanned(usize),
    Found(Box<Proposal>),
    /// How many items could not be read.
    Done(usize),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FreeScreen {
    List,
    Help,
    Summary,
    Results,
}

/// A line of the list.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Line {
    Section(Risk),
    /// The items of one project, or a single item that has none.
    Group(Risk, PathBuf),
    Item(PathBuf),
}

pub(super) struct Group {
    pub(super) key: PathBuf,
    pub(super) name: String,
    /// Indexes into the rows, largest first. Never empty.
    pub(super) items: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Check {
    None,
    Some,
    All,
    /// Nothing in it can be selected now.
    Blocked,
}

pub struct FreeApp {
    pub(super) root: PathBuf,
    pub(super) home: PathBuf,
    pub(super) rows: Vec<Proposal>,
    chosen: HashMap<PathBuf, Action>,
    /// Items that would go to the Trash although they could be deleted.
    trash_instead: HashSet<PathBuf>,
    open: HashSet<Line>,
    pub(super) cursor: Option<Line>,
    /// Until the user moves, the cursor stays on the first item as rows arrive.
    moved: bool,
    pub(super) screen: FreeScreen,
    pub(super) plan: Option<DraftPlan>,
    pub(super) scroll: Cell<usize>,
    pub(super) results: Vec<OpResult>,
    pub(super) message: Option<&'static str>,
    /// Free space at the start and now.
    pub(super) space: (u64, u64),
    /// Files seen so far, while scanning.
    pub(super) scanning: Option<usize>,
    pub(super) unreadable: usize,
}

impl FreeApp {
    pub fn new(root: PathBuf, home: PathBuf, free_bytes: u64) -> Self {
        FreeApp {
            root,
            home,
            rows: vec![],
            chosen: HashMap::new(),
            trash_instead: HashSet::new(),
            open: HashSet::from([Line::Section(Risk::Free), Line::Section(Risk::Costly)]),
            cursor: None,
            moved: false,
            screen: FreeScreen::List,
            plan: None,
            scroll: Cell::new(0),
            results: vec![],
            message: None,
            space: (free_bytes, free_bytes),
            scanning: Some(0),
            unreadable: 0,
        }
    }

    /// Returns the error message of a scan that failed.
    pub fn update(&mut self, updates: impl IntoIterator<Item = Update>) -> Result<(), String> {
        for update in updates {
            match update {
                Update::Scanned(files) => self.scanning = self.scanning.map(|n| n.max(files)),
                Update::Found(p) => self.rows.push(*p),
                Update::Done(unreadable) => {
                    self.scanning = None;
                    self.unreadable = unreadable;
                }
                Update::Failed(why) => return Err(why),
            }
        }
        space::sort(&mut self.rows);
        self.keep_cursor();
        Ok(())
    }

    pub fn screen(&self) -> FreeScreen {
        self.screen
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.is_some()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn unreadable(&self) -> usize {
        self.unreadable
    }

    pub fn show_results(&mut self, results: Vec<OpResult>, free_bytes: Option<u64>) {
        self.results = results;
        self.space.1 = free_bytes.unwrap_or(self.space.1);
        self.scroll.set(0);
        self.screen = FreeScreen::Results;
    }

    /// Every selected path with what would happen to it, in path order.
    pub fn selected(&self) -> Vec<(PathBuf, Action)> {
        let mut chosen: Vec<_> = self.chosen.clone().into_iter().collect();
        chosen.sort_by(|a, b| a.0.cmp(&b.0));
        chosen
    }

    /// Bytes selected for this action.
    pub(super) fn selected_bytes(&self, action: &Action) -> u64 {
        let rows = self.rows.iter();
        rows.filter(|p| self.chosen.get(&p.path) == Some(action))
            .map(|p| p.size)
            .sum()
    }

    pub(super) fn groups(&self, risk: Risk) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        let rows = self.rows.iter().enumerate();
        for (i, p) in rows.filter(|(_, p)| p.risk == Some(risk)) {
            let key = p.project.as_ref().unwrap_or(&p.path);
            match groups.iter_mut().find(|g| g.key == *key) {
                Some(group) => group.items.push(i),
                None => groups.push(Group {
                    key: key.clone(),
                    name: match &p.project {
                        Some(dir) => dir.file_name().unwrap_or_default().to_string_lossy().into(),
                        None => p.name.clone(),
                    },
                    items: vec![i],
                }),
            }
        }
        groups.sort_by_key(|g| std::cmp::Reverse(self.bytes(&g.items)));
        groups
    }

    pub(super) fn bytes(&self, items: &[usize]) -> u64 {
        items.iter().map(|i| self.rows[*i].size).sum()
    }

    /// Everything on the list, from top to bottom.
    pub(super) fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for risk in Risk::ALL {
            let groups = self.groups(risk);
            if groups.is_empty() {
                continue;
            }
            let section = Line::Section(risk);
            let is_open = self.open.contains(&section);
            lines.push(section);
            for group in groups.into_iter().filter(|_| is_open) {
                let line = Line::Group(risk, group.key);
                let shows_items = group.items.len() > 1 && self.open.contains(&line);
                lines.push(line);
                if shows_items {
                    let items = group.items.iter();
                    lines.extend(items.map(|i| Line::Item(self.rows[*i].path.clone())));
                }
            }
        }
        lines
    }

    /// Indexes of the rows that a line stands for.
    pub(super) fn items(&self, line: &Line) -> Vec<usize> {
        let of = |test: &dyn Fn(&Proposal) -> bool| {
            let rows = self.rows.iter().enumerate();
            rows.filter(|(_, p)| test(p)).map(|(i, _)| i).collect()
        };
        match line {
            Line::Section(risk) => of(&|p| p.risk == Some(*risk)),
            Line::Group(risk, key) => {
                of(&|p| p.risk == Some(*risk) && p.project.as_ref().unwrap_or(&p.path) == key)
            }
            Line::Item(path) => of(&|p| p.path == *path),
        }
    }

    pub(super) fn is_open(&self, line: &Line) -> bool {
        self.open.contains(line)
    }

    /// Whether there is something to see inside.
    pub(super) fn can_open(&self, line: &Line) -> bool {
        match line {
            Line::Section(_) => true,
            Line::Group(..) => self.items(line).len() > 1,
            Line::Item(_) => false,
        }
    }

    pub(super) fn check(&self, items: &[usize]) -> Check {
        let selectable = |i: &&usize| !self.rows[**i].allowed.is_empty();
        let total = items.iter().filter(selectable).count();
        let chosen = |i: &&usize| self.chosen.contains_key(&self.rows[**i].path);
        match items.iter().filter(chosen).count() {
            _ if total == 0 => Check::Blocked,
            0 => Check::None,
            n if n == total => Check::All,
            _ => Check::Some,
        }
    }

    /// What would happen to a row if it is selected.
    pub(super) fn action(&self, i: usize) -> Option<Action> {
        let p = &self.rows[i];
        let deletes = p.allowed.contains(&ActionKind::Delete);
        if deletes && !self.trash_instead.contains(&p.path) {
            return Some(Action::Delete);
        }
        (p.allowed.contains(&ActionKind::Trash)).then_some(Action::Trash)
    }

    pub(super) fn uses_trash_instead(&self, i: usize) -> bool {
        self.trash_instead.contains(&self.rows[i].path)
    }

    pub fn on_key(&mut self, k: KeyEvent) -> Event {
        if k.kind == KeyEventKind::Release {
            return Event::None;
        }
        self.message = None;
        if k.modifiers == KeyModifiers::CONTROL && k.code == KeyCode::Char('c') {
            return Event::Quit;
        }
        let code = from_thai_layout(k.code);
        if code == KeyCode::Char('q') {
            return Event::Quit;
        }
        match self.screen {
            FreeScreen::List => self.on_list_key(code),
            FreeScreen::Help => match code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?') => {
                    self.screen = FreeScreen::List;
                }
                _ => self.on_scroll_key(code),
            },
            FreeScreen::Summary => return self.on_summary_key(k, code),
            FreeScreen::Results => match code {
                KeyCode::Enter | KeyCode::Esc => return Event::Quit,
                _ => self.on_scroll_key(code),
            },
        }
        Event::None
    }

    fn on_list_key(&mut self, code: KeyCode) {
        if code == KeyCode::Char('?') {
            self.scroll.set(0);
            self.screen = FreeScreen::Help;
            return;
        }
        let Some(line) = self.cursor.clone() else {
            return;
        };
        match code {
            KeyCode::Enter => self.open_summary(),
            KeyCode::Char(' ') => self.toggle(&line),
            KeyCode::Char('a') => self.switch_action(&line),
            KeyCode::Right if self.can_open(&line) => {
                if !self.open.insert(line) {
                    self.step(KeyCode::Down);
                }
            }
            KeyCode::Right => {}
            KeyCode::Left if self.can_open(&line) && self.open.remove(&line) => {}
            KeyCode::Left => self.cursor = Some(self.parent(line)),
            _ => self.step(code),
        }
        self.moved = true;
    }

    fn parent(&self, line: Line) -> Line {
        let row = |path: &PathBuf| self.rows.iter().find(|p| p.path == *path);
        match &line {
            Line::Group(risk, _) => Line::Section(*risk),
            Line::Item(path) => match row(path) {
                Some(Proposal {
                    risk: Some(risk),
                    project: Some(project),
                    ..
                }) => Line::Group(*risk, project.clone()),
                _ => line,
            },
            Line::Section(_) => line,
        }
    }

    fn step(&mut self, code: KeyCode) {
        let lines = self.lines();
        let at = lines.iter().position(|l| Some(l) == self.cursor.as_ref());
        let (at, last) = (at.unwrap_or(0), lines.len().saturating_sub(1));
        let to = match code {
            KeyCode::Up => at.saturating_sub(1),
            KeyCode::Down => at + 1,
            KeyCode::PageUp => at.saturating_sub(10),
            KeyCode::PageDown => at + 10,
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => at,
        };
        self.cursor = lines.get(to.min(last)).cloned();
    }

    /// Puts the cursor on a line that exists.
    fn keep_cursor(&mut self) {
        let lines = self.lines();
        let is_there = self.cursor.as_ref().is_some_and(|c| lines.contains(c));
        if !self.moved || !is_there {
            let is_section = |l: &&Line| matches!(l, Line::Section(_));
            let first = lines.iter().find(|l| !is_section(l));
            self.cursor = first.or(lines.first()).cloned();
        }
    }

    fn toggle(&mut self, line: &Line) {
        let items = self.items(line);
        let undecided = items
            .iter()
            .any(|i| self.rows[*i].risk == Some(Risk::Unsure));
        match self.check(&items) {
            Check::Blocked => self.message = Some(text::NOT_NOW),
            Check::All => {
                for i in items {
                    self.chosen.remove(&self.rows[i].path);
                }
            }
            // These need a decision each, so show them instead.
            _ if undecided && self.can_open(line) => {
                self.open.insert(line.clone());
                self.message = Some(text::ONE_BY_ONE);
            }
            _ => {
                for i in items {
                    if let Some(action) = self.action(i) {
                        self.chosen.insert(self.rows[i].path.clone(), action);
                    }
                }
            }
        }
    }

    /// Between deleting and the Trash, for what allows both.
    fn switch_action(&mut self, line: &Line) {
        let mut items = self.items(line);
        items.retain(|i| self.rows[*i].allowed.contains(&ActionKind::Delete));
        if items.is_empty() {
            self.message = Some(text::ONLY_TRASH);
            return;
        }
        let to_trash = items
            .iter()
            .any(|i| self.action(*i) == Some(Action::Delete));
        for i in items {
            let path = self.rows[i].path.clone();
            if to_trash {
                self.trash_instead.insert(path.clone());
            } else {
                self.trash_instead.remove(&path);
            }
            if let (Some(action), Some(chosen)) = (self.action(i), self.chosen.get_mut(&path)) {
                *chosen = action;
            }
        }
    }

    fn open_summary(&mut self) {
        if self.scanning.is_some() {
            self.message = Some(text::STILL_SCANNING);
            return;
        }
        let rows = self.rows.iter().enumerate();
        let choices: Vec<_> = rows
            .filter_map(|(i, p)| Some((i, self.chosen.get(&p.path)?.clone())))
            .collect();
        if choices.is_empty() {
            self.message = Some(text::NOTHING_SELECTED);
            return;
        }
        self.plan = Some(draft(&self.root, &self.rows, &choices));
        self.scroll.set(0);
        self.screen = FreeScreen::Summary;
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
            self.screen = FreeScreen::List;
        } else {
            self.on_scroll_key(code);
        }
        Event::None
    }

    fn on_scroll_key(&mut self, code: KeyCode) {
        self.scroll.set(scrolled(self.scroll.get(), code));
    }

    /// The kinds of these items, each once, such as `node_modules ×6, .next`.
    pub(super) fn kinds(&self, items: &[usize]) -> String {
        let kinds: BTreeSet<&str> = items.iter().map(|i| self.rows[*i].kind.as_str()).collect();
        let mut counted: Vec<_> = kinds
            .into_iter()
            .map(|kind| {
                let count = items.iter().filter(|i| self.rows[**i].kind == kind).count();
                (count, kind)
            })
            .collect();
        counted.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
        let name = |(count, kind): (usize, &str)| match count {
            1 => kind.to_string(),
            _ => format!("{kind} ×{count}"),
        };
        counted.into_iter().map(name).collect::<Vec<_>>().join(", ")
    }
}
