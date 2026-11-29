//! `LastFlows` of `src/features/rules/LastFlows.tsx`: the right rail of a rule's screen,
//! the last flows the rule touched. Each opens in capture.

use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, Entity, MouseButton, Role, SharedString, Window};
use proxyboy_core::FlowSummary;

use crate::assets;
use crate::model::ui::Ui;
use crate::theme::ActiveTokens as _;
use crate::widgets::caption::caption;
use crate::widgets::focus_ring;
use crate::widgets::reveal::stop;
use crate::widgets::tag::tag;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::format::format_duration;

type Middle = Rc<dyn Fn(&FlowSummary) -> SharedString>;

#[derive(IntoElement)]
pub struct LastFlows {
    caption: SharedString,
    flows: Vec<FlowSummary>,
    middle: Middle,
    /// A note that ends in a tag: its words, and the tag.
    tagged: Option<(SharedString, SharedString)>,
    ui: Entity<Ui>,
}

/// `caption`: "Last answered", "Last sent elsewhere". `flows`: the rule's newest flows,
/// newest first (`RuleStat::last`). `middle`: what stands between a flow's number and
/// its duration: when it happened, or its path.
pub fn last_flows(
    caption: impl Into<SharedString>,
    flows: Vec<FlowSummary>,
    middle: impl Fn(&FlowSummary) -> SharedString + 'static,
    ui: &Entity<Ui>,
) -> LastFlows {
    LastFlows {
        caption: caption.into(),
        flows,
        middle: Rc::new(middle),
        tagged: None,
        ui: ui.clone(),
    }
}

impl LastFlows {
    /// The note as React writes it, a sentence with the tool's tag right after its last
    /// word (`Each one opens in capture, tagged <Tag>mock</Tag>`): the tag flows inline,
    /// on the last line of the sentence when it fits there.
    pub fn note_tagged(
        mut self,
        sentence: impl Into<SharedString>,
        tag: impl Into<SharedString>,
    ) -> Self {
        self.tagged = Some((sentence.into(), tag.into()));
        self
    }
}

/// Words that wrap as text does, as flex items one space apart, followed by `last`.
fn flowing(sentence: &str, last: AnyElement, window: &Window) -> gpui::Div {
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&gpui::font(assets::SANS));
    let space = text_system
        .advance(font_id, px(12.), ' ')
        .map_or(px(3.), |size| size.width);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(space)
        .children(
            sentence
                .split_whitespace()
                .map(|word| div().child(word.to_string()).into_any_element()),
        )
        .child(div().debug_selector(|| "note-tag".into()).child(last))
}

impl RenderOnce for LastFlows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let note = self.tagged.map(|(sentence, verb)| {
            flowing(&sentence, tag(verb).into_any_element(), window).into_any_element()
        });
        let empty = self.flows.is_empty();
        let ring = focus_ring(&t);
        let rows = self.flows.into_iter().map(|flow| {
            let ui = self.ui.clone();
            let id = flow.id;
            let strong = t.strong;
            // `grid h-[30px] grid-cols-[40px_minmax(0,1fr)_auto] items-center gap-x-2.5
            // rounded-[5px] border border-line bg-panel px-2.5 text-left font-mono
            // text-[12px] hover:border-strong`
            stop(
                div()
                    .id(SharedString::from(format!("last-flow-{id}")))
                    .role(Role::Button)
                    .focus_visible({
                        let ring = ring.clone();
                        move |s| s.shadow(ring)
                    })
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(30.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(t.line)
                    .hover(move |s| s.border_color(strong))
                    .bg(t.panel)
                    .px(px(10.))
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .tooltip(tooltip(format!("Open flow #{id} in capture")))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| ui.update(cx, |ui, cx| ui.open_flow(id, cx)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(40.))
                            .text_color(t.faint)
                            .child(id.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child((self.middle)(&flow)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.muted)
                            .child(format_duration(flow.duration_ms)),
                    ),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(caption(self.caption).pb(px(2.)))
            .when(empty, |this| {
                this.child(
                    div()
                        .font_family(assets::MONO)
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child("none among the captured flows"),
                )
            })
            .children(rows)
            .when_some(note, |this, note| {
                let note = div().debug_selector(|| "note".into()).child(note);
                this.child(
                    div()
                        .mt(px(4.))
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(note),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, TestAppContext};

    struct Rail {
        ui: Entity<Ui>,
        width: f32,
    }

    impl Render for Rail {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(self.width)).child(
                last_flows("Last sent elsewhere", Vec::new(), |_| "".into(), &self.ui).note_tagged(
                    "Capture lists them under the address the app asked for, tagged",
                    "redirect",
                ),
            )
        }
    }

    #[gpui::test]
    fn the_tag_flows_after_the_last_word(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
        });
        let ui = cx.new(crate::model::ui::Ui::new);
        let (rail, cx) = cx.add_window_view(|_, _| Rail { ui, width: 300. });
        cx.run_until_parked();
        let note = cx.debug_bounds("note").unwrap();
        let tag = cx.debug_bounds("note-tag").unwrap();
        // The sentence wraps in 300px; the tag is on its last line, not one of its own,
        // and right of the line's start.
        assert!(note.size.height > tag.size.height * 1.5);
        assert!(tag.top() > note.top() + tag.size.height && tag.bottom() <= note.bottom());
        assert!(tag.left() > note.left() + px(20.));
        let _ = rail;
    }
}
