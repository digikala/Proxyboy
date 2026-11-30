//! `ScriptReference` of `src/features/scripting/ScriptReference.tsx`: the right rail of
//! Scripting, what a script gets to change and what it cannot do.

use gpui::{div, prelude::*, px, relative, FontWeight};

use crate::assets;
use crate::theme::Tokens;
use crate::widgets::caption::caption;
use crate::widgets::card::card;

const API: [(&str, &str); 4] = [
    (
        "request",
        "method · scheme · host · port · path · headers · queries · body",
    ),
    ("response", "statusCode · headers · body · bodyFilePath"),
    (
        "reroute.store",
        "get · set (ttl) · update · increment · delete · keys · clear: kept between calls, shared by all scripts, survives restarts",
    ),
    (
        "context.sharedState",
        "deprecated: now kept in the store under shared. keys; use reroute.store",
    ),
];

const LIMITS: [&str; 5] = [
    "No network, timers, imports or files.",
    "A call is stopped after 5 seconds.",
    "Bodies over 20 MB skip the script.",
    "A script that fails leaves the flow unchanged.",
    "Mocked responses are not passed through onResponse.",
];

pub fn script_reference(t: &Tokens) -> impl IntoElement {
    // `flex flex-col gap-3.5`
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            // `flex flex-col gap-2`
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(caption("What a script can change"))
                .children(API.iter().map(|(object, fields)| {
                    // `flex flex-col gap-1 px-3 py-2.5 font-mono text-[12px]`
                    card(t)
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .px(px(12.))
                        .py(px(10.))
                        .font_family(assets::MONO)
                        .text_size(px(12.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(*object))
                        .child(
                            // `leading-[1.6] text-muted`
                            div()
                                .line_height(relative(1.6))
                                .text_color(t.muted)
                                .child(*fields),
                        )
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(caption("Limits"))
                .child(
                    // `flex list-disc flex-col gap-1.5 pl-4 text-[12px] text-muted`: the
                    // disc sits in the 16px of padding, in the text's colour.
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .children(LIMITS.iter().map(|limit| {
                            div()
                                .flex()
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(16.))
                                        .pr(px(6.))
                                        .flex()
                                        .justify_end()
                                        .child("•"),
                                )
                                .child(div().flex_1().min_w_0().child(*limit))
                        })),
                ),
        )
}
