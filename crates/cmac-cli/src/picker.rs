//! Full-screen list to tick what to remove. It only returns which rows were chosen;
//! planning, confirming and removing happen elsewhere.

use cmac_core::domain::Size;
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState};
use std::io;
use std::time::SystemTime;

pub struct Row {
    pub label: String,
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
    message: Option<&'static str>,
    /// Labels are paths: when they do not fit, keep their end.
    paths: bool,
    /// There is a screen before this one for `esc` to return to.
    back: bool,
    page: usize,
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
            page: 10,
        };
        p.refresh();
        p
    }

    pub fn with_back(mut self, back: bool) -> Self {
        self.back = back;
        self
    }

    pub fn paths(mut self) -> Self {
        self.paths = true;
        self
    }

    /// Takes over the terminal until the user accepts or leaves. Choices are kept, so it
    /// can be run again.
    pub fn run(&mut self) -> io::Result<Exit> {
        self.message = None;
        ratatui::run(|terminal| {
            loop {
                terminal.draw(|frame| self.draw(frame))?;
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
        let mut view: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].label.to_lowercase().contains(&query)).collect();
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

    fn handle(&mut self, key: KeyEvent) -> Option<Exit> {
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
                    self.message = Some("Nothing selected: press space to select, q to quit");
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
                        Some(_) => self.message = Some("That one cannot be selected"),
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
            _ => {}
        }
        None
    }

    fn draw(&mut self, frame: &mut Frame) {
        let [top, _, body, _, detail, help] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        self.page = usize::from(body.height).max(1);

        let chosen = self.chosen();
        let bytes: u64 = chosen.iter().map(|&i| self.rows[i].size).sum();
        let mut title = vec![
            Span::from(format!(" {}  ", self.title)).fg(Color::Magenta).bold(),
            Span::from(format!("{}/{} selected · {}", chosen.len(), self.rows.len(), Size(bytes))).fg(Color::Gray),
        ];
        if self.searching || !self.query.is_empty() {
            let cursor = if self.searching { "_" } else { "" };
            title.push(Span::from(format!("   /{}{cursor}", self.query)).fg(Color::Yellow));
        }
        frame.render_widget(Line::from(title), top);

        // pointer (3) + mark (2) + gap + size (10) + gap (3) + note
        let note_width = self.rows.iter().map(|r| r.locked.as_ref().unwrap_or(&r.note).chars().count()).max().unwrap_or(0);
        let longest = self.rows.iter().map(|r| r.label.chars().count()).max().unwrap_or(0);
        let width = usize::from(body.width).saturating_sub(3 + 2 + 1 + 10 + 3 + note_width + 1).clamp(8, longest.max(24));
        let items: Vec<ListItem> = self
            .view
            .iter()
            .map(|&i| {
                let r = &self.rows[i];
                let (mark, style) = match (&r.locked, r.selected) {
                    (Some(_), _) => ("⊘", Style::new().fg(Color::DarkGray)),
                    (None, true) => ("●", Style::new().fg(Color::Green)),
                    (None, false) => ("○", Style::new()),
                };
                let note = r.locked.as_ref().unwrap_or(&r.note);
                let note_style = match note.as_str() {
                    "review" => Style::new().fg(Color::Yellow),
                    _ => Style::new().fg(Color::DarkGray),
                };
                let label = fit(&r.label, width, self.paths);
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{mark} {label:<width$} {:>10}   ", Size(r.size).to_string()), style),
                    Span::styled(note.clone(), note_style),
                ]))
            })
            .collect();
        let list = List::new(items)
            .highlight_symbol(" ➤ ")
            .highlight_spacing(ratatui::widgets::HighlightSpacing::Always)
            .highlight_style(Style::new().add_modifier(Modifier::BOLD).bg(Color::DarkGray));
        frame.render_stateful_widget(list, body, &mut self.list);

        let under = match (self.message, self.current()) {
            (Some(m), _) => Line::from(format!(" {m}")).fg(Color::Yellow),
            (None, Some(i)) => Line::from(format!(" {}", self.rows[i].detail)).fg(Color::Cyan),
            (None, None) => Line::from(" Nothing matches the search").fg(Color::Yellow),
        };
        frame.render_widget(under, detail);

        let all = if self.rows.iter().any(|r| r.safe) { " · a all safe" } else { "" };
        let sort = match self.sort {
            Sort::Given => "s sort",
            Sort::Size => "s sort: size",
            Sort::Name => "s sort: name",
            Sort::Date => "s sort: oldest",
        };
        let keys = if self.searching {
            " type to search · enter keep · esc clear".to_string()
        } else {
            let back = if self.back { " · esc back" } else { "" };
            format!(" ↑↓ move · space select{all} · enter continue · {sort} · o reverse · / search{back} · q quit")
        };
        frame.render_widget(Line::from(keys).fg(Color::DarkGray), help);
    }
}

/// Shortens to `width` characters, dropping the end (names) or the start (paths).
fn fit(text: &str, width: usize, keep_end: bool) -> String {
    let len = text.chars().count();
    if len <= width {
        return text.to_string();
    }
    let keep = width.saturating_sub(1);
    if keep_end {
        format!("…{}", text.chars().skip(len - keep).collect::<String>())
    } else {
        format!("{}…", text.chars().take(keep).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::time::Duration;

    fn row(label: &str, size: u64) -> Row {
        Row {
            label: label.to_string(),
            size,
            date: None,
            note: "today".into(),
            detail: format!("detail of {label}"),
            locked: None,
            safe: true,
            selected: false,
        }
    }

    fn picker() -> Picker {
        let mut docker = row("Docker", 2_600_000_000);
        docker.locked = Some("running".into());
        let mut chrome = row("Chrome", 700_000_000);
        chrome.safe = false;
        Picker::new("Select", vec![row("Postman", 731_000_000), docker, chrome])
    }

    fn press(p: &mut Picker, code: KeyCode) -> Option<Exit> {
        p.handle(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn type_in(p: &mut Picker, keys: &str) {
        for c in keys.chars() {
            press(p, KeyCode::Char(c));
        }
    }

    #[test]
    fn enter_returns_only_what_was_ticked() {
        let mut p = picker();
        assert_eq!(press(&mut p, KeyCode::Enter), None, "nothing ticked: stays");
        type_in(&mut p, " j ");
        assert_eq!(press(&mut p, KeyCode::Enter), Some(Exit::Accept(vec![0, 2])));
        type_in(&mut p, " ");
        assert_eq!(press(&mut p, KeyCode::Enter), Some(Exit::Accept(vec![0])));
    }

    #[test]
    fn locked_rows_cannot_be_ticked_and_bulk_takes_only_safe_ones() {
        let mut p = picker();
        assert_eq!(p.view, vec![0, 2, 1], "locked rows are listed last");
        type_in(&mut p, "jj ");
        assert!(p.chosen().is_empty());
        type_in(&mut p, "a");
        assert_eq!(p.chosen(), vec![0]);
        type_in(&mut p, "a");
        assert!(p.chosen().is_empty());
    }

    #[test]
    fn search_narrows_the_list_and_keeps_earlier_ticks() {
        let mut p = picker();
        type_in(&mut p, " /chro");
        assert_eq!(p.view, vec![2]);
        press(&mut p, KeyCode::Enter);
        type_in(&mut p, " ");
        assert_eq!(p.chosen(), vec![0, 2]);
        assert_eq!(press(&mut p, KeyCode::Esc), None, "first esc clears the search");
        assert_eq!(p.view.len(), 3);
        assert_eq!(press(&mut p, KeyCode::Esc), Some(Exit::Back));
    }

    #[test]
    fn searching_types_letters_that_are_otherwise_commands() {
        let mut p = picker();
        type_in(&mut p, "/q a");
        assert_eq!(p.query, "q a");
        assert!(p.chosen().is_empty());
        assert_eq!(press(&mut p, KeyCode::Enter), None);
        assert_eq!(press(&mut p, KeyCode::Enter), None, "an empty view accepts nothing");
    }

    #[test]
    fn sort_and_reverse_keep_the_cursor_on_its_row() {
        let mut p = picker();
        type_in(&mut p, "s");
        assert_eq!(p.view, vec![0, 2, 1]);
        assert_eq!(p.current(), Some(0));
        type_in(&mut p, "o");
        assert_eq!(p.view, vec![2, 0, 1]);
        assert_eq!(p.current(), Some(0));
    }

    #[test]
    fn oldest_first_puts_unknown_dates_last() {
        let mut old = row("Old", 1);
        old.date = Some(SystemTime::UNIX_EPOCH);
        let mut new = row("New", 1);
        new.date = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(10));
        let mut p = Picker::new("Select", vec![row("Never", 1), new, old]);
        type_in(&mut p, "sss");
        assert_eq!(p.view, vec![2, 1, 0]);
    }

    #[test]
    fn quit_with_q_or_control_c() {
        assert_eq!(press(&mut picker(), KeyCode::Char('q')), Some(Exit::Quit));
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(picker().handle(ctrl_c), Some(Exit::Quit));
    }

    #[test]
    fn draws_count_size_marks_and_detail() {
        let mut p = picker();
        type_in(&mut p, " ");
        let mut terminal = Terminal::new(TestBackend::new(110, 12)).unwrap();
        terminal.draw(|f| p.draw(f)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        for expected in ["1/3 selected · 731.0 MB", "➤ ● Postman", "⊘ Docker", "running", "detail of Postman"] {
            assert!(screen.contains(expected), "missing {expected:?} in {screen}");
        }
    }

    #[test]
    fn long_paths_keep_their_end() {
        assert_eq!(fit("~/Library/Caches/notion.id", 12, true), "…s/notion.id");
        assert_eq!(fit("A very long app name", 8, false), "A very …");
    }
}
