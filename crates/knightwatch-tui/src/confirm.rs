use crossterm::event::{Event, KeyCode, KeyEventKind};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph},
};

use kw_utils::conv;

use crate::widgets::theme;

pub enum ConfirmOutcome {
    None,
    Confirm,
    Cancel,
}

pub struct ConfirmState {
    title: &'static str,
    message: String,
    submitting: bool,
    error: Option<String>,
}

impl ConfirmState {
    pub fn new(title: &'static str, message: impl Into<String>) -> Self {
        Self {
            title,
            message: message.into(),
            submitting: false,
            error: None,
        }
    }

    pub fn handle_event(&mut self, event: &Event) -> ConfirmOutcome {
        if self.submitting {
            return ConfirmOutcome::None;
        }
        let Event::Key(key) = event else {
            return ConfirmOutcome::None;
        };
        if key.kind != KeyEventKind::Press {
            return ConfirmOutcome::None;
        }
        match key.code {
            KeyCode::Char('y' | 'Y') => {
                self.submitting = true;
                self.error = None;
                ConfirmOutcome::Confirm
            }
            KeyCode::Esc | KeyCode::Char('n' | 'N') => ConfirmOutcome::Cancel,
            _ => ConfirmOutcome::None,
        }
    }

    /// Called by `App` if the spawned action reports failure. Leaves the
    /// modal open so the user can see what happened and retry or cancel.
    pub fn fail(&mut self, message: String) {
        self.submitting = false;
        self.error = Some(message);
    }

    pub fn render(&self, frame: &mut Frame, area: Rect) {
        let box_width = 60u16.min(area.width.saturating_sub(2)).max(24);
        let text_width = usize::from(box_width.saturating_sub(2)).max(1);
        let message = wrap(&self.message, text_width);
        let status: Vec<Line> = if self.submitting {
            vec![Line::from(Span::styled(
                "Working…",
                Style::default()
                    .fg(theme::WARNING)
                    .add_modifier(Modifier::ITALIC),
            ))]
        } else if let Some(err) = &self.error {
            wrap(&format!("✗ {err}"), text_width)
                .into_iter()
                .map(|l| Line::styled(l, Style::default().fg(theme::DANGER)))
                .collect()
        } else {
            vec![Line::from(vec![
                Span::styled("y", Style::default().fg(theme::WARNING)),
                Span::styled(" confirm  ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled("Esc/n", Style::default().fg(theme::ACCENT)),
                Span::styled(" cancel", Style::default().fg(theme::TEXT_MUTED)),
            ])]
        };
        // Borders take two rows. The status always keeps its rows, a long message loses its tail first.
        let room = usize::from(area.height.saturating_sub(2)).max(2);
        let status_rows = status.len().min(room.saturating_sub(1));
        let wanted = message.len().saturating_add(1).saturating_add(status_rows);
        let inner_height = wanted.min(room);
        let box_height = conv::usize_to_u16_saturating(inner_height.saturating_add(2));
        let box_area = Rect {
            x: area
                .x
                .saturating_add(area.width.saturating_sub(box_width) / 2),
            y: area
                .y
                .saturating_add(area.height.saturating_sub(box_height) / 2),
            width: box_width,
            height: box_height.min(area.height),
        };

        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(Color::Reset)),
            area,
        );

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme::WARNING))
            .title(
                Line::from(Span::styled(
                    format!(" ⚠ {} ", self.title),
                    Style::default()
                        .fg(theme::WARNING)
                        .add_modifier(Modifier::BOLD),
                ))
                .alignment(Alignment::Center),
            );
        let inner = block.inner(box_area);
        frame.render_widget(block, box_area);

        let status_height = conv::usize_to_u16_saturating(status_rows);
        let [top, bottom] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(status_height)]).areas(inner);
        frame.render_widget(
            Paragraph::new(
                message
                    .into_iter()
                    .map(|l| Line::styled(l, Style::default().fg(theme::TEXT)))
                    .collect::<Vec<_>>(),
            )
            .alignment(Alignment::Center),
            top,
        );
        frame.render_widget(Paragraph::new(status).alignment(Alignment::Center), bottom);
    }
}

/// Greedy word wrap on characters. Controls become spaces and a word longer
/// than a line is cut, so nothing is lost.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut line = String::new();
    let mut len = 0usize;
    let clean = text.replace(char::is_control, " ");
    for word in clean.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        while !word.is_empty() {
            let need = word.len().saturating_add(usize::from(len > 0));
            if len.saturating_add(need) <= width {
                if len > 0 {
                    line.push(' ');
                }
                line.extend(std::mem::take(&mut word));
                len = len.saturating_add(need);
            } else if len > 0 {
                lines.push(std::mem::take(&mut line));
                len = 0;
            } else {
                let rest = word.split_off(width.min(word.len()));
                lines.push(word.iter().collect());
                word = rest;
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
