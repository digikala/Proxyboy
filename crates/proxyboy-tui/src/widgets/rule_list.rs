//! `RuleList` and `RuleRow` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/rule_list.rs`.
//!
//! `RuleList` is the left column of a tool's screen: its title, the switch for the
//! whole tool, New, one line on what the tool does, then its rules as `RuleRow`s. With
//! the tool switched off the rules dim, since none of them applies.
//!
//! A `RuleRow` is a `border-line` rule and two lines: the rule's switch, what it matches
//! (fg while on, else muted; bold when selected) and `→` where it sends it, with how
//! often it applied at the right (`off` while off, `text-faint` unless the owner gives
//! another style, as Exposed ports does for "not open" in err). The selected row is
//! `bg-select`.
//!
//! Keys, while the rows have the focus: Up, Down, `j`, `k`, `g`, `G`, Home and End
//! choose a rule (the app opens a rule on a click; here moving is choosing, as in the
//! flow list), Space switches the chosen one, Enter chooses it again. The mouse: a click
//! on a row's switch switches it, on the rest of the row chooses it; the wheel scrolls.
//! The header's switch and New answer to clicks and, when the owner focuses them, to
//! Enter and Space. Ctrl+N is the screen's key, not the list's.

use std::cell::Cell;

use crossterm::event::{Event, KeyCode, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::button::{button, Button};
use super::reveal::nearest;
use super::switch::{switch, Switch, TRACK};
use super::{click, cols, key, rows, truncate, width, wrap, Hit, WidgetEvent};
use crate::theme::Theme;

/// What happened in a rule list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleListEvent {
    /// The tool's switch flipped; the new position.
    Enabled(bool),
    /// New was pressed.
    New,
    /// A rule was chosen.
    Select(usize),
    /// A rule's switch flipped; `rows[i].on` holds the new position.
    Toggle(usize),
}

/// The rows a rule row takes: its rule and two lines.
pub const ROW_HEIGHT: u16 = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct RuleRow {
    /// Names the rule, e.g. "Mock GET api.example.com/v1/home": the switch's tooltip,
    /// for the hint bar.
    pub label: String,
    pub on: bool,
    pub matches: String,
    pub target: String,
    /// How often the rule applied, or its state; "off" is shown while off.
    pub count: Option<String>,
    /// The count's style, when not `text-faint`.
    pub count_style: Option<Style>,
    /// The count's tooltip ("Port 3000 is already in use"), for the hint bar.
    pub count_title: Option<String>,
    switch_hit: Hit,
    row_hit: Hit,
}

pub fn rule_row(
    label: impl Into<String>,
    on: bool,
    matches: impl Into<String>,
    target: impl Into<String>,
) -> RuleRow {
    RuleRow {
        label: label.into(),
        on,
        matches: matches.into(),
        target: target.into(),
        count: None,
        count_style: None,
        count_title: None,
        switch_hit: Hit::default(),
        row_hit: Hit::default(),
    }
}

impl RuleRow {
    pub fn count(mut self, count: impl Into<String>) -> Self {
        self.count = Some(count.into());
        self
    }

    pub fn count_style(mut self, style: Style) -> Self {
        self.count_style = Some(style);
        self
    }

    pub fn count_title(mut self, title: impl Into<String>) -> Self {
        self.count_title = Some(title.into());
        self
    }

    /// Draws the row in `area` (three rows). `dim` is the tool switched off.
    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme, selected: bool, dim: bool) {
        self.row_hit.set(area);
        if area.height == 0 || area.width < 8 {
            self.switch_hit.set(Rect::default());
            return;
        }
        let fade = if dim {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        // `border-t border-line`
        f.render_widget(
            Paragraph::new("─".repeat(area.width as usize)).style(theme.border()),
            rows(area, 0, 1),
        );
        let body = rows(area, 1, ROW_HEIGHT - 1);
        if selected {
            f.buffer_mut().set_style(body, theme.selected_row());
        }
        if body.height == 0 {
            self.switch_hit.set(Rect::default());
            return;
        }
        // `px-4 gap-2.5`: a column of air, the switch, a column, the text, the count.
        let switch_area = Rect::new(body.x + 1, body.y, TRACK, 1);
        self.switch_hit.set(switch_area);
        let track = switch(self.on, self.label.clone()).track(theme);
        f.render_widget(
            Paragraph::new(Line::from(track)).style(Style::new().add_modifier(fade)),
            switch_area,
        );
        let count = if self.on {
            self.count.clone()
        } else {
            Some("off".to_string())
        };
        let count_w = count.as_deref().map_or(0, width) as u16;
        let text_x = 1 + TRACK + 1;
        let text_w = body.width.saturating_sub(text_x + 1 + count_w + 1);
        let matches_style = if self.on {
            theme.text()
        } else {
            theme.muted_text()
        };
        let matches_style = if selected {
            matches_style.add_modifier(Modifier::BOLD)
        } else {
            matches_style
        };
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(&self.matches, text_w as usize),
                matches_style.add_modifier(fade),
            )),
            Rect::new(body.x + text_x, body.y, text_w, 1),
        );
        if body.height > 1 {
            // `→` in faint, `mr-1.5`, then the target muted.
            let room = (text_w as usize).saturating_sub(2);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled("→ ", theme.dim_text().add_modifier(fade)),
                    Span::styled(
                        truncate(&self.target, room),
                        theme.muted_text().add_modifier(fade),
                    ),
                ])),
                Rect::new(body.x + text_x, body.y + 1, text_w, 1),
            );
        }
        if let Some(count) = count {
            let style = if self.on {
                self.count_style.unwrap_or(theme.dim_text())
            } else {
                theme.dim_text()
            };
            let x = body.right().saturating_sub(1 + count_w);
            f.render_widget(
                Paragraph::new(Span::styled(count, style.add_modifier(fade))),
                Rect::new(x.max(body.x), body.y, count_w.min(body.width), 1),
            );
        }
    }

    /// `Changed` when its switch was clicked (`on` holds the new position), `Pressed`
    /// when the rest of the row was.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        let at = click(event)?;
        if self.switch_hit.contains(at) {
            self.on = !self.on;
            return Some(WidgetEvent::Changed);
        }
        self.row_hit.contains(at).then_some(WidgetEvent::Pressed)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuleList {
    pub title: String,
    pub description: String,
    /// The tool's switch; `enabled()` is its position.
    pub toggle: Switch,
    pub new: Button,
    pub rows: Vec<RuleRow>,
    pub selected: Option<usize>,
    /// The rows have the focus.
    pub focused: bool,
    /// The first visible row, kept by `draw` so the selected row stays in view.
    offset: Cell<usize>,
    /// How many rows fit at the last draw.
    visible: Cell<usize>,
    rows_area: Hit,
}

pub fn rule_list(
    title: impl Into<String>,
    description: impl Into<String>,
    enabled: bool,
) -> RuleList {
    let title = title.into();
    RuleList {
        toggle: switch(enabled, enabled_label(&title, enabled)),
        title,
        description: description.into(),
        new: button("New").hint("⌘N"),
        rows: Vec::new(),
        selected: None,
        focused: false,
        offset: Cell::new(0),
        visible: Cell::new(0),
        rows_area: Hit::default(),
    }
}

/// The tool switch's tooltip and accessible name.
fn enabled_label(title: &str, enabled: bool) -> String {
    if enabled {
        format!("{title}: on. Switch all of them off")
    } else {
        format!("{title}: off. Switch them on")
    }
}

impl RuleList {
    pub fn rows(mut self, rows: Vec<RuleRow>) -> Self {
        self.rows = rows;
        self
    }

    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn enabled(&self) -> bool {
        self.toggle.on
    }

    pub fn offset(&self) -> usize {
        self.offset.get()
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        // `w-[320px] border-r border-line bg-panel`: the owner gives the width; the
        // border is the splitter's or the frame's.
        f.buffer_mut().set_style(area, theme.panel_style());
        if area.width < 10 || area.height == 0 {
            return;
        }
        // The header: `px-4 gap-2.5`, the title semibold, the switch, New.
        let header = rows(area, 0, 1);
        let new_w = self.new.width();
        let title_w = header.width.saturating_sub(1 + 1 + TRACK + 1 + new_w + 1);
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(&self.title, title_w as usize),
                theme.text().add_modifier(Modifier::BOLD),
            )),
            cols(header, 1, title_w),
        );
        self.toggle
            .draw(f, cols(header, 1 + title_w + 1, TRACK), theme);
        self.new
            .draw(f, cols(header, 1 + title_w + 1 + TRACK + 1, new_w), theme);

        // `px-4 pb-3 text-[12px] text-muted`, wrapped.
        let lines: Vec<Line> = wrap(&self.description, area.width.saturating_sub(2) as usize)
            .into_iter()
            .map(|l| Line::styled(l, theme.muted_text()))
            .collect();
        let description_h = (lines.len() as u16).min(area.height.saturating_sub(1));
        f.render_widget(
            Paragraph::new(lines),
            Rect::new(area.x + 1, area.y + 1, area.width - 2, description_h),
        );

        let list = rows(area, 1 + description_h, area.height);
        self.rows_area.set(list);
        let visible = (list.height / ROW_HEIGHT).max(1) as usize;
        self.visible.set(visible);
        let mut offset = self.offset.get().min(self.rows.len().saturating_sub(1));
        if let Some(selected) = self.selected {
            offset = nearest(offset, visible, selected);
        }
        self.offset.set(offset);
        let dim = !self.enabled();
        for (n, (i, row)) in self.rows.iter().enumerate().skip(offset).enumerate() {
            let y = n as u16 * ROW_HEIGHT;
            if y >= list.height {
                break;
            }
            row.draw(
                f,
                rows(list, y, ROW_HEIGHT),
                theme,
                self.selected == Some(i),
                dim,
            );
        }
        // Rows out of view cannot be clicked.
        for row in self.rows.iter().take(offset) {
            row.row_hit.set(Rect::default());
            row.switch_hit.set(Rect::default());
        }
        for row in self.rows.iter().skip(offset + visible + 1) {
            row.row_hit.set(Rect::default());
            row.switch_hit.set(Rect::default());
        }
    }

    fn choose(&mut self, i: usize) -> Option<RuleListEvent> {
        if self.rows.is_empty() {
            return None;
        }
        let i = i.min(self.rows.len() - 1);
        self.selected = Some(i);
        self.offset
            .set(nearest(self.offset.get(), self.visible.get(), i));
        Some(RuleListEvent::Select(i))
    }

    pub fn handle(&mut self, event: &Event) -> Option<RuleListEvent> {
        if self.toggle.handle(event) == Some(WidgetEvent::Changed) {
            let on = self.toggle.on;
            self.toggle.label = enabled_label(&self.title, on);
            return Some(RuleListEvent::Enabled(on));
        }
        if self.new.handle(event) == Some(WidgetEvent::Pressed) {
            return Some(RuleListEvent::New);
        }
        for (i, row) in self.rows.iter_mut().enumerate() {
            match row.handle(event) {
                Some(WidgetEvent::Changed) => return Some(RuleListEvent::Toggle(i)),
                Some(WidgetEvent::Pressed) => {
                    self.selected = Some(i);
                    return Some(RuleListEvent::Select(i));
                }
                _ => {}
            }
        }
        if let Event::Mouse(mouse) = event {
            if !self
                .rows_area
                .contains(Position::new(mouse.column, mouse.row))
            {
                return None;
            }
            let last = self.rows.len().saturating_sub(self.visible.get());
            match mouse.kind {
                MouseEventKind::ScrollDown => self.offset.set((self.offset.get() + 1).min(last)),
                MouseEventKind::ScrollUp => self.offset.set(self.offset.get().saturating_sub(1)),
                _ => {}
            }
            return None;
        }
        if !self.focused || self.rows.is_empty() {
            return None;
        }
        let key = key(event)?;
        let last = self.rows.len() - 1;
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                self.choose(self.selected.map_or(0, |i| (i + 1).min(last)))
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.choose(self.selected.map_or(0, |i| i.saturating_sub(1)))
            }
            KeyCode::Home | KeyCode::Char('g') => self.choose(0),
            KeyCode::End | KeyCode::Char('G') => self.choose(last),
            KeyCode::Enter => self.selected.and_then(|i| self.choose(i)),
            KeyCode::Char(' ') => {
                let i = self.selected?;
                let row = self.rows.get_mut(i)?;
                row.on = !row.on;
                Some(RuleListEvent::Toggle(i))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};

    fn mocks(enabled: bool) -> RuleList {
        let t = theme();
        rule_list(
            "Mocks",
            "Answer requests with a file instead of the server.",
            enabled,
        )
        .rows(vec![
            rule_row(
                "Mock GET api.example.com/v1/home",
                true,
                "GET api.example.com/v1/home",
                "home.json",
            )
            .count("12"),
            rule_row(
                "Mock POST api.example.com/v1/login",
                true,
                "POST api.example.com/v1/login",
                "login.json",
            )
            .count("not open")
            .count_style(t.err_text())
            .count_title("Port 3000 is already in use"),
            rule_row(
                "Mock * cdn.example.com/*.png",
                false,
                "* cdn.example.com/*.png",
                "images/",
            )
            .count("never"),
        ])
        .selected(Some(0))
    }

    #[test]
    fn a_rule_list_on_and_off() {
        let t = theme();
        let on = mocks(true);
        let off = mocks(false);
        let out = render(80, 14, |f| {
            on.draw(f, Rect::new(0, 0, 38, 14), &t);
            off.draw(f, Rect::new(40, 0, 38, 14), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn a_short_list_scrolls_to_the_selected_rule() {
        let t = theme();
        let list = mocks(true).selected(Some(2));
        let out = render(38, 8, |f| list.draw(f, Rect::new(0, 0, 38, 8), &t));
        insta::assert_snapshot!(out);
        assert!(list.offset() > 0);
    }

    #[test]
    fn keys_and_clicks_choose_switch_and_ask_for_a_new_rule() {
        let t = theme();
        let mut list = mocks(true).focused(true);
        render(38, 14, |f| list.draw(f, Rect::new(0, 0, 38, 14), &t));
        assert_eq!(
            list.handle(&press(KeyCode::Char('j'))),
            Some(RuleListEvent::Select(1))
        );
        assert_eq!(
            list.handle(&press(KeyCode::Char('G'))),
            Some(RuleListEvent::Select(2))
        );
        assert_eq!(
            list.handle(&press(KeyCode::Down)),
            Some(RuleListEvent::Select(2))
        );
        assert_eq!(
            list.handle(&press(KeyCode::Char(' '))),
            Some(RuleListEvent::Toggle(2))
        );
        assert!(list.rows[2].on);
        assert_eq!(
            list.handle(&press(KeyCode::Char('g'))),
            Some(RuleListEvent::Select(0))
        );

        // Header: title, the switch, New. Description on rows 1 and 2, the first rule
        // from row 3 (its rule) with its switch on row 4.
        render(38, 14, |f| list.draw(f, Rect::new(0, 0, 38, 14), &t));
        let toggle_x = 38 - 1 - list.new.width() - 1 - TRACK;
        assert_eq!(
            list.handle(&click_at(toggle_x + 1, 0)),
            Some(RuleListEvent::Enabled(false))
        );
        assert_eq!(list.toggle.label, "Mocks: off. Switch them on");
        assert_eq!(list.handle(&click_at(36, 0)), Some(RuleListEvent::New));
        assert_eq!(list.handle(&click_at(2, 4)), Some(RuleListEvent::Toggle(0)));
        assert!(!list.rows[0].on);
        assert_eq!(
            list.handle(&click_at(10, 8)),
            Some(RuleListEvent::Select(1))
        );
        assert_eq!(list.selected, Some(1));
    }
}
