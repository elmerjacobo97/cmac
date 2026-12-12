//! Full-screen list to tick what to remove. It only returns which rows were chosen;
//! planning, confirming and removing happen elsewhere.

mod actions;
mod browser;
mod draw;
#[cfg(test)]
mod tests;

pub use actions::{MacActions, NoopActions, RowActions};
pub use browser::{Browser, Done};
use cmac_core::app::IGNORED_REASON;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::ListState;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

pub struct Row {
    pub label: String,
    pub path: Option<PathBuf>,
    pub size: u64,
    pub date: Option<SystemTime>,
    /// Short right-hand column: last use, or risk.
    pub note: String,
    /// Shown under the list while the cursor is on this row.
    pub detail: String,
    /// Why it cannot be chosen.
    pub locked: Option<String>,
    /// `a` may tick it in bulk.
    pub safe: bool,
    pub selected: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Exit {
    /// Indexes into the rows given to `new`, in that order.
    Accept(Vec<usize>),
    Back,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Given,
    Size,
    Name,
    Date,
}

pub struct Picker {
    title: String,
    rows: Vec<Row>,
    /// Row indexes currently listed, after search and sort.
    view: Vec<usize>,
    list: ListState,
    sort: Sort,
    reversed: bool,
    query: String,
    searching: bool,
    message: Option<String>,
    /// Labels are paths: when they do not fit, keep their end.
    paths: bool,
    /// There is a screen before this one for `esc` to return to.
    back: bool,
    /// Extra context next to the counter.
    notice: String,
    page: usize,
    actions: Box<dyn RowActions>,
}

impl Picker {
    pub fn new(title: &str, rows: Vec<Row>) -> Self {
        let mut p = Picker {
            title: title.to_string(),
            view: (0..rows.len()).collect(),
            rows,
            list: ListState::default().with_selected(Some(0)),
            sort: Sort::Given,
            reversed: false,
            query: String::new(),
            searching: false,
            message: None,
            paths: false,
            back: false,
            notice: String::new(),
            page: 10,
            actions: Box::new(NoopActions),
        };
        p.refresh();
        p
    }

    pub fn with_back(mut self, back: bool) -> Self {
        self.back = back;
        self
    }

    pub fn with_notice(mut self, notice: String) -> Self {
        self.notice = notice;
        self
    }

    pub fn with_actions(mut self, actions: Box<dyn RowActions>) -> Self {
        self.actions = actions;
        self
    }

    pub fn paths(mut self) -> Self {
        self.paths = true;
        self
    }

    pub(crate) fn is_searching(&self) -> bool {
        self.searching
    }

    /// Takes over the terminal until the user accepts or leaves. Choices are kept, so it
    /// can be run again.
    pub fn run(&mut self) -> io::Result<Exit> {
        self.message = None;
        ratatui::run(|terminal| {
            loop {
                terminal.draw(|frame| self.draw_in(frame, frame.area()))?;
                if let Event::Key(key) = event::read()?
                    && key.kind != KeyEventKind::Release
                    && let Some(exit) = self.handle(key)
                {
                    return Ok(exit);
                }
            }
        })
    }

    fn current(&self) -> Option<usize> {
        self.list.selected().and_then(|i| self.view.get(i)).copied()
    }

    /// Recomputes the listed rows, keeping the cursor on the same row when it is still there.
    fn refresh(&mut self) {
        let current = self.current();
        let query = self.query.to_lowercase();
        let rows = &self.rows;
        let found = |r: &Row| r.label.to_lowercase().contains(&query) || r.note.to_lowercase().contains(&query);
        let mut view: Vec<usize> = (0..rows.len()).filter(|&i| found(&rows[i])).collect();
        match self.sort {
            Sort::Given => {}
            Sort::Size => view.sort_by_key(|&i| std::cmp::Reverse(rows[i].size)),
            Sort::Name => view.sort_by_key(|&i| rows[i].label.to_lowercase()),
            // Oldest first: what is least used. Unknown dates last.
            Sort::Date => view.sort_by_key(|&i| (rows[i].date.is_none(), rows[i].date)),
        }
        if self.reversed {
            view.reverse();
        }
        // Rows that cannot be chosen go last, whatever the order.
        view.sort_by_key(|&i| rows[i].locked.is_some());
        let at = current.and_then(|c| view.iter().position(|&i| i == c)).unwrap_or(0);
        self.view = view;
        self.list.select(Some(at));
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.view.len().saturating_sub(1);
        let at = self.list.selected().unwrap_or(0).saturating_add_signed(delta).min(last);
        self.list.select(Some(at));
    }

    fn chosen(&self) -> Vec<usize> {
        (0..self.rows.len()).filter(|&i| self.rows[i].selected).collect()
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> Option<Exit> {
        self.message = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Exit::Quit);
        }
        let page = self.page as isize;
        match key.code {
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::Home => self.move_by(isize::MIN),
            KeyCode::End => self.move_by(isize::MAX),
            KeyCode::Enter if self.searching => self.searching = false,
            KeyCode::Enter => {
                let chosen = self.chosen();
                if chosen.is_empty() {
                    self.message = Some("Nothing selected: press space to select, q to quit".into());
                } else {
                    return Some(Exit::Accept(chosen));
                }
            }
            KeyCode::Esc if self.searching || !self.query.is_empty() => {
                self.searching = false;
                self.query.clear();
                self.refresh();
            }
            KeyCode::Esc => return Some(Exit::Back),
            KeyCode::Backspace if self.searching => {
                self.query.pop();
                self.refresh();
            }
            KeyCode::Char(c) if self.searching => {
                self.query.push(c);
                self.refresh();
            }
            KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Char('j') => self.move_by(1),
            KeyCode::Char('q') => return Some(Exit::Quit),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char(' ') => {
                if let Some(i) = self.current() {
                    match self.rows[i].locked {
                        Some(_) => self.message = Some("That one cannot be selected".into()),
                        None => self.rows[i].selected = !self.rows[i].selected,
                    }
                }
            }
            KeyCode::Char('a') => {
                let bulk: Vec<usize> =
                    self.view.iter().copied().filter(|&i| self.rows[i].safe && self.rows[i].locked.is_none()).collect();
                let all = bulk.iter().all(|&i| self.rows[i].selected);
                for i in bulk {
                    self.rows[i].selected = !all;
                }
            }
            KeyCode::Char('s') => {
                let dated = self.rows.iter().any(|r| r.date.is_some());
                self.sort = match self.sort {
                    Sort::Given => Sort::Size,
                    Sort::Size => Sort::Name,
                    Sort::Name if dated => Sort::Date,
                    Sort::Name | Sort::Date => Sort::Given,
                };
                self.refresh();
            }
            KeyCode::Char('o') => {
                self.reversed = !self.reversed;
                self.refresh();
            }
            KeyCode::Char('f') => {
                if let Some(idx) = self.current() {
                    if let Some(path) = self.rows[idx].path.as_deref() {
                        self.message = Some(match self.actions.reveal(path) {
                            Ok(()) => "Revealed in Finder".into(),
                            Err(e) => format!("Finder failed: {e}"),
                        });
                    } else {
                        self.message = Some("No file path for this item".into());
                    }
                }
            }
            KeyCode::Char('i') => {
                if let Some(idx) = self.current() {
                    if let Some(path) = self.rows[idx].path.clone() {
                        match self.actions.ignore(&path) {
                            Ok(added) => {
                                self.rows[idx].selected = false;
                                self.rows[idx].locked = Some(IGNORED_REASON.to_string());
                                self.refresh();
                                self.message = Some(if added {
                                    "Added to ~/.config/cmac/ignore".into()
                                } else {
                                    "Already in ~/.config/cmac/ignore".into()
                                });
                            }
                            Err(e) => self.message = Some(format!("Ignore failed: {e}")),
                        }
                    } else {
                        self.message = Some("No file path for this item".into());
                    }
                }
            }
            _ => {}
        }
        None
    }
}
