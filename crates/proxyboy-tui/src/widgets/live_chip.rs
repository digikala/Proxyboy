//! `LiveChip` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/live_chip.rs`: a rule or port that is on, `verb` in
//! weight, the rest beside it. A button when it has somewhere to go (`clickable`),
//! otherwise a label (`small` for the state beside a title; in a terminal both sizes
//! are one row). The text truncates to the room the chip is given.
//!
//! One row: `[ mock api.example.com/v1/home ]`, the brackets standing for the border
//! (CHIP_TONE: `border-signal-line bg-signal-bg text-signal-fg`, `border-warn/45
//! text-warn`, `border-err/45 bg-err-bg text-err`), wire while a clickable chip has the
//! focus. With a verb in the signal tone the text is muted. The `/45` of the borders has
//! no counterpart; the border is the tone's colour, dimmed.

use crossterm::event::Event;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{cols, is_activate, key, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Signal,
    /// A port that opened with a warning.
    Warn,
    /// A port that could not open.
    Err,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveChip {
    pub verb: Option<String>,
    /// The `children` of the TSX.
    pub text: Option<String>,
    pub tone: Tone,
    pub small: bool,
    /// The app's tooltip, for the hint bar.
    pub title: Option<String>,
    /// Whether it goes somewhere when pressed (the TSX's `onClick`).
    pub clickable: bool,
    pub focused: bool,
    hit: Hit,
}

pub fn live_chip() -> LiveChip {
    LiveChip::default()
}

impl LiveChip {
    pub fn verb(mut self, verb: impl Into<String>) -> Self {
        self.verb = Some(verb.into());
        self
    }

    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn clickable(mut self, clickable: bool) -> Self {
        self.clickable = clickable;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// The columns the chip takes: brackets, padding, verb, gap and text.
    pub fn width(&self) -> u16 {
        let verb = self.verb.as_deref().map_or(0, width);
        let text = self.text.as_deref().map_or(0, width);
        let gap = usize::from(verb > 0 && text > 0);
        (4 + verb + gap + text) as u16
    }

    pub fn line(&self, theme: &Theme, max: u16) -> Line<'static> {
        let (border, bg, fg): (Color, Option<Color>, Color) = match self.tone {
            Tone::Signal => (theme.signal_line, Some(theme.signal_bg), theme.signal_fg),
            Tone::Warn => (theme.warn, None, theme.warn),
            Tone::Err => (theme.err, Some(theme.err_bg), theme.err),
        };
        let with_bg = |style: Style| match bg {
            Some(bg) => style.bg(bg),
            None => style,
        };
        let border_style = if self.clickable && self.focused {
            Style::new().fg(theme.wire)
        } else if self.tone == Tone::Signal {
            Style::new().fg(border)
        } else {
            Style::new().fg(border).add_modifier(Modifier::DIM)
        };
        let muted_text = self.verb.is_some() && self.tone == Tone::Signal;
        let mut room = (max as usize).saturating_sub(4);
        let mut spans = vec![
            Span::styled("[", with_bg(border_style)),
            Span::styled(" ", with_bg(Style::new())),
        ];
        if let Some(verb) = &self.verb {
            // The verb does not shrink (`flex-none`); the text gives way first.
            let verb = truncate(verb, room);
            room = room.saturating_sub(width(&verb));
            spans.push(Span::styled(
                verb,
                with_bg(Style::new().fg(fg).add_modifier(Modifier::BOLD)),
            ));
            if self.text.is_some() && room > 1 {
                spans.push(Span::styled(" ", with_bg(Style::new())));
                room -= 1;
            }
        }
        if let Some(text) = &self.text {
            if room > 0 {
                let color = if muted_text { theme.muted } else { fg };
                spans.push(Span::styled(
                    truncate(text, room),
                    with_bg(Style::new().fg(color)),
                ));
            }
        }
        spans.push(Span::styled(" ", with_bg(Style::new())));
        spans.push(Span::styled("]", with_bg(border_style)));
        Line::from(spans)
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let area = cols(area, 0, self.width().min(area.width));
        self.hit.set(area);
        f.render_widget(Paragraph::new(self.line(theme, area.width)), area);
    }

    /// `Pressed` when a clickable chip is clicked, or activated while focused.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if !self.clickable {
            return None;
        }
        let pressed =
            self.hit.clicked(event) || key(event).is_some_and(|k| self.focused && is_activate(k));
        pressed.then_some(WidgetEvent::Pressed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};
    use crossterm::event::KeyCode;

    #[test]
    fn chips_in_every_tone() {
        let t = theme();
        let chips = [
            live_chip().verb("mock").text("api.example.com/v1/home"),
            live_chip().verb("expose").text(":3000").tone(Tone::Warn),
            live_chip().verb("expose").text(":80").tone(Tone::Err),
            live_chip().text("on").small(true),
            live_chip()
                .verb("expose")
                .text("open · the port answered with a warning that is long")
                .tone(Tone::Warn),
            live_chip()
                .verb("redirect")
                .text("click me")
                .title("Open Redirects")
                .clickable(true)
                .focused(true),
        ];
        let out = render(36, 6, |f| {
            for (i, chip) in chips.iter().enumerate() {
                chip.draw(f, Rect::new(0, i as u16, 36, 1), &t);
            }
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn only_a_clickable_chip_is_pressed() {
        let t = theme();
        let mut chip = live_chip().verb("redirect").text("click me");
        render(30, 1, |f| chip.draw(f, Rect::new(0, 0, 30, 1), &t));
        assert_eq!(chip.handle(&click_at(2, 0)), None);
        chip.clickable = true;
        assert_eq!(chip.handle(&click_at(2, 0)), Some(WidgetEvent::Pressed));
        assert_eq!(chip.handle(&click_at(25, 0)), None);
        assert_eq!(chip.handle(&press(KeyCode::Enter)), None);
        chip.focused = true;
        assert_eq!(
            chip.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Pressed)
        );
    }
}
