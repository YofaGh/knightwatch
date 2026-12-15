use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};
use ratatui_image::{StatefulImage, picker::Picker, protocol::StatefulProtocol};

use kw_types::api::ScreenshotImage;

use super::{Ctx, Hint, Outcome, Page};
use crate::{
    data::Monitor,
    utils::base64_to_image,
    widgets::{SIDE_PANEL_MIN_WIDTH, feed_notice, mouse_hit, one_line, theme, utc_time},
};

const SIDE_WIDTH: u16 = 28;
/// A side image's label and its picture.
const SIDE_ITEM_HEIGHT: u16 = 9;
const NAME_CHARS: usize = 30;

/// A decoded screenshot. The protocol is built once per batch, not per frame.
struct Shot {
    monitor_id: u32,
    name: String,
    size: String,
    taken: String,
    protocol: StatefulProtocol,
}

pub struct ScreensPage {
    picker: Picker,
    shots: Vec<Shot>,
    /// Names of monitors whose image could not be decoded in the last batch.
    failed: Vec<String>,
    /// The monitor shown large; it survives new batches while that monitor exists.
    chosen: Option<u32>,
    /// Side images from the last draw, with the monitor each one selects.
    hits: Vec<(Rect, u32)>,
}

impl ScreensPage {
    pub const fn new(picker: Picker) -> Self {
        Self {
            picker,
            shots: vec![],
            failed: vec![],
            chosen: None,
            hits: vec![],
        }
    }

    /// Decodes on the calling thread; `App` only calls this while Screens is open.
    pub fn set_images(&mut self, images: &[ScreenshotImage]) {
        self.shots.clear();
        self.failed.clear();
        for shot in images {
            match base64_to_image(&shot.data) {
                Ok(image) => self.shots.push(Shot {
                    monitor_id: shot.monitor_id,
                    name: one_line(&shot.monitor_name, NAME_CHARS),
                    size: format!("{}x{}", shot.width, shot.height),
                    taken: one_line(&utc_time(&shot.timestamp), 40),
                    protocol: self.picker.new_resize_protocol(image),
                }),
                Err(_) => self.failed.push(one_line(&shot.monitor_name, NAME_CHARS)),
            }
        }
        if !self.shots.iter().any(|s| Some(s.monitor_id) == self.chosen) {
            self.chosen = None;
        }
    }

    /// Where the large monitor is in `shots`: the first when none is chosen.
    fn large(&self) -> usize {
        self.shots
            .iter()
            .position(|s| Some(s.monitor_id) == self.chosen)
            .unwrap_or(0)
    }

    fn step(&mut self, forward: bool) {
        let len = self.shots.len();
        let at = self.large();
        let next = if forward {
            at.saturating_add(1)
        } else {
            at.saturating_add(len.saturating_sub(1))
        };
        self.chosen = next
            .checked_rem(len)
            .and_then(|i| self.shots.get(i))
            .map(|s| s.monitor_id);
    }
}

fn draw_image(frame: &mut Frame, area: Rect, protocol: &mut StatefulProtocol) {
    if area.width > 0 && area.height > 0 {
        frame.render_stateful_widget(StatefulImage::default(), area, protocol);
    }
}

impl Page for ScreensPage {
    fn key(&mut self, key: KeyEvent, _: &Ctx) -> Outcome {
        if self.shots.len() < 2 {
            return Outcome::Ignored;
        }
        match key.code {
            KeyCode::Right => self.step(true),
            KeyCode::Left => self.step(false),
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    fn mouse(&mut self, mouse: MouseEvent, _: &Ctx) -> Outcome {
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return Outcome::Ignored;
        }
        let Some((_, id)) = self.hits.iter().find(|(r, _)| mouse_hit(mouse, *r)) else {
            return Outcome::Ignored;
        };
        self.chosen = Some(*id);
        Outcome::Handled
    }

    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        self.hits.clear();
        let paused = ctx.store.paused(Monitor::Screen);
        let mut top: Vec<Line> = feed_notice(&ctx.store.screens_status, paused)
            .into_iter()
            .collect();
        if paused {
            top.push(Line::from(Span::styled(
                "Screen capture is paused. Resume it in Settings (6)",
                Style::default().fg(theme::WARNING),
            )));
        }
        if !self.failed.is_empty() {
            top.push(Line::from(Span::styled(
                format!("Could not read the image of {}", self.failed.join(", ")),
                Style::default().fg(theme::DANGER),
            )));
        }
        let rows = kw_utils::conv::usize_to_u16_saturating(top.len());
        let [notes, body] =
            Layout::vertical([Constraint::Length(rows), Constraint::Min(0)]).areas(area);
        frame.render_widget(Paragraph::new(top), notes);

        if self.shots.is_empty() {
            if self.failed.is_empty() {
                let text = Span::styled(
                    "Waiting for screenshots",
                    Style::default().fg(theme::TEXT_DIM),
                );
                frame.render_widget(Paragraph::new(text), body);
            }
            return;
        }

        let large = self.large();
        let count = self.shots.len();
        let side = count > 1 && body.width >= SIDE_PANEL_MIN_WIDTH;
        let [main, side_area] = Layout::horizontal([
            Constraint::Min(0),
            Constraint::Length(if side { SIDE_WIDTH } else { 0 }),
        ])
        .areas(body);

        let [header, image] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(main);
        if let Some(shot) = self.shots.get_mut(large) {
            let position = if count > 1 {
                format!("  ({} of {count})", large.saturating_add(1))
            } else {
                String::new()
            };
            let line = Line::from(vec![
                Span::styled(shot.name.clone(), Style::default().fg(theme::ACCENT)),
                Span::raw(format!("  {}  {}{position}", shot.size, shot.taken)),
            ]);
            frame.render_widget(Paragraph::new(line), header);
            draw_image(frame, image, &mut shot.protocol);
        }

        if !side {
            return;
        }
        let mut y = side_area.y;
        for (i, shot) in self.shots.iter_mut().enumerate() {
            if i == large {
                continue;
            }
            let item = Rect::new(side_area.x, y, side_area.width, SIDE_ITEM_HEIGHT)
                .intersection(side_area);
            if item.height == 0 {
                break;
            }
            y = y.saturating_add(SIDE_ITEM_HEIGHT);
            let [label, picture] =
                Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(item);
            frame.render_widget(
                Paragraph::new(Span::styled(
                    shot.name.clone(),
                    Style::default().fg(theme::ACCENT),
                )),
                label,
            );
            draw_image(frame, picture, &mut shot.protocol);
            self.hits.push((item, shot.monitor_id));
        }
    }

    fn hints(&self, _: &Ctx) -> Vec<Hint> {
        if self.shots.len() >= 2 {
            vec![Hint("←→", "monitor")]
        } else {
            vec![]
        }
    }

    fn help(&self) -> &'static [Hint] {
        &[Hint("←→, click", "Change the large monitor")]
    }
}

#[cfg(test)]
#[path = "screens_tests.rs"]
mod tests;
