//! `Dialog` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/dialog.rs`:
//! a modal over a `bg-scrim`, `p-6` from the frame's edges, `rounded-[10px] border
//! border-strong bg-menu`, `width` (880px by default, 88 columns here) but never wider
//! than the frame allows, a title row with a Close control, the body, and an optional
//! footer row of buttons.
//!
//! The scrim dims what is behind (there is no translucency in a terminal). The dialog
//! is the one popup of D5 while it is open: the frame draws it last and gives it every
//! key. Escape, a press of any button on the scrim and the Close control answer
//! `Cancelled`, the TSX's `onClose`; the owner stops drawing it and gives the focus
//! back to what had it. Enter is the focused footer button's, not "confirm the dialog";
//! Tab, Shift+Tab and the arrows walk the footer.
//!
//! The Close control is the app's `x` icon button; with no icons it is an `x` at the
//! right of the title row ("Close" is its name in the hint bar).

use crossterm::event::{Event, KeyCode, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;

use super::button::ButtonRow;
use super::{key, truncate, Hit, WidgetEvent};
use crate::theme::Theme;

/// The app's 880px, in columns.
pub const WIDTH: u16 = 88;

/// `p-6`: the room left between the dialog and the frame's edges.
const MARGIN_X: u16 = 2;
const MARGIN_Y: u16 = 1;

/// The Close control's name, for the hint bar.
pub const CLOSE: &str = "Close";

#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub title: String,
    pub width: u16,
    /// The rows the body wants; the dialog is as tall as that allows, never taller than
    /// the frame (`max-h-full`, the body scrolling is the owner's).
    pub body_height: u16,
    pub footer: Option<ButtonRow>,
    surface: Hit,
    close: Hit,
}

/// The body is drawn by the owner in the rectangle `draw` returns.
pub fn dialog(title: impl Into<String>) -> Dialog {
    Dialog {
        title: title.into(),
        width: WIDTH,
        body_height: 10,
        footer: None,
        surface: Hit::default(),
        close: Hit::default(),
    }
}

impl Dialog {
    pub fn width(mut self, width: u16) -> Self {
        self.width = width;
        self
    }

    pub fn body_height(mut self, rows: u16) -> Self {
        self.body_height = rows;
        self
    }

    /// The footer row (`border-t border-line px-4 py-2.5`), e.g. a Close button pushed
    /// right.
    pub fn footer(mut self, footer: ButtonRow) -> Self {
        self.footer = Some(footer);
        self
    }

    /// The dialog's rectangle in `area` (the whole frame), centred.
    pub fn rect(&self, area: Rect) -> Rect {
        let room_w = area.width.saturating_sub(2 * MARGIN_X);
        let room_h = area.height.saturating_sub(2 * MARGIN_Y);
        // Border, title, rule, body, then rule and footer when there is one, border.
        let chrome = 4 + if self.footer.is_some() { 2 } else { 0 };
        let w = self.width.min(room_w);
        let h = self.body_height.saturating_add(chrome).min(room_h);
        Rect::new(
            area.x + (area.width - w) / 2,
            area.y + (area.height - h) / 2,
            w,
            h,
        )
    }

    /// Dims the frame, draws the dialog over it and returns the body's rectangle.
    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        // `bg-scrim`: what is behind steps back.
        f.buffer_mut()
            .set_style(area, Style::new().add_modifier(Modifier::DIM));
        let rect = self.rect(area);
        self.surface.set(rect);
        if rect.width < 6 || rect.height < 4 {
            self.close.set(Rect::default());
            return Rect::new(rect.x, rect.y, 0, 0);
        }
        f.render_widget(Clear, rect);
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.strong_border().bg(theme.menu))
            .style(theme.menu_style());
        let inner = block.inner(rect);
        f.render_widget(block, rect);

        // The title row: `pl-4` the title, semibold; `pr-2` the Close control.
        let title_row = Rect::new(inner.x, inner.y, inner.width, 1);
        let room = (inner.width as usize).saturating_sub(4);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" "),
                Span::styled(
                    truncate(&self.title, room),
                    theme.text().add_modifier(Modifier::BOLD),
                ),
            ])),
            title_row,
        );
        let close = Rect::new(title_row.right().saturating_sub(3), title_row.y, 3, 1);
        self.close.set(close);
        f.render_widget(
            Paragraph::new(Span::styled(" x ", theme.muted_text())),
            close,
        );

        let mut bottom = inner.bottom();
        if let Some(footer) = &self.footer {
            if inner.height >= 4 {
                bottom -= 2;
                rule(f, Rect::new(rect.x, bottom, rect.width, 1), theme);
                // `px-4`
                let row = Rect::new(inner.x + 1, bottom + 1, inner.width.saturating_sub(2), 1);
                footer.draw(f, row, theme);
            }
        }
        if inner.height >= 2 {
            rule(f, Rect::new(rect.x, inner.y + 1, rect.width, 1), theme);
        }
        let top = (inner.y + 2).min(bottom);
        Rect::new(inner.x, top, inner.width, bottom - top)
    }

    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if let Event::Mouse(mouse) = event {
            if let MouseEventKind::Down(_) = mouse.kind {
                let at = Position::new(mouse.column, mouse.row);
                // `onMouseDown={onClose}` on the scrim, with any button.
                if !self.surface.contains(at) || self.close.contains(at) {
                    return Some(WidgetEvent::Cancelled);
                }
            }
        }
        if let Some(footer) = &mut self.footer {
            if let Some(event) = footer.handle(event) {
                return Some(event);
            }
        }
        let key = key(event)?;
        (key.code == KeyCode::Esc).then_some(WidgetEvent::Cancelled)
    }
}

/// A `border-line` rule across the dialog, joined to its border.
fn rule(f: &mut Frame, area: Rect, theme: &Theme) {
    if area.width < 2 {
        return;
    }
    let line = Line::from(vec![
        Span::styled("├", theme.strong_border().bg(theme.menu)),
        Span::styled(
            "─".repeat(area.width as usize - 2),
            theme.border().bg(theme.menu),
        ),
        Span::styled("┤", theme.strong_border().bg(theme.menu)),
    ]);
    f.render_widget(Paragraph::new(line), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::button::{button, ButtonVariant};
    use crate::widgets::test::{click_at, press, render, theme};
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent};

    fn update_dialog() -> Dialog {
        dialog("Software update").width(50).body_height(3).footer(
            ButtonRow::new(vec![
                button("Open another").variant(ButtonVariant::Ghost),
                button("Close"),
            ])
            .right_aligned(true)
            .focus(Some(1)),
        )
    }

    #[test]
    fn a_dialog_over_a_dimmed_page() {
        let t = theme();
        let d = update_dialog();
        let out = render(60, 14, |f| {
            f.render_widget(Paragraph::new("behind the dialog\n".repeat(14)), f.area());
            let body = d.draw(f, f.area(), &t);
            f.render_widget(
                Paragraph::new(" Proxyboy 1.1.1 is the latest version."),
                body,
            );
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn a_small_frame_squeezes_it() {
        let t = theme();
        let d = dialog("A title far too long for the room the frame leaves").body_height(20);
        let out = render(30, 8, |f| {
            d.draw(f, f.area(), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn escape_the_scrim_and_close_cancel_it() {
        let t = theme();
        let mut d = update_dialog();
        render(60, 14, |f| {
            d.draw(f, f.area(), &t);
        });
        let r = d.rect(Rect::new(0, 0, 60, 14));
        assert_eq!(d.handle(&press(KeyCode::Esc)), Some(WidgetEvent::Cancelled));
        assert_eq!(d.handle(&click_at(0, 0)), Some(WidgetEvent::Cancelled));
        let right = Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(d.handle(&right), Some(WidgetEvent::Cancelled));
        // The `x` at the right of the title row.
        assert_eq!(
            d.handle(&click_at(r.right() - 3, r.y + 1)),
            Some(WidgetEvent::Cancelled)
        );
        // Inside, on nothing: stays open.
        assert_eq!(d.handle(&click_at(r.x + 2, r.y + 3)), None);
        // Enter is the focused footer button's.
        assert_eq!(
            d.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Selected(1))
        );
        assert_eq!(d.handle(&press(KeyCode::Tab)), Some(WidgetEvent::Changed));
        assert_eq!(
            d.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Selected(0))
        );
    }
}
