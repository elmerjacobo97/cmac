//! In-TUI confirmation modals for the Dashboard.

use cmac_core::domain::{CleanPlan, Tool, ToolsReport, UndoPlan, UninstallPlan};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use std::path::PathBuf;

pub(crate) enum PendingAction {
    Clean(CleanPlan),
    Explore { root: PathBuf, plan: CleanPlan },
    Uninstall { ups: Vec<UninstallPlan> },
    Tools { report: ToolsReport, chosen: Vec<(Tool, CleanPlan)> },
    Undo(UndoPlan),
}

pub(crate) enum ConfirmModal {
    YesNo {
        title: String,
        lines: Vec<String>,
        action: PendingAction,
    },
    Typed {
        title: String,
        lines: Vec<String>,
        expected: &'static str,
        input: String,
        action: PendingAction,
    },
}

pub(crate) enum ModalOutcome {
    Continue,
    Cancel,
    Confirm(PendingAction),
}

impl ConfirmModal {
    pub(crate) fn handle(&mut self, key: KeyEvent) -> ModalOutcome {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return ModalOutcome::Cancel;
        }
        match self {
            ConfirmModal::YesNo { .. } => match key.code {
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => ModalOutcome::Cancel,
                KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
                    let placeholder = PendingAction::Clean(CleanPlan::default());
                    let owned = std::mem::replace(
                        self,
                        ConfirmModal::YesNo {
                            title: String::new(),
                            lines: Vec::new(),
                            action: placeholder,
                        },
                    );
                    let ConfirmModal::YesNo { action, .. } = owned else { unreachable!() };
                    ModalOutcome::Confirm(action)
                }
                _ => ModalOutcome::Continue,
            },
            ConfirmModal::Typed { expected, input, .. } => match key.code {
                KeyCode::Esc => ModalOutcome::Cancel,
                KeyCode::Backspace => {
                    input.pop();
                    ModalOutcome::Continue
                }
                KeyCode::Char(c) => {
                    input.push(c);
                    ModalOutcome::Continue
                }
                KeyCode::Enter if input.trim() == *expected => {
                    let placeholder = PendingAction::Clean(CleanPlan::default());
                    let owned = std::mem::replace(
                        self,
                        ConfirmModal::YesNo {
                            title: String::new(),
                            lines: Vec::new(),
                            action: placeholder,
                        },
                    );
                    let ConfirmModal::Typed { action, .. } = owned else { unreachable!() };
                    ModalOutcome::Confirm(action)
                }
                KeyCode::Enter => ModalOutcome::Continue,
                _ => ModalOutcome::Continue,
            },
        }
    }
}

pub(crate) fn draw_modal(frame: &mut Frame, area: Rect, modal: &ConfirmModal) {
    let width = area.width.saturating_sub(6).clamp(32, 74);
    let height = area.height.saturating_sub(4).clamp(9, 16);
    let rect = centered_rect(area, width, height);
    frame.render_widget(Clear, rect);

    let (title, border_color, body_lines) = match modal {
        ConfirmModal::YesNo { title, lines, .. } => {
            let mut text: Vec<Line> = lines.iter().map(|l| Line::from(l.as_str())).collect();
            text.push(Line::from(""));
            text.push(Line::from(vec![
                Span::styled("[y / Enter] Confirm", Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)),
                Span::raw("    "),
                Span::styled("[n / Esc] Cancel", Style::new().fg(Color::DarkGray)),
            ]));
            (title.as_str(), Color::Yellow, text)
        }
        ConfirmModal::Typed { title, lines, expected, input, .. } => {
            let mut text: Vec<Line> = lines.iter().map(|l| Line::from(l.as_str())).collect();
            text.push(Line::from(""));
            text.push(Line::from(vec![
                Span::raw(format!("Type \"{expected}\" and press Enter: ")).fg(Color::Yellow),
                Span::styled(format!("{input}_"), Style::new().fg(Color::White).add_modifier(Modifier::BOLD)),
            ]));
            text.push(Line::from(""));
            text.push(Line::from("[Esc] Cancel").fg(Color::DarkGray));
            (title.as_str(), Color::Red, text)
        }
    };

    let block = Block::default()
        .title(format!(" {title} "))
        .borders(Borders::ALL)
        .border_style(Style::new().fg(border_color).add_modifier(Modifier::BOLD));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let padded = Layout::vertical([Constraint::Min(1)]).margin(1).areas::<1>(inner)[0];
    frame.render_widget(Paragraph::new(body_lines).wrap(Wrap { trim: false }), padded);
}

fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect {
        x,
        y,
        width: width.min(area.width),
        height: height.min(area.height),
    }
}
