//! Full-screen folder explorer for `scan -i`. It only returns what was marked;
//! planning, confirming and removing happen elsewhere.

use cmac_core::app::Marked;
use cmac_core::domain::{Node, NodeKind, Size};
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use super::draw::fit;
use crate::render::display_name;

const BAR: usize = 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    Remove(Vec<Marked>),
    Quit,
}

pub struct Browser<'a> {
    root: &'a Node,
    /// Child indexes from the root to the folder on screen.
    path: Vec<usize>,
    cursor: usize,
    /// First row on screen.
    top: usize,
    page: usize,
    marked: BTreeMap<PathBuf, Marked>,
    /// Why something cannot be marked.
    blocked: &'a dyn Fn(&Path) -> Option<&'static str>,
    message: Option<&'static str>,
}

impl<'a> Browser<'a> {
    pub fn new(root: &'a Node, blocked: &'a dyn Fn(&Path) -> Option<&'static str>) -> Self {
        Browser { root, path: Vec::new(), cursor: 0, top: 0, page: 10, marked: BTreeMap::new(), blocked, message: None }
    }

    /// Takes over the terminal until the user finishes or leaves.
    pub fn run(&mut self) -> io::Result<Done> {
        ratatui::run(|terminal| {
            loop {
                terminal.draw(|frame| self.draw(frame))?;
                if let Event::Key(key) = event::read()?
                    && key.kind != KeyEventKind::Release
                    && let Some(done) = self.handle(key)
                {
                    return Ok(done);
                }
            }
        })
    }

    fn folder(&self) -> &'a Node {
        self.path.iter().fold(self.root, |node, &i| &node.children[i])
    }

    fn current(&self) -> Option<&'a Node> {
        self.folder().children.get(self.cursor)
    }

    /// Whether a marked folder above `path` already includes it.
    fn included(&self, path: &Path) -> bool {
        path.ancestors().skip(1).any(|a| self.marked.contains_key(a))
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.folder().children.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
    }

    fn open(&mut self) {
        match self.current() {
            Some(n) if n.kind == NodeKind::Dir && !n.children.is_empty() => {
                self.path.push(self.cursor);
                (self.cursor, self.top) = (0, 0);
            }
            Some(n) if n.kind == NodeKind::Dir => self.message = Some("That folder is empty or cannot be read"),
            _ => self.message = Some("Not a folder: space marks it"),
        }
    }

    fn back(&mut self) {
        match self.path.pop() {
            Some(from) => (self.cursor, self.top) = (from, 0),
            None => self.message = Some("This is where the scan started: q quits"),
        }
    }

    fn toggle(&mut self) {
        let Some(node) = self.current() else { return };
        if self.included(&node.path) {
            self.message = Some("Already included: its folder is marked");
        } else if self.marked.remove(&node.path).is_none() {
            if (self.blocked)(&node.path).is_some() {
                self.message = Some("That one cannot be marked");
                return;
            }
            self.marked.retain(|p, _| !p.starts_with(&node.path));
            let m = Marked { path: node.path.clone(), size: node.size, kind: node.kind };
            self.marked.insert(node.path.clone(), m);
        }
    }

    fn handle(&mut self, key: KeyEvent) -> Option<Done> {
        self.message = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Done::Quit);
        }
        let page = self.page as isize;
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::Home => self.move_by(isize::MIN),
            KeyCode::End => self.move_by(isize::MAX),
            KeyCode::Right | KeyCode::Enter | KeyCode::Char('l') => self.open(),
            KeyCode::Left | KeyCode::Backspace | KeyCode::Esc | KeyCode::Char('h') => self.back(),
            KeyCode::Char(' ') => {
                self.toggle();
            }
            KeyCode::Char('d') if self.marked.is_empty() => {
                self.message = Some("Nothing marked: press space to mark, q to quit");
            }
            KeyCode::Char('d') => return Some(Done::Remove(self.marked.values().cloned().collect())),
            KeyCode::Char('q') => return Some(Done::Quit),
            _ => {}
        }
        None
    }

    fn draw(&mut self, frame: &mut Frame) {
        let [head, _, body, _, detail, help] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        self.page = usize::from(body.height).max(1);
        // Only the visible rows are built: a folder can hold a huge number of files.
        self.top = self.top.min(self.cursor).max((self.cursor + 1).saturating_sub(self.page));

        let folder = self.folder();
        let bytes: u64 = self.marked.values().map(|m| m.size).sum();
        let width = usize::from(head.width);
        let title = vec![
            Span::from(format!(" {}  ", fit(&display_name(&folder.path), width.saturating_sub(45).max(20), true)))
                .fg(Color::Magenta)
                .bold(),
            Span::from(format!("{} · {} marked ({})", Size(folder.size), self.marked.len(), Size(bytes))).fg(Color::Gray),
        ];
        frame.render_widget(Line::from(title), head);

        for (row, (i, node)) in folder.children.iter().enumerate().skip(self.top).take(self.page).enumerate() {
            let blocked = (self.blocked)(&node.path);
            let (mark, style) = match (self.marked.contains_key(&node.path) || self.included(&node.path), blocked) {
                (true, _) => ("●", Style::new().fg(Color::Green)),
                (false, Some(_)) => ("⊘", Style::new().fg(Color::DarkGray)),
                (false, None) => ("○", Style::new()),
            };
            let filled = (node.size as f64 / folder.size.max(1) as f64 * BAR as f64).round() as usize;
            let filled = filled.min(BAR);
            let bar = format!("{}{}", "█".repeat(filled), "░".repeat(BAR - filled));
            let mut name = node.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if node.kind == NodeKind::Dir {
                name.push('/');
            }
            let note = blocked.unwrap_or_default();
            // pointer (3) + mark (2) + bar + gap + size (10) + gap (3) + gap (2) + note
            let room = usize::from(body.width).saturating_sub(3 + 2 + BAR + 1 + 10 + 3 + 2 + note.chars().count()).max(8);
            let pointer = if i == self.cursor { " ➤ " } else { "   " };
            let line = Line::from(vec![
                Span::raw(pointer),
                Span::styled(format!("{mark} {bar} {:>10}   {}", Size(node.size).to_string(), fit(&name, room, false)), style),
                Span::from(format!("  {note}")).fg(Color::DarkGray),
            ]);
            let line = if i == self.cursor {
                line.style(Style::new().add_modifier(Modifier::BOLD).bg(Color::DarkGray))
            } else {
                line
            };
            let area = ratatui::layout::Rect { y: body.y + row as u16, height: 1, ..body };
            frame.render_widget(line, area);
        }

        let under = match (self.message, self.current()) {
            (Some(m), _) => Line::from(format!(" {m}")).fg(Color::Yellow),
            (None, Some(n)) => Line::from(format!(" {}", fit(&display_name(&n.path), width.saturating_sub(2), true))).fg(Color::Cyan),
            (None, None) => Line::from(" Nothing here").fg(Color::Yellow),
        };
        frame.render_widget(under, detail);
        let keys = " ↑↓ move · → open · ← back · space mark · d remove marked · q quit";
        frame.render_widget(Line::from(keys).fg(Color::DarkGray), help);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn node(path: &str, size: u64, children: Vec<Node>) -> Node {
        let kind = if path.ends_with(".bin") { NodeKind::File } else { NodeKind::Dir };
        Node { path: path.into(), kind, size, children }
    }

    fn tree() -> Node {
        let big = node("/r/app", 900, vec![node("/r/app/a.bin", 600, vec![]), node("/r/app/b.bin", 300, vec![])]);
        node("/r", 1000, vec![big, node("/r/.git", 100, vec![])])
    }

    fn hidden(p: &Path) -> Option<&'static str> {
        p.ends_with(".git").then_some("hidden")
    }

    fn press(b: &mut Browser, code: KeyCode) -> Option<Done> {
        b.handle(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn marked(done: Option<Done>) -> Vec<PathBuf> {
        match done {
            Some(Done::Remove(m)) => m.into_iter().map(|m| m.path).collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn marking_a_folder_takes_over_what_was_marked_inside() {
        let root = tree();
        let mut b = Browser::new(&root, &hidden);
        assert_eq!(press(&mut b, KeyCode::Char('d')), None, "nothing marked: stays");
        press(&mut b, KeyCode::Right);
        press(&mut b, KeyCode::Char(' '));
        assert_eq!(marked(press(&mut b, KeyCode::Char('d'))), [Path::new("/r/app/a.bin")]);
        press(&mut b, KeyCode::Left);
        press(&mut b, KeyCode::Char(' '));
        assert_eq!(marked(press(&mut b, KeyCode::Char('d'))), [Path::new("/r/app")]);
        press(&mut b, KeyCode::Right);
        press(&mut b, KeyCode::Char(' '));
        assert_eq!(marked(press(&mut b, KeyCode::Char('d'))), [Path::new("/r/app")], "already included");
    }

    #[test]
    fn blocked_rows_cannot_be_marked_and_back_returns_to_the_same_row() {
        let root = tree();
        let mut b = Browser::new(&root, &hidden);
        press(&mut b, KeyCode::Down);
        press(&mut b, KeyCode::Char(' '));
        assert!(b.marked.is_empty());
        press(&mut b, KeyCode::Up);
        press(&mut b, KeyCode::Enter);
        press(&mut b, KeyCode::Down);
        press(&mut b, KeyCode::Enter);
        assert_eq!(b.path, [0], "a file does not open");
        press(&mut b, KeyCode::Left);
        assert_eq!((b.path.len(), b.cursor), (0, 0));
        assert_eq!(press(&mut b, KeyCode::Left), None);
        assert_eq!(press(&mut b, KeyCode::Char('q')), Some(Done::Quit));
    }

    #[test]
    fn draws_sizes_marks_and_reasons() {
        let root = tree();
        let mut b = Browser::new(&root, &hidden);
        press(&mut b, KeyCode::Char(' '));
        let mut terminal = Terminal::new(TestBackend::new(90, 10)).unwrap();
        terminal.draw(|f| b.draw(f)).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        for expected in ["1 marked (900 B)", "➤ ● █████████░", "app/", "⊘", ".git/  hidden"] {
            assert!(screen.contains(expected), "missing {expected:?} in {screen}");
        }
    }
}
