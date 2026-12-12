//! The `?` overlay.
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};

use crate::{
    pages::{Hint, PageId},
    widgets::theme,
};

const GLOBAL_KEYS: &[Hint] = &[
    Hint("1-6, Tab, Shift+Tab", "Change page"),
    Hint("Esc", "Go back or close"),
    Hint("?", "Open or close help"),
    Hint("q, Ctrl+C", "Quit"),
    Hint("Ctrl+L, Ctrl+O", "Sign in, sign out"),
];

fn heading(text: String) -> Line<'static> {
    Line::from(Span::styled(
        text,
        Style::default()
            .fg(theme::ACCENT)
            .add_modifier(Modifier::BOLD),
    ))
}

fn key_rows(keys: &[Hint], width: usize) -> impl Iterator<Item = Line<'static>> {
    keys.iter().map(move |Hint(key, what)| {
        Line::from(vec![
            Span::styled(
                format!(" {key:<width$}  "),
                Style::default().fg(theme::TEXT),
            ),
            Span::styled(*what, Style::default().fg(theme::TEXT_DIM)),
        ])
    })
}

// shortcut: long lists clip in short windows, add scrolling if the global and page keys outgrow 80x24.
pub fn render(frame: &mut Frame, area: Rect, page: PageId, page_keys: &[Hint]) {
    let width = page_keys
        .iter()
        .chain(GLOBAL_KEYS)
        .map(|Hint(key, _)| key.chars().count())
        .max()
        .unwrap_or(0);

    // Everywhere comes first: in a short window the page's own rows clip, not these.
    let mut lines = vec![heading(" Everywhere".to_string())];
    lines.extend(key_rows(GLOBAL_KEYS, width));
    if !page_keys.is_empty() {
        lines.push(Line::default());
        lines.push(heading(format!(" {}", page.label())));
        lines.extend(key_rows(page_keys, width));
    }

    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines), area);
}
