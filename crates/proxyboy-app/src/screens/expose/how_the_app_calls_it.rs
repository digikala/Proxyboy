//! `HowTheAppCallsIt` of `src/features/expose/HowTheAppCallsIt.tsx`: for an any-host
//! port, how an app puts the port in front of its URLs, with this Mac's address.

use gpui::{div, prelude::*, px, AnyElement, Div};

use super::{line, paragraph, Span};
use crate::assets;
use crate::theme::Tokens;
use crate::widgets::caption::caption;
use proxyboy_logic::expose_parts::TRACE_PATH;
use proxyboy_logic::pairing::endpoint_url;
use proxyboy_logic::platform::THIS_MACHINE;

/// The artboard's examples: what the app wants, and the part of it that follows the port.
const CALLS: [(&str, &str); 3] = [
    (
        "https://api.shop.test/v1/users?page=2",
        "https://api.shop.test/v1/users?page=2",
    ),
    ("the same, in short", "api.shop.test/v1/users?page=2"),
    (
        "http://legacy.shop.test/ping",
        "http://legacy.shop.test/ping",
    ),
];

/// `GRID`: `grid grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)] items-center gap-x-4 px-3.5`.
fn grid() -> Div {
    div().flex().items_center().gap_x(px(16.)).px(px(14.))
}

fn cell(fr: f32) -> Div {
    div()
        .min_w_0()
        .flex_grow(fr)
        .flex_shrink(1.)
        .flex_basis(px(0.))
}

/// The section and the notes under it: two siblings in the editor, as the fragment.
pub fn how_the_app_calls_it(mac: &str, port: u16, t: &Tokens) -> Vec<AnyElement> {
    let endpoint = endpoint_url(mac, port);
    let rows = CALLS.iter().enumerate().map(|(i, (wants, rest))| {
        // `min-h-10 border-b border-raised py-1.5 font-mono text-[12px] last:border-b-0`
        grid()
            .min_h(px(40.))
            .py(px(6.))
            .font_family(assets::MONO)
            .text_size(px(12.))
            .when(i + 1 < CALLS.len(), |this| {
                this.border_b_1().border_color(t.raised)
            })
            .child(cell(0.8).text_color(t.muted).child(*wants))
            .child(cell(1.2).child(paragraph(vec![
                Span::mono(format!("{endpoint}/"), t.signal_fg).bold(),
                Span::mono(*rest, t.fg),
            ])))
    });
    let section = div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(8.))
        .child(caption("How the app calls it"))
        .child(
            // `overflow-x-auto rounded-lg border border-line bg-panel`, the table
            // `min-w-[560px]`
            div()
                .id("expose-how-table")
                .overflow_x_scroll()
                .rounded(px(8.))
                .border_1()
                .border_color(t.line)
                .bg(t.panel)
                .child(
                    div()
                        .min_w(px(560.))
                        .child(
                            grid()
                                .h(px(30.))
                                .border_b_1()
                                .border_color(t.line)
                                .child(cell(0.8).child(caption("The app wants")))
                                .child(cell(1.2).child(caption("It sends"))),
                        )
                        .children(rows),
                ),
        )
        .child(line(
            12.,
            t.muted,
            "One line in the app: put the lime part in front of the original URL. Capture lists each call under its real server, and mocks, redirects and scripts written for the real URL still apply.",
        ));

    // `<ul className="flex list-disc flex-col gap-1.5 pl-4 text-[12px] text-muted">`
    let item = |content: AnyElement| {
        div()
            .relative()
            .min_w_0()
            .child(
                // The disc marker, outside the item as `list-disc` puts it.
                div().absolute().left(px(-12.)).top_0().child("•"),
            )
            .child(content)
    };
    let list = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .pl(px(16.))
        .text_size(px(12.))
        .text_color(t.muted)
        .child(item(
            div()
                .child("Redirects and cookies come back in the port's terms, so the app stays on the port.")
                .into_any_element(),
        ))
        .child(item(
            div()
                .child(paragraph(vec![
                    Span::plain("Trace lines go to "),
                    Span::mono(format!("{endpoint}{TRACE_PATH}"), t.fg),
                ]))
                .into_any_element(),
        ))
        .child(item(
            div()
                .child(format!(
                    "The app needs permission for plain HTTP to {THIS_MACHINE}. Exposed ports do not carry WebSockets."
                ))
                .into_any_element(),
        ));
    vec![section.into_any_element(), list.into_any_element()]
}
