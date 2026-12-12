//! Full-screen folder explorer for `scan -i` and the Dashboard `Scan` tab.
//! It only returns what was marked; planning, confirming and removing happen elsewhere.

use cmac_core::app::Marked;
use cmac_core::domain::{Node, NodeKind, Size};
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use super::actions::{NoopActions, RowActions};
use super::draw::fit;
use crate::render::display_name;

const BAR: usize = 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    Remove(Vec<Marked>),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrowserSort {
    Size,
    Name,
    Date,
}

type BlockedFn = Box<dyn Fn(&Path) -> Option<&'static str>>;

pub struct Browser {
    root: Node,
    /// Child indexes from the root to the folder on screen (real indexes into `Node.children`).
    path: Vec<usize>,
    /// Filtered and sorted indexes into `self.folder().children`.
    view: Vec<usize>,
    cursor: usize,
    /// First row on screen.
    top: usize,
    page: usize,
    sort: BrowserSort,
    reversed: bool,
    query: String,
    searching: bool,
    marked: BTreeMap<PathBuf, Marked>,
    extra_ignored: HashSet<PathBuf>,
    /// Why something cannot be marked.
    blocked: BlockedFn,
    actions: Box<dyn RowActions>,
    message: Option<String>,
}

impl Browser {
    pub fn new(root: Node, blocked: impl Fn(&Path) -> Option<&'static str> + 'static) -> Self {
        let mut b = Browser {
            root,
            path: Vec::new(),
            view: Vec::new(),
            cursor: 0,
            top: 0,
            page: 10,
            sort: BrowserSort::Size,
            reversed: false,
            query: String::new(),
            searching: false,
            marked: BTreeMap::new(),
            extra_ignored: HashSet::new(),
            blocked: Box::new(blocked),
            actions: Box::new(NoopActions),
            message: None,
        };
        b.refresh();
        b
    }

    pub fn with_actions(mut self, actions: Box<dyn RowActions>) -> Self {
        self.actions = actions;
        self
    }

    pub(crate) fn is_searching(&self) -> bool {
        self.searching
    }

    /// Takes over the terminal until the user finishes or leaves.
    pub fn run(&mut self) -> io::Result<Done> {
        ratatui::run(|terminal| {
            loop {
                terminal.draw(|frame| self.draw_in(frame, frame.area()))?;
                if let Event::Key(key) = event::read()?
                    && key.kind != KeyEventKind::Release
                    && let Some(done) = self.handle(key)
                {
                    return Ok(done);
                }
            }
        })
    }

    fn folder(&self) -> &Node {
        self.path.iter().fold(&self.root, |node, &i| &node.children[i])
    }

    fn current_index(&self) -> Option<usize> {
        self.view.get(self.cursor).copied()
    }

    fn current(&self) -> Option<&Node> {
        self.current_index().map(|i| &self.folder().children[i])
    }

    fn is_blocked(&self, path: &Path) -> Option<&'static str> {
        (self.blocked)(path).or_else(|| {
            self.extra_ignored
                .iter()
                .any(|ig| path.starts_with(ig) || ig.starts_with(path))
                .then_some("on your ignore list")
        })
    }

    fn refresh(&mut self) {
        let current = self.current_index();
        let query = self.query.to_lowercase();
        let children = &self.folder().children;
        let matches = |node: &Node| {
            if query.is_empty() {
                return true;
            }
            let name = node
                .path
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_else(|| node.path.to_string_lossy());
            name.to_lowercase().contains(&query)
        };
        let label_key = |node: &Node| {
            node.path
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_else(|| node.path.to_string_lossy().to_lowercase())
        };
        let mut view: Vec<usize> = (0..children.len()).filter(|&i| matches(&children[i])).collect();
        match self.sort {
            BrowserSort::Size => view.sort_by(|&a, &b| {
                children[b]
                    .size
                    .cmp(&children[a].size)
                    .then_with(|| label_key(&children[a]).cmp(&label_key(&children[b])))
            }),
            BrowserSort::Name => view.sort_by_key(|&i| label_key(&children[i])),
            BrowserSort::Date => view.sort_by(|&a, &b| {
                (children[a].modified.is_none(), children[a].modified)
                    .cmp(&(children[b].modified.is_none(), children[b].modified))
                    .then_with(|| label_key(&children[a]).cmp(&label_key(&children[b])))
            }),
        }
        if self.reversed {
            view.reverse();
        }
        self.cursor = current.and_then(|c| view.iter().position(|&i| i == c)).unwrap_or(0);
        self.top = self.top.min(self.cursor);
        self.view = view;
    }

    /// Whether a marked folder above `path` already includes it.
    fn included(&self, path: &Path) -> bool {
        path.ancestors().skip(1).any(|a| self.marked.contains_key(a))
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.view.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
    }

    fn open(&mut self) {
        match self.current_index().map(|idx| (idx, &self.folder().children[idx])) {
            Some((idx, n)) if n.kind == NodeKind::Dir && !n.children.is_empty() => {
                self.path.push(idx);
                self.searching = false;
                self.query.clear();
                (self.cursor, self.top) = (0, 0);
                self.refresh();
            }
            Some((_, n)) if n.kind == NodeKind::Dir => {
                self.message = Some("That folder is empty or cannot be read".into());
            }
            _ => self.message = Some("Not a folder: space marks it".into()),
        }
    }

    fn back(&mut self) {
        match self.path.pop() {
            Some(from) => {
                self.searching = false;
                self.query.clear();
                self.refresh();
                self.cursor = self.view.iter().position(|&i| i == from).unwrap_or(0);
                self.top = 0;
            }
            None => self.message = Some("This is where the scan started: q quits".into()),
        }
    }

    fn toggle(&mut self) {
        let Some(node) = self.current().cloned() else { return };
        if self.included(&node.path) {
            self.message = Some("Already included: its folder is marked".into());
        } else if self.marked.remove(&node.path).is_none() {
            if self.is_blocked(&node.path).is_some() {
                self.message = Some("That one cannot be marked".into());
                return;
            }
            self.marked.retain(|p, _| !p.starts_with(&node.path));
            let m = Marked { path: node.path.clone(), size: node.size, kind: node.kind };
            self.marked.insert(node.path, m);
        }
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> Option<Done> {
        self.message = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Done::Quit);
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
            KeyCode::Esc if self.searching || !self.query.is_empty() => {
                self.searching = false;
                self.query.clear();
                self.refresh();
            }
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
            KeyCode::Right | KeyCode::Enter | KeyCode::Char('l') => self.open(),
            KeyCode::Left | KeyCode::Backspace | KeyCode::Esc | KeyCode::Char('h') => self.back(),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char('s') => {
                let dated = self.folder().children.iter().any(|c| c.modified.is_some());
                self.sort = match self.sort {
                    BrowserSort::Size => BrowserSort::Name,
                    BrowserSort::Name if dated => BrowserSort::Date,
                    BrowserSort::Name | BrowserSort::Date => BrowserSort::Size,
                };
                self.refresh();
            }
            KeyCode::Char('o') => {
                self.reversed = !self.reversed;
                self.refresh();
            }
            KeyCode::Char('f') => {
                if let Some(node) = self.current() {
                    self.message = Some(match self.actions.reveal(&node.path) {
                        Ok(()) => "Revealed in Finder".into(),
                        Err(e) => format!("Finder failed: {e}"),
                    });
                }
            }
            KeyCode::Char('i') => {
                if let Some(node) = self.current().cloned() {
                    match self.actions.ignore(&node.path) {
                        Ok(added) => {
                            self.extra_ignored.insert(node.path.clone());
                            self.marked.retain(|p, _| !p.starts_with(&node.path));
                            self.message = Some(if added {
                                "Added to ~/.config/cmac/ignore".into()
                            } else {
                                "Already in ~/.config/cmac/ignore".into()
                            });
                        }
                        Err(e) => self.message = Some(format!("Ignore failed: {e}")),
                    }
                }
            }
            KeyCode::Char(' ') => self.toggle(),
            KeyCode::Char('d') if self.marked.is_empty() => {
                self.message = Some("Nothing marked: press space to mark, q to quit".into());
            }
            KeyCode::Char('d') => return Some(Done::Remove(self.marked.values().cloned().collect())),
            KeyCode::Char('q') => return Some(Done::Quit),
            _ => {}
        }
        None
    }

    pub(crate) fn draw_in(&mut self, frame: &mut Frame, area: Rect) {
        let [head, _, body, _, detail, help] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        self.page = usize::from(body.height).max(1);
        // Only the visible rows are built: a folder can hold a huge number of files.
        self.top = self.top.min(self.cursor).max((self.cursor + 1).saturating_sub(self.page));

        let folder = self.folder();
        let bytes: u64 = self.marked.values().map(|m| m.size).sum();
        let width = usize::from(head.width);
        let mut title = vec![
            Span::from(format!(" {}  ", fit(&display_name(&folder.path), width.saturating_sub(45).max(20), true)))
                .fg(Color::Magenta)
                .bold(),
            Span::from(format!("{} · {} marked ({})", Size(folder.size), self.marked.len(), Size(bytes))).fg(Color::Gray),
        ];
        if self.searching || !self.query.is_empty() {
            let cursor = if self.searching { "_" } else { "" };
            title.push(Span::from(format!("   /{}{cursor}", self.query)).fg(Color::Yellow));
        }
        frame.render_widget(Line::from(title), head);

        for (row, (view_idx, &child_idx)) in self.view.iter().enumerate().skip(self.top).take(self.page).enumerate() {
            let node = &folder.children[child_idx];
            let blocked = self.is_blocked(&node.path);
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
            let pointer = if view_idx == self.cursor { " ➤ " } else { "   " };
            let line = Line::from(vec![
                Span::raw(pointer),
                Span::styled(format!("{mark} {bar} {:>10}   {}", Size(node.size).to_string(), fit(&name, room, false)), style),
                Span::from(format!("  {note}")).fg(Color::DarkGray),
            ]);
            let line = if view_idx == self.cursor {
                line.style(Style::new().add_modifier(Modifier::BOLD).bg(Color::DarkGray))
            } else {
                line
            };
            let area = ratatui::layout::Rect { y: body.y + row as u16, height: 1, ..body };
            frame.render_widget(line, area);
        }

        let under = match (self.message.as_deref(), self.current()) {
            (Some(m), _) => Line::from(format!(" {m}")).fg(Color::Yellow),
            (None, Some(n)) => Line::from(format!(" {}", fit(&display_name(&n.path), width.saturating_sub(2), true))).fg(Color::Cyan),
            (None, None) if !self.query.is_empty() => Line::from(" Nothing matches the search").fg(Color::Yellow),
            (None, None) => Line::from(" Nothing here").fg(Color::Yellow),
        };
        frame.render_widget(under, detail);
        let sort = match self.sort {
            BrowserSort::Size => "s sort: size",
            BrowserSort::Name => "s sort: name",
            BrowserSort::Date => "s sort: oldest",
        };
        let keys = if self.searching {
            " type to search · enter keep · esc clear".to_string()
        } else {
            format!(" ↑↓ move · → open · ← back · space mark · / search · {sort} · o reverse · f finder · i ignore · d remove · q quit")
        };
        frame.render_widget(Line::from(keys).fg(Color::DarkGray), help);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, UNIX_EPOCH};

    fn node(path: &str, size: u64, children: Vec<Node>) -> Node {
        let kind = if path.ends_with(".bin") { NodeKind::File } else { NodeKind::Dir };
        Node { path: path.into(), kind, size, modified: None, children }
    }

    fn dated_node(path: &str, size: u64, day: u64, children: Vec<Node>) -> Node {
        let mut n = node(path, size, children);
        n.modified = Some(UNIX_EPOCH + Duration::from_secs(day * 86_400));
        n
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

    fn type_in(b: &mut Browser, keys: &str) {
        for c in keys.chars() {
            press(b, KeyCode::Char(c));
        }
    }

    fn marked(done: Option<Done>) -> Vec<PathBuf> {
        match done {
            Some(Done::Remove(m)) => m.into_iter().map(|m| m.path).collect(),
            other => panic!("{other:?}"),
        }
    }

    #[derive(Clone, Default)]
    struct FakeActions {
        revealed: Rc<RefCell<Vec<PathBuf>>>,
        ignored: Rc<RefCell<Vec<PathBuf>>>,
    }

    impl RowActions for FakeActions {
        fn reveal(&self, path: &Path) -> Result<(), String> {
            self.revealed.borrow_mut().push(path.to_path_buf());
            Ok(())
        }

        fn ignore(&self, path: &Path) -> Result<bool, String> {
            self.ignored.borrow_mut().push(path.to_path_buf());
            Ok(true)
        }
    }

    #[test]
    fn marking_a_folder_takes_over_what_was_marked_inside() {
        let root = tree();
        let mut b = Browser::new(root, hidden);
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
        let mut b = Browser::new(root, hidden);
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
        let mut b = Browser::new(root, hidden);
        press(&mut b, KeyCode::Char(' '));
        let mut terminal = Terminal::new(TestBackend::new(110, 10)).unwrap();
        terminal.draw(|f| b.draw_in(f, f.area())).unwrap();
        let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        for expected in ["1 marked (900 B)", "➤ ● █████████░", "app/", "⊘", ".git/  hidden"] {
            assert!(screen.contains(expected), "missing {expected:?} in {screen}");
        }
    }

    #[test]
    fn search_sort_reverse_finder_and_ignore_work() {
        let root = node(
            "/r",
            600,
            vec![
                dated_node("/r/zeta.bin", 300, 10, vec![]),
                dated_node("/r/alpha.bin", 100, 30, vec![]),
                dated_node("/r/beta.bin", 200, 20, vec![]),
            ],
        );
        let actions = FakeActions::default();
        let mut b = Browser::new(root, |_| None).with_actions(Box::new(actions.clone()));

        // Default sort: Size desc -> zeta, beta, alpha
        assert_eq!(b.current().unwrap().path, Path::new("/r/zeta.bin"));
        // Name sort -> alpha, beta, zeta (cursor stays on zeta)
        press(&mut b, KeyCode::Char('s'));
        assert_eq!(b.view, vec![1, 2, 0]);
        assert_eq!(b.current().unwrap().path, Path::new("/r/zeta.bin"));
        // Date sort -> oldest first: zeta (10), beta (20), alpha (30)
        press(&mut b, KeyCode::Char('s'));
        assert_eq!(b.view, vec![0, 2, 1]);
        // Reverse -> alpha, beta, zeta
        press(&mut b, KeyCode::Char('o'));
        assert_eq!(b.view, vec![1, 2, 0]);

        // Search narrows list; Esc clears search first rather than going back.
        type_in(&mut b, "/bet");
        assert_eq!(b.view, vec![2]);
        press(&mut b, KeyCode::Enter);
        assert!(!b.is_searching());
        // Mark, reveal in Finder, then ignore (which also unmarks it).
        press(&mut b, KeyCode::Char(' '));
        assert!(b.marked.contains_key(Path::new("/r/beta.bin")));
        press(&mut b, KeyCode::Char('f'));
        assert_eq!(*actions.revealed.borrow(), vec![PathBuf::from("/r/beta.bin")]);
        press(&mut b, KeyCode::Char('i'));
        assert_eq!(*actions.ignored.borrow(), vec![PathBuf::from("/r/beta.bin")]);
        assert!(!b.marked.contains_key(Path::new("/r/beta.bin")));
        assert_eq!(b.is_blocked(Path::new("/r/beta.bin")), Some("on your ignore list"));

        press(&mut b, KeyCode::Esc);
        assert_eq!(b.view.len(), 3);
    }
}
