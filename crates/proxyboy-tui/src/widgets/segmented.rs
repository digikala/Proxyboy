//! `Segmented` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/segmented.rs`: one of a few, side by side. The
//! chosen segment is inverted against the page (`bg-fg font-semibold text-bg`), the
//! others muted, a disabled one dimmed (`opacity-40`).
//!
//! One row: `[ Right │ Bottom │ Hidden ]`, the brackets and bars `border-strong`, the
//! brackets wire while it has the focus. In the app each segment is a button of its own
//! in the tab order; here the group is one stop and Left and Right choose the segment
//! beside the chosen one, skipping disabled ones, as a radio group does. A click on an
//! enabled segment chooses it. Both answer `Selected(i)`.

use crossterm::event::{Event, KeyCode};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{click, key, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentedOption {
    pub label: String,
    pub disabled: bool,
}

impl SegmentedOption {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segmented {
    pub options: Vec<SegmentedOption>,
    /// The chosen segment.
    pub value: usize,
    /// What is being chosen (`aria-label`), for the hint bar.
    pub label: String,
    pub small: bool,
    pub focused: bool,
    hits: Vec<Hit>,
}

pub fn segmented(
    options: Vec<SegmentedOption>,
    value: usize,
    label: impl Into<String>,
) -> Segmented {
    let hits = vec![Hit::default(); options.len()];
    Segmented {
        options,
        value,
        label: label.into(),
        small: false,
        focused: false,
        hits,
    }
}

impl Segmented {
    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Brackets, a column of padding each side of every label (`px-3`), a bar between.
    pub fn width(&self) -> u16 {
        let labels: usize = self.options.iter().map(|o| width(&o.label) + 2).sum();
        let bars = self.options.len().saturating_sub(1);
        (2 + labels + bars) as u16
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let border = Style::new().fg(if self.focused {
            theme.wire
        } else {
            theme.strong
        });
        let bar = theme.strong_border();
        let right = area.right();
        let mut x = area.x;
        let mut spans = vec![Span::styled("[", border)];
        x += 1;
        for (i, (option, hit)) in self.options.iter().zip(&self.hits).enumerate() {
            if i > 0 {
                spans.push(Span::styled("│", bar));
                x += 1;
            }
            // The closing bracket keeps its column.
            let room = right.saturating_sub(x + 1) as usize;
            if room < 3 {
                hit.set(Rect::default());
                continue;
            }
            let text = format!(" {} ", truncate(&option.label, room - 2));
            let w = width(&text) as u16;
            hit.set(Rect::new(x, area.y, w, 1));
            x += w;
            let style = if i == self.value {
                Style::new()
                    .fg(theme.bg)
                    .bg(theme.fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                theme.muted_text()
            };
            let style = if option.disabled {
                style.add_modifier(Modifier::DIM)
            } else {
                style
            };
            spans.push(Span::styled(text, style));
        }
        spans.push(Span::styled("]", border));
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(area.x, area.y, area.width, 1),
        );
    }

    /// The enabled segment after (or before) the chosen one, if any.
    fn step(&self, forward: bool) -> Option<usize> {
        let count = self.options.len();
        let mut at = self.value;
        for _ in 0..count {
            at = if forward {
                at.checked_add(1).filter(|&i| i < count)?
            } else {
                at.checked_sub(1)?
            };
            if !self.options[at].disabled {
                return Some(at);
            }
        }
        None
    }

    /// `Selected(i)` when a segment was chosen; `value` holds it.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if let Some(at) = click(event) {
            let i = self.hits.iter().position(|h| h.contains(at))?;
            if self.options.get(i).is_none_or(|o| o.disabled) {
                return None;
            }
            self.value = i;
            return Some(WidgetEvent::Selected(i));
        }
        if !self.focused {
            return None;
        }
        let next = match key(event)?.code {
            KeyCode::Right => self.step(true)?,
            KeyCode::Left => self.step(false)?,
            _ => return None,
        };
        self.value = next;
        Some(WidgetEvent::Selected(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};

    fn layout() -> Segmented {
        segmented(
            vec![
                SegmentedOption::new("Right"),
                SegmentedOption::new("Bottom"),
                SegmentedOption::new("Hidden").disabled(true),
            ],
            0,
            "Where the inspector goes",
        )
    }

    #[test]
    fn segments_chosen_disabled_focused_and_clipped() {
        let t = theme();
        let a = layout();
        let b = segmented(
            vec![
                SegmentedOption::new("All"),
                SegmentedOption::new("HTTP"),
                SegmentedOption::new("WebSocket"),
            ],
            2,
            "Which flows",
        )
        .small(true)
        .focused(true);
        let out = render(30, 3, |f| {
            a.draw(f, Rect::new(0, 0, 30, 1), &t);
            b.draw(f, Rect::new(0, 1, 30, 1), &t);
            b.draw(f, Rect::new(0, 2, 18, 1), &t);
        });
        assert_eq!(a.width(), 27);
        insta::assert_snapshot!(out);
    }

    #[test]
    fn arrows_and_clicks_choose_skipping_disabled_segments() {
        let t = theme();
        let mut s = layout();
        render(30, 1, |f| s.draw(f, Rect::new(0, 0, 30, 1), &t));
        assert_eq!(s.handle(&press(KeyCode::Right)), None);
        s.focused = true;
        assert_eq!(
            s.handle(&press(KeyCode::Right)),
            Some(WidgetEvent::Selected(1))
        );
        // Hidden is disabled and last: nothing further right.
        assert_eq!(s.handle(&press(KeyCode::Right)), None);
        assert_eq!(
            s.handle(&press(KeyCode::Left)),
            Some(WidgetEvent::Selected(0))
        );
        assert_eq!(s.handle(&press(KeyCode::Left)), None);
        // `[ Right │ Bottom │ Hidden ]`: Bottom from column 9, Hidden from 18.
        assert_eq!(s.handle(&click_at(10, 0)), Some(WidgetEvent::Selected(1)));
        assert_eq!(s.value, 1);
        assert_eq!(s.handle(&click_at(20, 0)), None);
        assert_eq!(s.value, 1);
    }
}
