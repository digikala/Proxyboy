//! `SendItTo` of `src/features/redirect/SendItTo.tsx`: "SEND IT TO", each part of the
//! address as the request arrives, and what it leaves as. The fields are controlled, as
//! in React: they edit the editor's draft and show it again when it changes.

use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, Focusable as _, Role, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use proxyboy_core::rules::RedirectRule;

use crate::assets;
use crate::screens::rules::RuleEditor;
use crate::theme::ActiveTokens as _;
use crate::widgets::caption::{caption, tracked};
use crate::widgets::checkbox::checkbox;
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::drafts::split_host_url;
use proxyboy_logic::redirect_parts::{arrives_as, Part, PARTS};

/// The value of a part's "leaves as" field, as the field shows it.
fn value_of(rule: &RedirectRule, part: Part) -> String {
    match part {
        Part::Scheme => rule.to_scheme.clone(),
        Part::Host => rule.to_host.clone(),
        Part::Port => rule
            .to_port
            .map(|port| port.to_string())
            .unwrap_or_default(),
        Part::Path => rule.to_path.clone(),
        Part::Query => rule.to_query.clone(),
    }
}

/// The draft with a part's field set to `text`.
fn patch_of(rule: &mut RedirectRule, part: Part, text: String) {
    match part {
        Part::Scheme => rule.to_scheme = text,
        Part::Host => rule.to_host = text,
        // Digits only, and never past the last port there is.
        Part::Port => {
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            rule.to_port = (!digits.is_empty()).then(|| {
                digits
                    .bytes()
                    .try_fold(0u32, |n, b| {
                        let n = n * 10 + u32::from(b - b'0');
                        (n <= 65535).then_some(n)
                    })
                    .map_or(65535, |n| n as u16)
            });
        }
        Part::Path => rule.to_path = text,
        Part::Query => rule.to_query = text,
    }
}

/// `{part}` as the row header says it.
fn name(part: Part) -> &'static str {
    match part {
        Part::Scheme => "scheme",
        Part::Host => "host",
        Part::Port => "port",
        Part::Path => "path",
        Part::Query => "query",
    }
}

const fn label(part: Part) -> &'static str {
    match part {
        Part::Scheme => "Scheme",
        Part::Host => "Host",
        Part::Port => "Port",
        Part::Path => "Path",
        Part::Query => "Query",
    }
}

const fn title(part: Part) -> &'static str {
    match part {
        Part::Scheme => "http or https",
        Part::Host => "A host name, or a full URL to split over the empty fields",
        Part::Port => "Empty keeps the port, or takes the new scheme's default (80 or 443)",
        Part::Path => "Replaces the path. With a match ending in /*, the rest of the path is kept: /v1/* to /v2/ sends /v1/users to /v2/users",
        Part::Query => "Replaces the whole query",
    }
}

pub struct SendItTo {
    editor: Entity<RuleEditor<RedirectRule>>,
    /// One field per part, in the order of `PARTS`.
    fields: Vec<Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

impl SendItTo {
    pub fn new(
        editor: Entity<RuleEditor<RedirectRule>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields: Vec<Entity<InputState>> = PARTS
            .iter()
            .map(|_| cx.new(|cx| input_state("keep", window, cx)))
            .collect();
        let mut _subscriptions =
            vec![cx.observe_in(&editor, window, |this, _, window, cx| this.show(window, cx))];
        for (field, part) in fields.iter().zip(PARTS) {
            _subscriptions.push(
                cx.subscribe(
                    field,
                    move |this, field, event: &InputEvent, cx| match event {
                        InputEvent::Change => {
                            let text = field.read(cx).value().to_string();
                            this.editor.update(cx, |editor, cx| {
                                editor.edit(|rule| patch_of(rule, part, text), cx)
                            });
                        }
                        InputEvent::Blur if part == Part::Host => this.split_host(cx),
                        _ => {}
                    },
                ),
            );
        }
        // React's onBlur also fires as the window loses the focus (another app is
        // chosen); gpui-base's Blur does not.
        _subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            let host = &this.fields[1];
            if !window.is_window_active() && host.focus_handle(cx).is_focused(window) {
                this.split_host(cx);
            }
        }));
        let mut this = Self {
            editor,
            fields,
            _subscriptions,
        };
        this.show(window, cx);
        this
    }

    /// A full URL typed or pasted in the host field is split over the fields that are
    /// still empty, as the field is left.
    fn split_host(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let Some(rule) = editor.draft() else {
                return;
            };
            let split = split_host_url(rule);
            if split.to_host != rule.to_host {
                editor.edit(
                    |rule| {
                        rule.to_scheme = split.to_scheme;
                        rule.to_host = split.to_host;
                        rule.to_port = split.to_port;
                        rule.to_path = split.to_path;
                        rule.to_query = split.to_query;
                    },
                    cx,
                )
            }
        });
    }

    /// The fields show the draft.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rule) = self.editor.read(cx).draft().cloned() else {
            return;
        };
        for (field, part) in self.fields.iter().zip(PARTS) {
            let value = value_of(&rule, part);
            if field.read(cx).value() != value {
                let focused = field.focus_handle(cx).is_focused(window);
                field.update(cx, |field, cx| {
                    let end = value.len();
                    field.set_value(value, window, cx);
                    // As a browser puts the caret after a value set under it.
                    if focused {
                        field.set_selected_range(end..end, cx);
                    }
                });
            }
        }
        cx.notify();
    }
}

/// `grid-cols-[88px_minmax(0,1fr)_24px_minmax(0,1fr)] items-center gap-x-3 px-3.5`
fn grid_row() -> gpui::Div {
    div().flex().items_center().gap_x(px(12.)).px(px(14.))
}

/// One row of the table: `role="row"`, its four cells with their roles. The arrow
/// between the columns is `aria-hidden`: no role, no name.
fn cells(
    id: &str,
    row: gpui::Div,
    first: (Role, AnyElement),
    arrives: (Role, AnyElement),
    arrow: (Option<(Role, &'static str)>, AnyElement),
    leaves: (Role, AnyElement),
) -> gpui::Stateful<gpui::Div> {
    let cell = |at: &str, role: Role| {
        div()
            .id(SharedString::from(format!("{id}-{at}")))
            .role(role)
    };
    let (arrow_role, arrow) = arrow;
    row.id(SharedString::from(id.to_string()))
        .role(Role::Row)
        .child(
            cell("part", first.0)
                .flex_none()
                .w(px(88.))
                .min_w_0()
                .child(first.1),
        )
        .child(
            cell("arrives", arrives.0)
                .flex_1()
                .min_w_0()
                .child(arrives.1),
        )
        .child(match arrow_role {
            Some((role, name)) => cell("arrow", role)
                .aria_label(name)
                .flex_none()
                .w(px(24.))
                .child(arrow)
                .into_any_element(),
            None => div().flex_none().w(px(24.)).child(arrow).into_any_element(),
        })
        .child(cell("leaves", leaves.0).flex_1().min_w_0().child(leaves.1))
}

/// A column header: as `Caption` (mono 10px, tracked, faint, upper case), but plain text
/// in its cell, so it wraps between words where the column is too narrow.
fn header(text: &'static str, t: &crate::theme::Tokens) -> AnyElement {
    div()
        .debug_selector(move || format!("header-{text}"))
        .flex()
        .flex_wrap()
        // A space in the 10px mono (its tracking is already after each word).
        .gap_x(px(6.))
        .font_family(assets::MONO)
        .text_size(px(10.))
        .text_color(t.faint)
        .children(
            text.to_uppercase()
                .split(' ')
                .map(|word| tracked(word, TRACKING))
                .collect::<Vec<_>>(),
        )
        .into_any_element()
}

/// `tracking-[0.08em]` at 10px.
const TRACKING: gpui::Pixels = px(0.8);

impl Render for SendItTo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let Some(rule) = self.editor.read(cx).draft().cloned() else {
            return div();
        };
        let from = arrives_as(&rule.matcher);
        let last = PARTS.len() - 1;

        let rows = self
            .fields
            .iter()
            .zip(PARTS)
            .enumerate()
            .map(|(ix, (field, part))| {
                let set = !value_of(&rule, part).trim().is_empty();
                let arrives: Option<SharedString> = from
                    .as_ref()
                    .and_then(|from| from.get(part))
                    .map(|text| SharedString::from(text.to_string()));
                let arrives_cell = div()
                    .id(SharedString::from(format!("arrives-{}", name(part))))
                    .truncate()
                    .when_some(arrives.clone(), |this, text| this.tooltip(tooltip(text)))
                    .text_color(if arrives.is_none() { t.faint } else { t.fg })
                    .child(arrives.unwrap_or_else(|| "—".into()));
                let input = text_input(field, false, false, cx)
                    .aria_label(format!("{} leaves as", label(part)))
                    .w_full()
                    // The border changes with the value; focused, it is wire (the input's own
                    // focus style comes after this).
                    .border_color(if set { t.signal } else { t.strong })
                    .text_color(if set { t.signal_fg } else { t.fg });
                cells(
                    &format!("send-row-{}", name(part)),
                    grid_row()
                        .h(px(44.))
                        .when(ix < last, |this| this.border_b_1().border_color(t.raised))
                        .font_family(assets::MONO)
                        .text_size(px(12.)),
                    (
                        Role::RowHeader,
                        div()
                            .text_color(t.muted)
                            .child(name(part))
                            .into_any_element(),
                    ),
                    (Role::Cell, arrives_cell.into_any_element()),
                    (
                        None,
                        div()
                            .text_color(if set { t.signal_fg } else { t.faint })
                            .child("→")
                            .into_any_element(),
                    ),
                    (
                        Role::Cell,
                        div()
                            .id(SharedString::from(format!("leaves-{}", name(part))))
                            .debug_selector(move || format!("leaves-{}", name(part)))
                            .w_full()
                            .tooltip(tooltip(title(part)))
                            .child(input)
                            .into_any_element(),
                    ),
                )
            });

        let editor = self.editor.clone();
        // `<fieldset className="min-w-0">`
        div()
            .min_w_0()
            .child(div().pb(px(8.)).child(caption("Send it to")))
            .child(
                // `overflow-hidden rounded-lg border border-line bg-panel`
                div()
                    .id("send-it-to")
                    .role(Role::Table)
                    .aria_label("Send it to")
                    .overflow_hidden()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.panel)
                    .child(cells(
                        "send-head",
                        grid_row()
                            .debug_selector(|| "send-head".into())
                            .h(px(30.))
                            .border_b_1()
                            .border_color(t.line),
                        (Role::ColumnHeader, header("Part", &t)),
                        (Role::ColumnHeader, header("Arrives as", &t)),
                        (
                            Some((Role::ColumnHeader, "becomes")),
                            div().into_any_element(),
                        ),
                        (Role::ColumnHeader, header("Leaves as (empty keeps it)", &t)),
                    ))
                    .children(rows),
            )
            .child(
                // `pt-2.5 pl-1 text-muted`
                // (`flex`: the checkbox is inline, as wide as its label.)
                div()
                    .flex()
                    .pt(px(10.))
                    .pl(px(4.))
                    .text_color(t.muted)
                    .child(
                        div().debug_selector(|| "preserve-host".into()).child(
                            checkbox("redirect-preserve-host", rule.preserve_host)
                                .label("Keep the original Host header")
                                .on_change(move |on, _, cx| {
                                    let on = *on;
                                    editor.update(cx, |editor, cx| {
                                        editor.edit(|rule| rule.preserve_host = on, cx)
                                    })
                                }),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
impl SendItTo {
    /// The focus of each field, in the order of `PARTS`.
    pub(super) fn field_focus(&self, cx: &gpui::App) -> Vec<gpui::FocusHandle> {
        self.fields
            .iter()
            .map(|field| field.focus_handle(cx))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_port_takes_digits_only_and_never_past_the_last_port() {
        let mut rule = proxyboy_logic::drafts::new_redirect_rule("r".into());
        let port = |text: &str, rule: &mut RedirectRule| {
            patch_of(rule, Part::Port, text.into());
            rule.to_port
        };
        assert_eq!(port("8080", &mut rule), Some(8080));
        assert_eq!(port("80a8", &mut rule), Some(808));
        assert_eq!(port("abc", &mut rule), None);
        assert_eq!(port("", &mut rule), None);
        assert_eq!(port("99999", &mut rule), Some(65535));
        assert_eq!(
            port("123456789012345678901234567890", &mut rule),
            Some(65535)
        );
        assert_eq!(port("0", &mut rule), Some(0));
        assert_eq!(value_of(&rule, Part::Port), "0");
    }
}
