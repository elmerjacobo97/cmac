//! How the picker looks.

use cmac_core::domain::Size;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem};

use super::*;

impl Picker {
    pub(crate) fn draw_in(&mut self, frame: &mut Frame, area: Rect) {
        let [top, _, body, _, detail, help] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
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
        if !self.notice.is_empty() {
            title.push(Span::from(format!("   {}", self.notice)).fg(Color::DarkGray));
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
                let note_style = if note.starts_with("review") {
                    Style::new().fg(Color::Yellow)
                } else {
                    Style::new().fg(Color::DarkGray)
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

        let under = match (self.message.as_deref(), self.current()) {
            (Some(m), _) => Line::from(format!(" {m}")).fg(Color::Yellow),
            (None, Some(i)) => Line::from(format!(" {}", self.rows[i].detail)).fg(Color::Cyan),
            (None, None) => Line::from(" Nothing matches the search").fg(Color::Yellow),
        };
        frame.render_widget(under, detail);

        let all = if self.rows.iter().any(|r| r.safe) { " · a all safe" } else { "" };
        let row_actions = if self.rows.iter().any(|r| r.path.is_some()) { " · f finder · i ignore" } else { "" };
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
            format!(" ↑↓ move · space select{all} · enter continue · {sort} · o reverse · / search{row_actions}{back} · q quit")
        };
        frame.render_widget(Line::from(keys).fg(Color::DarkGray), help);
    }
}

/// Shortens to `width` characters, dropping the end (names) or the start (paths).
pub(super) fn fit(text: &str, width: usize, keep_end: bool) -> String {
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
