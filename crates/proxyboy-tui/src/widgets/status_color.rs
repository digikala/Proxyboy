//! `statusColor` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/status_color.rs`: 2xx in the signal colour, 3xx in
//! wire, 4xx and 5xx called out in weight; nothing final yet (1xx, none) steps back.
//! The classes are `theme::status_class`; this is the span a table cell shows.

use ratatui::style::Style;
use ratatui::text::Span;

use crate::theme::Theme;

pub fn status_color(status: Option<u16>, theme: &Theme) -> Style {
    theme.status(status)
}

/// The status as a cell: the number, or `-` while there is none.
pub fn status_span(status: Option<u16>, theme: &Theme) -> Span<'static> {
    let text = status.map_or("-".to_string(), |s| s.to_string());
    Span::styled(text, status_color(status, theme))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{status_class, StatusClass};
    use crate::widgets::test::{render, theme};
    use ratatui::layout::Rect;
    use ratatui::text::Line;
    use ratatui::widgets::Paragraph;

    #[test]
    fn statuses_by_class() {
        assert_eq!(status_class(None), StatusClass::Pending);
        assert_eq!(status_class(Some(101)), StatusClass::Pending);
        assert_eq!(status_class(Some(200)), StatusClass::Success);
        assert_eq!(status_class(Some(301)), StatusClass::Redirect);
        assert_eq!(status_class(Some(404)), StatusClass::ClientError);
        assert_eq!(status_class(Some(500)), StatusClass::ServerError);
    }

    #[test]
    fn a_row_of_statuses() {
        let t = theme();
        let out = render(24, 1, |f| {
            let mut spans = Vec::new();
            for status in [None, Some(101), Some(200), Some(301), Some(404), Some(500)] {
                spans.push(status_span(status, &t));
                spans.push(" ".into());
            }
            f.render_widget(Paragraph::new(Line::from(spans)), Rect::new(0, 0, 24, 1));
        });
        insta::assert_snapshot!(out);
    }
}
