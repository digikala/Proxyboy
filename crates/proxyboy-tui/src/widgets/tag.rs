//! `Tag` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/tag.rs`: the
//! mark of a flow that a rule touched, and of the verb that is active. The only solid
//! lime in the app: `bg-signal text-on-signal font-semibold`, padded a column each side.
//! The three type sizes of the app are one size here.

use ratatui::text::Span;

use crate::theme::Theme;

pub fn tag(text: &str, theme: &Theme) -> Span<'static> {
    Span::styled(format!(" {text} "), theme.tag())
}

/// The columns a tag takes.
pub fn tag_width(text: &str) -> u16 {
    (super::width(text) + 2) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};
    use ratatui::layout::Rect;
    use ratatui::text::Line;
    use ratatui::widgets::Paragraph;

    #[test]
    fn tags_of_the_three_verbs() {
        let t = theme();
        let out = render(30, 1, |f| {
            let line = Line::from(vec![
                tag("mock", &t),
                " ".into(),
                tag("redirect", &t),
                " ".into(),
                tag("script", &t),
            ]);
            f.render_widget(Paragraph::new(line), Rect::new(0, 0, 30, 1));
        });
        assert_eq!(tag_width("mock"), 6);
        insta::assert_snapshot!(out);
    }
}
