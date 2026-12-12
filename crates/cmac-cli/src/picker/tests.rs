use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use super::draw::fit;
use super::*;

fn row(label: &str, size: u64) -> Row {
    Row {
        label: label.to_string(),
        path: Some(PathBuf::from(format!("/Users/me/{label}"))),
        size,
        date: None,
        note: "today".into(),
        detail: format!("detail of {label}"),
        locked: None,
        safe: true,
        selected: false,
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
    terminal.draw(|f| p.draw_in(f, f.area())).unwrap();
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

#[test]
fn search_also_matches_the_note_and_the_notice_is_shown() {
    let mut review = row("~/Downloads/a.dmg", 1);
    review.note = "review  Downloads".into();
    let mut p = Picker::new("Select", vec![row("~/Library/Caches/x", 1), review]).with_notice("2 skipped".into());
    let mut terminal = Terminal::new(TestBackend::new(110, 12)).unwrap();
    terminal.draw(|f| p.draw_in(f, f.area())).unwrap();
    let screen: String = terminal.backend().buffer().content().iter().map(|c| c.symbol()).collect();
    assert!(screen.contains("2 skipped"), "{screen}");
    type_in(&mut p, "/downloads");
    assert_eq!(p.view, vec![1]);
}

#[test]
fn reveal_and_ignore_actions_work_and_do_not_fire_while_searching() {
    let actions = FakeActions::default();
    let mut p = Picker::new("Select", vec![row("alpha", 100), row("beta", 200)])
        .with_actions(Box::new(actions.clone()));

    type_in(&mut p, "/fi");
    assert_eq!(p.query, "fi");
    assert!(actions.revealed.borrow().is_empty());
    assert!(actions.ignored.borrow().is_empty());
    press(&mut p, KeyCode::Esc);

    press(&mut p, KeyCode::Char('f'));
    assert_eq!(*actions.revealed.borrow(), vec![PathBuf::from("/Users/me/alpha")]);

    press(&mut p, KeyCode::Char(' '));
    assert_eq!(p.chosen(), vec![0]);
    press(&mut p, KeyCode::Char('i'));
    assert_eq!(*actions.ignored.borrow(), vec![PathBuf::from("/Users/me/alpha")]);
    assert!(p.chosen().is_empty());
    assert_eq!(p.rows[0].locked.as_deref(), Some(IGNORED_REASON));
    assert_eq!(p.view, vec![1, 0]);
}
