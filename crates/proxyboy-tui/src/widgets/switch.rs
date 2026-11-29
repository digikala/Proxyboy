//! `Switch` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/switch.rs`.
//! On is lime: Proxyboy is doing something.
//!
//! A two-column track with the thumb at one end: `bg-signal` with the thumb right while
//! on, `bg-switch-off` with it left while off. Space or Enter flips the focused one, a
//! click any. The label is the app's tooltip and accessible name; `with_label` shows it
//! after the track where a row has the room.

use crossterm::event::Event;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{cols, is_activate, key, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

/// The columns of the track alone.
pub const TRACK: u16 = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub on: bool,
    /// What the switch switches, for the hint bar.
    pub label: String,
    pub show_label: bool,
    pub disabled: bool,
    pub focused: bool,
    hit: Hit,
}

pub fn switch(on: bool, label: impl Into<String>) -> Switch {
    Switch {
        on,
        label: label.into(),
        show_label: false,
        disabled: false,
        focused: false,
        hit: Hit::default(),
    }
}

impl Switch {
    pub fn with_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn width(&self) -> u16 {
        let label = if self.show_label {
            1 + width(&self.label) as u16
        } else {
            0
        };
        TRACK + label
    }

    /// The track alone, for rows that lay their own label out.
    pub fn track(&self, theme: &Theme) -> Vec<Span<'static>> {
        let dim = if self.disabled {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        let (bg, thumb) = if self.on {
            (theme.signal, theme.on_signal)
        } else {
            (theme.switch_off, theme.bg)
        };
        let track = Style::new().bg(bg).add_modifier(dim);
        let thumb = Style::new().fg(thumb).bg(bg).add_modifier(dim);
        let edge = Style::new()
            .fg(if self.focused && !self.disabled {
                theme.wire
            } else {
                bg
            })
            .add_modifier(dim);
        let (left, right) = if self.on { (" ", "●") } else { ("●", " ") };
        vec![
            Span::styled("▸", edge),
            Span::styled(left, if self.on { track } else { thumb }),
            Span::styled(right, if self.on { thumb } else { track }),
        ]
    }

    pub fn line(&self, theme: &Theme, max: u16) -> Line<'static> {
        let mut spans = self.track(theme);
        if self.show_label {
            let room = (max as usize).saturating_sub(TRACK as usize + 1);
            let style = if self.on {
                theme.text()
            } else {
                theme.muted_text()
            };
            spans.push(Span::styled(
                format!(" {}", truncate(&self.label, room)),
                style,
            ));
        }
        Line::from(spans)
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let area = cols(area, 0, self.width().min(area.width));
        self.hit.set(area);
        f.render_widget(Paragraph::new(self.line(theme, area.width)), area);
    }

    /// `Changed` when it flipped; `on` holds the new position.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if self.disabled {
            return None;
        }
        let flipped =
            self.hit.clicked(event) || key(event).is_some_and(|k| self.focused && is_activate(k));
        if !flipped {
            return None;
        }
        self.on = !self.on;
        Some(WidgetEvent::Changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};
    use crossterm::event::KeyCode;

    #[test]
    fn switches_on_off_focused_and_disabled() {
        let t = theme();
        let out = render(24, 5, |f| {
            let switches = [
                switch(true, "Mocks").with_label(true),
                switch(false, "Redirects").with_label(true),
                switch(true, "Scripts").with_label(true).focused(true),
                switch(true, "Disabled on").with_label(true).disabled(true),
                switch(false, "Disabled off"),
            ];
            for (i, s) in switches.iter().enumerate() {
                s.draw(f, Rect::new(0, i as u16, 24, 1), &t);
            }
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn space_and_a_click_flip_it() {
        let t = theme();
        let mut s = switch(false, "Mocks").focused(true);
        assert_eq!(s.handle(&press(KeyCode::Enter)), Some(WidgetEvent::Changed));
        assert!(s.on);
        render(10, 1, |f| s.draw(f, Rect::new(0, 0, 10, 1), &t));
        assert_eq!(s.handle(&click_at(1, 0)), Some(WidgetEvent::Changed));
        assert!(!s.on);
        assert_eq!(s.handle(&click_at(5, 0)), None);
        s.disabled = true;
        assert_eq!(s.handle(&press(KeyCode::Enter)), None);
    }
}
