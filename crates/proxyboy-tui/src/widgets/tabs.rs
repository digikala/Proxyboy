//! `Tabs` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/tabs.rs`.
//! `Underline` is the row of an inspector's main tabs; `Plain` the smaller row of what a
//! tab holds (headers, body, raw).
//!
//! The chosen tab is `font-semibold text-fg`, the others `text-faint`. `Underline`
//! marks the chosen tab with a `border-signal-dot` rule on a second row when it is
//! given two; `Plain` is one row. The gaps are the app's (`gap-[18px]`, `gap-3.5`) in
//! columns: three and two.
//!
//! The row is one stop in the focus order, as the app's with `arrows`: Left and Right
//! move the choice along the row, wrapping, and a click chooses any tab. Both answer
//! `Selected(i)`. While it has the focus the chosen tab is drawn in wire.

use crossterm::event::{Event, KeyCode};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{click, key, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabsVariant {
    Underline,
    #[default]
    Plain,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tabs {
    pub tabs: Vec<String>,
    /// The chosen tab, if any is.
    pub value: Option<usize>,
    pub variant: TabsVariant,
    /// What this row selects (`aria-label` of the tablist), for the hint bar.
    pub label: Option<String>,
    pub focused: bool,
    hits: Vec<Hit>,
}

pub fn tabs(tabs: Vec<String>, value: Option<usize>) -> Tabs {
    let hits = vec![Hit::default(); tabs.len()];
    Tabs {
        tabs,
        value,
        variant: TabsVariant::default(),
        label: None,
        focused: false,
        hits,
    }
}

/// The tab after (or before) `at` among `count`, wrapping.
fn step(at: usize, count: usize, forward: bool) -> usize {
    if forward {
        (at + 1) % count
    } else {
        (at + count - 1) % count
    }
}

impl Tabs {
    pub fn variant(mut self, variant: TabsVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    fn gap(&self) -> u16 {
        match self.variant {
            TabsVariant::Underline => 3,
            TabsVariant::Plain => 2,
        }
    }

    /// The rows it wants: two for the underline, one otherwise.
    pub fn height(&self) -> u16 {
        match self.variant {
            TabsVariant::Underline => 2,
            TabsVariant::Plain => 1,
        }
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let mut spans = Vec::new();
        let mut under = Vec::new();
        let mut x = area.x;
        for (i, (label, hit)) in self.tabs.iter().zip(&self.hits).enumerate() {
            if i > 0 {
                let gap = self.gap().min(area.right().saturating_sub(x));
                spans.push(Span::raw(" ".repeat(gap as usize)));
                under.push(Span::raw(" ".repeat(gap as usize)));
                x += gap;
            }
            let room = area.right().saturating_sub(x) as usize;
            if room == 0 {
                hit.set(Rect::default());
                continue;
            }
            let text = truncate(label, room);
            let w = width(&text);
            hit.set(Rect::new(
                x,
                area.y,
                w as u16,
                area.height.min(self.height()),
            ));
            x += w as u16;
            let on = self.value == Some(i);
            let style = if on && self.focused {
                Style::new().fg(theme.wire).add_modifier(Modifier::BOLD)
            } else if on {
                theme.text().add_modifier(Modifier::BOLD)
            } else {
                theme.dim_text()
            };
            spans.push(Span::styled(text, style));
            let rule = if on { "─".repeat(w) } else { " ".repeat(w) };
            under.push(Span::styled(rule, Style::new().fg(theme.signal_dot)));
        }
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(area.x, area.y, area.width, 1),
        );
        if self.variant == TabsVariant::Underline && area.height >= 2 {
            f.render_widget(
                Paragraph::new(Line::from(under)),
                Rect::new(area.x, area.y + 1, area.width, 1),
            );
        }
    }

    /// `Selected(i)` when a tab was chosen; `value` holds it.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if let Some(at) = click(event) {
            let i = self.hits.iter().position(|h| h.contains(at))?;
            self.value = Some(i);
            return Some(WidgetEvent::Selected(i));
        }
        if !self.focused || self.tabs.is_empty() {
            return None;
        }
        let forward = match key(event)?.code {
            KeyCode::Right => true,
            KeyCode::Left => false,
            _ => return None,
        };
        let next = step(self.value.unwrap_or(0), self.tabs.len(), forward);
        self.value = Some(next);
        Some(WidgetEvent::Selected(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};

    fn inspector() -> Tabs {
        tabs(
            ["Summary", "Request", "Response", "Cookies", "Auth"]
                .map(String::from)
                .to_vec(),
            Some(1),
        )
        .variant(TabsVariant::Underline)
    }

    fn parts() -> Tabs {
        tabs(
            ["headers", "body", "raw"].map(String::from).to_vec(),
            Some(0),
        )
    }

    #[test]
    fn underline_and_plain_rows() {
        let t = theme();
        let a = inspector();
        let b = parts().focused(true);
        let out = render(50, 4, |f| {
            a.draw(f, Rect::new(0, 0, 50, 2), &t);
            b.draw(f, Rect::new(0, 2, 50, 1), &t);
            a.draw(f, Rect::new(0, 3, 24, 1), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn arrows_wrap_and_clicks_choose() {
        let t = theme();
        let mut row = parts();
        render(30, 1, |f| row.draw(f, Rect::new(0, 0, 30, 1), &t));
        assert_eq!(row.handle(&press(KeyCode::Left)), None);
        row.focused = true;
        assert_eq!(
            row.handle(&press(KeyCode::Left)),
            Some(WidgetEvent::Selected(2))
        );
        assert_eq!(
            row.handle(&press(KeyCode::Right)),
            Some(WidgetEvent::Selected(0))
        );
        // `headers  body  raw`: body from column 9.
        assert_eq!(row.handle(&click_at(10, 0)), Some(WidgetEvent::Selected(1)));
        assert_eq!(row.value, Some(1));
        assert_eq!(row.handle(&click_at(8, 0)), None);
        assert_eq!(step(2, 3, true), 0);
        assert_eq!(step(0, 3, false), 2);
    }
}
