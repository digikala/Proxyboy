//! The editor's body of Exposed ports, from `src/features/expose/ThePort.tsx` and
//! ExposeScreen.tsx: `ThePort` (the local port, what it reaches, who may use it),
//! `MoreDomains` (the header values that pick another server), `HowTheAppCallsIt` for an
//! any-host port, and `Advanced`.
//!
//! The fields are controlled by the editor's draft, as in React: they show the draft
//! again whenever it changes, and a port field drops what is not a digit as it is typed.
//! What ExposeScreen.tsx keeps in component state for the "Reaches" control (`several`,
//! `stashed`) and `Advanced`'s fold live here.

use gpui::{
    div, prelude::*, px, App, Context, Entity, Focusable as _, MouseButton, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use proxyboy_core::rules::{ExposedPort, ExposedTarget};

use super::how_the_app_calls_it::how_the_app_calls_it;
use super::{line, paragraph, Span};
use crate::model::app::AppModel;
use crate::screens::rules::{RuleEditor, RuleEditorEvent};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::button::button;
use crate::widgets::caption::caption;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field::field;
use crate::widgets::focus_ring;
use crate::widgets::icon;
use crate::widgets::icon_button::icon_button;
use crate::widgets::reveal::stop;
use crate::widgets::segmented::{segmented, SegmentedOption};
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::expose_parts::{
    listen_hint, parse_host, port_of, reach_of, Reach, DEFAULT_SELECTOR_HEADER,
};
use proxyboy_logic::platform::{THIS_MACHINE, THIS_MACHINE_TITLE};

/// `REACHES`
const REACHES: [(Reach, &str); 3] = [
    (Reach::One, "One host"),
    (Reach::Several, "Several, picked by a header"),
    (Reach::Any, "Any host, named in the path"),
];

/// A port as its field shows it: `value || ''`.
fn port_text(port: u16) -> String {
    if port == 0 {
        String::new()
    } else {
        port.to_string()
    }
}

/// The fields of one row of More domains.
struct TargetRow {
    name: Entity<InputState>,
    /// The name field's placeholder: the row's host, or "search".
    placeholder: String,
    host: Entity<InputState>,
    port: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

pub struct PortForm {
    editor: Entity<RuleEditor<ExposedPort>>,
    app: Entity<AppModel>,
    /// "Several, picked by a header" was chosen: it stays chosen while the domain table
    /// is empty.
    several: bool,
    /// The domains of a port switched to "One host", so switching back brings them back.
    stashed: Option<Vec<ExposedTarget>>,
    /// `Advanced` is keyed by the rule: the rule it was opened for, and whether it is open.
    pub(super) advanced: Option<(String, bool)>,
    pub(super) local_port: Entity<InputState>,
    pub(super) remote_host: Entity<InputState>,
    remote_port: Entity<InputState>,
    header: Entity<InputState>,
    targets: Vec<TargetRow>,
    _subscriptions: Vec<Subscription>,
}

impl PortForm {
    pub fn new(
        editor: Entity<RuleEditor<ExposedPort>>,
        app: Entity<AppModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let local_port = cx.new(|cx| input_state("", window, cx));
        let remote_host = cx.new(|cx| input_state("stage.example.com", window, cx));
        let remote_port = cx.new(|cx| input_state("", window, cx));
        let header = cx.new(|cx| input_state(DEFAULT_SELECTOR_HEADER, window, cx));
        let _subscriptions = vec![
            cx.observe_in(&editor, window, |this, _, window, cx| this.show(window, cx)),
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.subscribe(
                &editor,
                |this, _, event: &RuleEditorEvent<ExposedPort>, cx| {
                    if let RuleEditorEvent::Shown { rule, .. } = event {
                        this.several = rule
                            .as_ref()
                            .is_some_and(|rule| reach_of(rule) == Reach::Several);
                        this.stashed = None;
                        cx.notify();
                    }
                },
            ),
            port_field(&local_port, window, cx, |rule, port| rule.local_port = port),
            port_field(&remote_port, window, cx, |rule, port| {
                rule.remote_port = port
            }),
            cx.subscribe(&remote_host, |this, input, event: &InputEvent, cx| {
                match event {
                    InputEvent::Change => {
                        let host = input.read(cx).value().to_string();
                        this.edit(cx, move |rule| rule.remote_host = host);
                    }
                    // A host pasted as a URL is taken apart when the field is left; ⌘S
                    // before that is handled by the save.
                    InputEvent::Blur => this.edit(cx, |rule| {
                        let (host, port) = parse_host(&rule.remote_host, rule.remote_port);
                        rule.remote_host = host;
                        rule.remote_port = port;
                    }),
                    _ => {}
                }
            }),
            cx.subscribe(&header, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let header = input.read(cx).value().to_string();
                    this.edit(cx, move |rule| rule.target_header = header);
                }
            }),
        ];
        let mut this = Self {
            editor,
            app,
            several: false,
            stashed: None,
            advanced: None,
            local_port,
            remote_host,
            remote_port,
            header,
            targets: Vec::new(),
            _subscriptions,
        };
        this.show(window, cx);
        this
    }

    /// Changes the draft. A patch that changes nothing is not passed on, so leaving a
    /// field does not make an edit of nothing.
    fn edit(&self, cx: &mut App, patch: impl FnOnce(&mut ExposedPort)) {
        self.editor.update(cx, |editor, cx| {
            let Some(draft) = editor.draft() else {
                return;
            };
            let mut next = draft.clone();
            patch(&mut next);
            if &next != draft {
                editor.edit(|rule| *rule = next, cx);
            }
        });
    }

    fn draft(&self, cx: &App) -> Option<ExposedPort> {
        self.editor.read(cx).draft().cloned()
    }

    /// The fields show the draft.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rule) = self.draft(cx) else {
            return;
        };
        set(&self.local_port, &port_text(rule.local_port), window, cx);
        set(&self.remote_host, &rule.remote_host, window, cx);
        set(&self.remote_port, &port_text(rule.remote_port), window, cx);
        set(&self.header, &rule.target_header, window, cx);
        // Rows have no id of their own; by index, as React keys them: rows are only
        // appended or removed.
        self.targets.truncate(rule.targets.len());
        while self.targets.len() < rule.targets.len() {
            let row = self.target_row(self.targets.len(), window, cx);
            self.targets.push(row);
        }
        for (row, target) in self.targets.iter_mut().zip(&rule.targets) {
            set(&row.name, &target.name, window, cx);
            set(&row.host, &target.host, window, cx);
            set(&row.port, &port_text(target.port), window, cx);
            let placeholder = if target.host.is_empty() {
                "search".to_string()
            } else {
                target.host.clone()
            };
            if row.placeholder != placeholder {
                row.placeholder = placeholder.clone();
                row.name
                    .update(cx, |name, cx| name.set_placeholder(placeholder, window, cx));
            }
        }
        cx.notify();
    }

    fn target_row(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> TargetRow {
        let name = cx.new(|cx| input_state("search", window, cx));
        let host = cx.new(|cx| input_state("search.example.com", window, cx));
        let port = cx.new(|cx| input_state("", window, cx));
        let set_target =
            move |this: &Self, cx: &mut App, patch: Box<dyn FnOnce(&mut ExposedTarget)>| {
                this.edit(cx, move |rule| {
                    if let Some(target) = rule.targets.get_mut(index) {
                        patch(target);
                    }
                })
            };
        let _subscriptions = vec![
            cx.subscribe(&name, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let name = input.read(cx).value().to_string();
                    set_target(this, cx, Box::new(move |t| t.name = name));
                }
            }),
            cx.subscribe(
                &host,
                move |this, input, event: &InputEvent, cx| match event {
                    InputEvent::Change => {
                        let host = input.read(cx).value().to_string();
                        set_target(this, cx, Box::new(move |t| t.host = host));
                    }
                    InputEvent::Blur => set_target(
                        this,
                        cx,
                        Box::new(|t| {
                            let (host, port) = parse_host(&t.host, t.port);
                            t.host = host;
                            t.port = port;
                        }),
                    ),
                    _ => {}
                },
            ),
            port_field(&port, window, cx, move |rule, port| {
                if let Some(target) = rule.targets.get_mut(index) {
                    target.port = port;
                }
            }),
        ];
        TargetRow {
            name,
            placeholder: "search".into(),
            host,
            port,
            _subscriptions,
        }
    }

    /// What the port reaches, as the "Reaches" control says it.
    fn reach(&self, rule: &ExposedPort) -> Reach {
        if rule.any_domain {
            Reach::Any
        } else if self.several || !rule.targets.is_empty() {
            Reach::Several
        } else {
            Reach::One
        }
    }

    pub(super) fn set_reach(&mut self, next: Reach, cx: &mut Context<Self>) {
        let Some(rule) = self.draft(cx) else {
            return;
        };
        if next == self.reach(&rule) {
            return;
        }
        match next {
            // An open port that reaches any server is the risky combination, so pairing
            // comes on with it.
            Reach::Any => self.edit(cx, |rule| {
                rule.any_domain = true;
                rule.paired_only = true;
            }),
            Reach::One => {
                if !rule.targets.is_empty() {
                    self.stashed = Some(rule.targets.clone());
                }
                self.several = false;
                self.edit(cx, |rule| {
                    rule.any_domain = false;
                    rule.targets = Vec::new();
                });
            }
            Reach::Several => {
                let targets = if !rule.targets.is_empty() {
                    rule.targets.clone()
                } else {
                    self.stashed.clone().unwrap_or_else(|| {
                        vec![ExposedTarget {
                            name: String::new(),
                            host: String::new(),
                            port: 443,
                        }]
                    })
                };
                self.several = true;
                self.edit(cx, |rule| {
                    rule.any_domain = false;
                    rule.targets = targets;
                });
            }
        }
        cx.notify();
    }
}

/// Puts `text` in the field unless it holds it already (a field being typed in keeps its
/// caret).
fn set(input: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut App) {
    if input.read(cx).value() != text {
        let text = text.to_string();
        input.update(cx, |input, cx| input.set_value(text, window, cx));
    }
}

/// `PortInput`: digits only, never past the last port there is; the field shows the port
/// as it is taken, as React's controlled field does.
fn port_field(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<PortForm>,
    apply: impl Fn(&mut ExposedPort, u16) + Clone + 'static,
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |this, input, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let typed = input.read(cx).value().to_string();
            let port = port_of(&typed);
            let shown = port_text(port);
            if typed != shown {
                input.update(cx, |input, cx| {
                    input.set_value(shown.clone(), window, cx);
                    input.set_selected_range(shown.len()..shown.len(), cx);
                });
            }
            let apply = apply.clone();
            this.edit(cx, move |rule| apply(rule, port));
        },
    )
}

impl Render for PortForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let Some(rule) = self.draft(cx) else {
            return div().into_any_element();
        };
        let reach = self.reach(&rule);
        // `Advanced` is keyed by the rule and not there for an any-host port: each time it
        // appears it is open from the start when either setting is on.
        if reach == Reach::Any {
            self.advanced = None;
        } else if self.advanced.as_ref().map(|(id, _)| id) != Some(&rule.id) {
            self.advanced = Some((rule.id.clone(), rule.preserve_host || rule.force_ssl));
        }
        let (networks, mac) = {
            let status = self.app.read(cx).status.as_ref();
            (
                status
                    .map(|s| s.engine.networks.clone())
                    .unwrap_or_default(),
                status
                    .and_then(|s| s.engine.addresses.first().cloned())
                    .unwrap_or_else(|| "localhost".to_string()),
            )
        };
        // The fragment of ExposeScreen.tsx, in the editor's `flex-col gap-[18px]`.
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(18.))
            .child(self.the_port(&rule, reach, &networks, &t, cx))
            .when(reach == Reach::Several, |this| {
                this.child(self.more_domains(&rule, &t, cx))
            })
            .when(reach == Reach::Any, |this| {
                this.children(how_the_app_calls_it(&mac, rule.local_port, &t))
            })
            .when(reach != Reach::Any, |this| {
                this.child(self.advanced(&rule, &t, cx))
            })
            .into_any_element()
    }
}

impl PortForm {
    /// `ThePort`: "THE PORT", the local port, what it reaches, and who may use it.
    fn the_port(
        &self,
        rule: &ExposedPort,
        reach: Reach,
        networks: &[proxyboy_core::Network],
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let this = cx.entity();
        let reaches = REACHES
            .iter()
            .map(|(id, label)| SegmentedOption::new(*id, *label))
            .collect();
        let several = reach == Reach::Several;
        let paired_label = "Only paired devices may use it";
        let editor = self.editor.clone();
        // `<fieldset className="flex min-w-0 flex-col gap-3">`; the legend stands apart
        // from the fieldset's gap, `pb-2` below it.
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(div().pb(px(8.)).child(caption("The port")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                // `flex flex-wrap items-end gap-3`
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_end()
                                    .gap(px(12.))
                                    .child(
                                        field("expose-local-port", "Local port")
                                            .focus(self.local_port.focus_handle(cx))
                                            .w(px(110.))
                                            .flex_none()
                                            .child(
                                                div()
                                                    .debug_selector(|| "expose-local-port".into())
                                                    .child(text_input(
                                                        &self.local_port,
                                                        false,
                                                        false,
                                                        cx,
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
                                            .gap(px(6.))
                                            .text_size(px(11.))
                                            .text_color(t.muted)
                                            .child("Reaches")
                                            .child(
                                                segmented("expose-reach", reaches, reach, "Reaches")
                                                    .max_w_full()
                                                    .on_change(move |next, _, cx| {
                                                        this.update(cx, |this, cx| {
                                                            this.set_reach(*next, cx)
                                                        })
                                                    }),
                                            ),
                                    ),
                            )
                            .child(line(11., t.faint, listen_hint(networks, rule.local_port))),
                    )
                    .when(reach != Reach::Any, |this| {
                        this.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_end()
                                        .gap(px(12.))
                                        .child(
                                            field(
                                                "expose-remote-host",
                                                if several { "Default host" } else { "Remote host" },
                                            )
                                            .focus(self.remote_host.focus_handle(cx))
                                            .min_w_0()
                                            .flex_grow(1.)
                                            .flex_shrink(1.)
                                            .flex_basis(px(260.))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .debug_selector(|| "expose-remote-host".into())
                                                    .child(text_input(
                                                        &self.remote_host,
                                                        false,
                                                        false,
                                                        cx,
                                                    )),
                                            ),
                                        )
                                        .child(
                                            field("expose-remote-port", "Port")
                                                .focus(self.remote_port.focus_handle(cx))
                                                .w(px(110.))
                                                .flex_none()
                                                .child(text_input(
                                                    &self.remote_port,
                                                    false,
                                                    false,
                                                    cx,
                                                )),
                                        ),
                                )
                                .child(line(
                                    11.,
                                    t.faint,
                                    format!(
                                        "{}TLS is used for the connection to the remote host only when its port is 443, unless Advanced says otherwise.",
                                        if several {
                                            "Requests without the header go here. "
                                        } else {
                                            ""
                                        }
                                    ),
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .id("expose-paired-only-row")
                                    .tooltip(tooltip(format!(
                                        "{THIS_MACHINE_TITLE} is always allowed."
                                    )))
                                    .child(
                                        div()
                                            .flex()
                                            .debug_selector(|| "expose-paired-only".into())
                                            .child(
                                                checkbox("expose-paired-only", rule.paired_only)
                                                    .aria_label(format!(
                                                        "{paired_label} (everyone else gets a 403)"
                                                    ))
                                                    .min_w_0()
                                                    .child(paired_only_label(paired_label, t))
                                                    .on_change(move |on, _, cx| {
                                                        let on = *on;
                                                        editor.update(cx, |editor, cx| {
                                                            editor.edit(|rule| rule.paired_only = on, cx)
                                                        })
                                                    }),
                                            ),
                                    ),
                            )
                            .when(!rule.paired_only && reach == Reach::Any, |this| {
                                this.child(
                                    div().pl(px(22.)).child(line(
                                        12.,
                                        t.warn,
                                        format!("Anyone on your network can reach any server through this port, including services running on {THIS_MACHINE}."),
                                    )),
                                )
                            }),
                    ),
            )
    }

    /// `MoreDomains`: "MORE DOMAINS", the header values that pick another server, and the
    /// header's name.
    fn more_domains(
        &self,
        rule: &ExposedPort,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let header_name = match rule.target_header.trim() {
            "" => DEFAULT_SELECTOR_HEADER.to_string(),
            name => name.to_string(),
        };
        let count = rule.targets.len();
        let rows = self
            .targets
            .iter()
            .enumerate()
            .take(count)
            .map(|(index, row)| {
                let editor = self.editor.clone();
                domain_row(t)
                    .h(px(44.))
                    .when(index + 1 < count, |this| {
                        this.border_b_1().border_color(t.raised)
                    })
                    .child(
                        cell(0.8).child(
                            text_input(&row.name, false, false, cx)
                                .w_full()
                                .aria_label(format!("Header value of domain {}", index + 1)),
                        ),
                    )
                    .child(
                        cell(1.2).child(
                            div()
                                .w_full()
                                .debug_selector(move || format!("expose-domain-host-{index}"))
                                .child(
                                    text_input(&row.host, false, false, cx)
                                        .w_full()
                                        .aria_label(format!("Host of domain {}", index + 1)),
                                ),
                        ),
                    )
                    .child(
                        div().w(px(96.)).flex_none().child(
                            text_input(&row.port, false, false, cx)
                                .w_full()
                                .aria_label(format!("Port of domain {}", index + 1)),
                        ),
                    )
                    .child(
                        div().w(px(28.)).flex_none().child(
                            icon_button(
                                SharedString::from(format!("expose-domain-remove-{index}")),
                                "x",
                                px(14.),
                                format!("Remove domain {}", index + 1),
                            )
                            .on_click(move |_, _, cx| {
                                editor.update(cx, |editor, cx| {
                                    editor.edit(
                                        |rule| {
                                            if index < rule.targets.len() {
                                                rule.targets.remove(index);
                                            }
                                        },
                                        cx,
                                    )
                                })
                            }),
                        ),
                    )
            })
            .collect::<Vec<_>>();
        let add = self.editor.clone();
        // `<section aria-label="More domains" className="flex min-w-0 flex-col gap-2">`
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(8.))
            .child(caption("More domains"))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(paragraph(vec![
                        Span::plain("A request carrying "),
                        Span::mono(format!("{header_name}: <value>"), t.fg),
                        Span::plain(
                            " goes to the matching domain below; requests without the header go to the default host.",
                        ),
                    ])),
            )
            .when(count > 0, |this| {
                this.child(
                    // `overflow-hidden rounded-lg border border-line bg-panel`
                    div()
                        .overflow_hidden()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.line)
                        .bg(t.panel)
                        .child(
                            domain_row(t)
                                .h(px(30.))
                                .border_b_1()
                                .border_color(t.line)
                                .child(cell(0.8).child(caption("Header value")))
                                .child(cell(1.2).child(caption("Host")))
                                .child(div().w(px(96.)).flex_none().child(caption("Port")))
                                .child(div().w(px(28.)).flex_none()),
                        )
                        .children(rows),
                )
            })
            .child(
                // `flex flex-wrap items-center gap-3`
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div().debug_selector(|| "expose-add-domain".into()).child(
                            button("expose-add-domain")
                                .on_click(move |_, _, cx| {
                                    add.update(cx, |editor, cx| {
                                        editor.edit(
                                            |rule| {
                                                rule.targets.push(ExposedTarget {
                                                    name: String::new(),
                                                    host: String::new(),
                                                    port: 443,
                                                })
                                            },
                                            cx,
                                        )
                                    })
                                })
                                .child(icon("plus", px(13.), t.fg))
                                .child("Add domain"),
                        ),
                    )
                    .child(
                        // `<label className="flex items-center gap-2 text-[12px] text-muted">`
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(
                                div()
                                    .id("expose-header-name-label")
                                    .on_click({
                                        let focus = self.header.focus_handle(cx);
                                        move |_, window, cx| window.focus(&focus, cx)
                                    })
                                    .child("Header name"),
                            )
                            .child(
                                div()
                                    .w(px(190.))
                                    .child(text_input(&self.header, false, false, cx).w_full()),
                            ),
                    ),
            )
    }

    /// `Advanced`: Preserve Host and Force TLS, folded away; open from the start when
    /// either is on.
    fn advanced(&self, rule: &ExposedPort, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.advanced.as_ref().is_some_and(|(_, open)| *open);
        let this = cx.entity();
        let (preserve, force) = (self.editor.clone(), self.editor.clone());
        let (muted, fg, ring) = (t.muted, t.fg, focus_ring(t));
        let hint =
            |text: &'static str| div().mt(px(4.)).pl(px(22.)).child(line(11., t.faint, text));
        // `<section className="flex flex-col gap-2.5">`
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                // `flex items-center gap-1.5 self-start text-[12px] text-muted hover:text-fg`
                stop(div()
                    .id("expose-advanced")
                    .debug_selector(|| "expose-advanced".into())
                    .group("expose-advanced")
                    .role(gpui::Role::Button)
                    .aria_expanded(open)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .self_start()
                    .text_size(px(12.))
                    .text_color(muted)
                    .hover(move |s| s.text_color(fg))
                    .focus_visible(move |s| s.shadow(ring.clone()))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            if let Some((_, open)) = &mut this.advanced {
                                *open = !*open;
                            }
                            cx.notify();
                        })
                    })
                    .child(
                        icon(if open { "chevron-down" } else { "chevron-right" }, px(13.), muted)
                            .group_hover("expose-advanced", move |s| s.text_color(fg)),
                    )
                    .child("Advanced")),
            )
            .when(open, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .pl(px(19.))
                        .child(
                            div()
                                .child(
                                    checkbox("expose-preserve-host", rule.preserve_host)
                                        .label("Preserve the Host header")
                                        .on_change(move |on, _, cx| {
                                            let on = *on;
                                            preserve.update(cx, |editor, cx| {
                                                editor.edit(|rule| rule.preserve_host = on, cx)
                                            })
                                        }),
                                )
                                .child(hint(
                                    "The Host header of requests is not changed to the remote host.",
                                )),
                        )
                        .child(
                            div()
                                .child(
                                    checkbox("expose-force-ssl", rule.force_ssl)
                                        .label("Force TLS to the remote port")
                                        .on_change(move |on, _, cx| {
                                            let on = *on;
                                            force.update(cx, |editor, cx| {
                                                editor.edit(|rule| rule.force_ssl = on, cx)
                                            })
                                        }),
                                )
                                .child(hint("Use TLS regardless of the remote port number.")),
                        ),
                )
            })
    }
}

/// `DOMAIN_GRID`: `grid grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)_96px_28px]
/// items-center gap-x-3 px-3.5`.
fn domain_row(_: &Tokens) -> gpui::Div {
    div().flex().items_center().gap_x(px(12.)).px(px(14.))
}

/// A `minmax(0, <n>fr)` column.
fn cell(fr: f32) -> gpui::Div {
    div()
        .min_w_0()
        .flex_grow(fr)
        .flex_shrink(1.)
        .flex_basis(px(0.))
}

/// The label of the paired-only tick: `<span className="text-[13px] text-fg">…</span>
/// <span className="ml-1 text-muted">(everyone else gets a 403)</span>`, wrapping word by
/// word as one line of text does. Each word keeps the space after it (a no-break space,
/// which keeps its width in a box of its own).
fn paired_only_label(first: &str, t: &Tokens) -> impl IntoElement {
    let words = |text: &str| -> Vec<String> {
        let parts: Vec<&str> = text.split(' ').collect();
        let last = parts.len() - 1;
        parts
            .iter()
            .enumerate()
            .map(|(i, word)| {
                if i < last {
                    format!("{word}\u{a0}")
                } else {
                    word.to_string()
                }
            })
            .collect()
    };
    let first_words = words(first);
    let count = first_words.len();
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .min_w_0()
        .children(first_words.into_iter().enumerate().map(|(i, word)| {
            div()
                .text_size(px(13.))
                .text_color(t.fg)
                .child(word)
                // The space between the spans, in the label's 12px.
                .when(i + 1 == count, |this| {
                    this.child(div().text_size(px(12.)).child("\u{a0}"))
                })
                .flex()
                .items_baseline()
        }))
        .children(
            words("(everyone else gets a 403)")
                .into_iter()
                .enumerate()
                .map(|(i, word)| {
                    div()
                        .text_color(t.muted)
                        .when(i == 0, |this| this.ml(px(4.)))
                        .child(word)
                }),
        )
}
