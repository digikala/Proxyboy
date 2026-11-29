//! `ExposeScreen` of `src/features/expose/ExposeScreen.tsx`: a local port that stands in
//! for a remote server, on the rule screen scaffold, with the pair panel as its rail.
//!
//! The editor's body is `PortForm` (`the_port.rs`: ThePort.tsx's `ThePort`,
//! `MoreDomains` and `Advanced`, with `HowTheAppCallsIt` of HowTheAppCallsIt.tsx in
//! `how_the_app_calls_it.rs`); the rail is `PairPanel` (`pair_panel.rs`, PairPanel.tsx),
//! whose code is drawn by `qr.rs`.
//!
//! Mounted while Exposed ports is shown (`window.use_keyed_state`), as React mounts it.

mod how_the_app_calls_it;
mod pair_panel;
mod qr;
mod the_port;

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ClipboardItem, Context, Entity, FontWeight,
    HighlightStyle, Hsla, SharedString, StyledText, Subscription, Task, Window,
};
use proxyboy_core::rules::ExposedPort;
use proxyboy_core::ExposedListenerStatus;

use crate::assets;
use crate::commands::Stores;
use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::ui::{PairRequest, Ui};
use crate::screens::rules::screen::state_label;
use crate::screens::rules::{
    plural, rule_screen, specs, RowLines, RuleEditor, RuleEditorEvent, RuleScreenProps, Run,
};
use crate::theme::ActiveTokens as _;
use crate::widgets::live_chip::{live_chip, Tone};
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::expose_parts::{
    expose_problem, free_port, normalize_expose, port_state, reach_line, row_line, PortState,
    FIRST_PORT,
};

use pair_panel::PairPanel;
use the_port::PortForm;

/// The screen for the frame, kept while Exposed ports is shown.
pub fn screen(
    stores: &Stores,
    devices: &Entity<Devices>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ExposeScreen> {
    let stores = Stores::new(&stores.ui, &stores.app, &stores.flows);
    let devices = devices.clone();
    window.use_keyed_state("expose-screen", cx, move |window, cx| {
        ExposeScreen::new(stores, devices, window, cx)
    })
}

pub struct ExposeScreen {
    editor: Entity<RuleEditor<ExposedPort>>,
    app: Entity<AppModel>,
    ui: Entity<Ui>,
    devices: Entity<Devices>,
    form: Entity<PortForm>,
    pair: Entity<PairPanel>,
    props: RuleScreenProps<ExposedPort>,
    _subscriptions: Vec<Subscription>,
}

/// The listeners the engine reports, and whether the tool is on.
fn listeners(app: &Entity<AppModel>, cx: &App) -> (Vec<ExposedListenerStatus>, bool) {
    let app = app.read(cx);
    let listeners = app
        .status
        .as_ref()
        .map(|status| status.engine.exposed_listeners.clone())
        .unwrap_or_default();
    let enabled = app
        .rules
        .as_ref()
        .is_none_or(|rules| rules.exposed_ports_enabled);
    (listeners, enabled)
}

/// The port the proxy listens on.
fn proxy_port(app: &AppModel) -> Option<u16> {
    app.settings.as_ref().map(|settings| settings.port)
}

/// The exposed ports as saved.
fn saved_ports(app: &AppModel) -> &[ExposedPort] {
    app.rules
        .as_ref()
        .map_or(&[][..], |rules| &rules.exposed_ports[..])
}

impl ExposeScreen {
    fn new(
        stores: Stores,
        devices: Entity<Devices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let app = stores.app.clone();
        let check = app.clone();
        let editor = cx.new(|cx| {
            RuleEditor::new(specs::EXPOSE, &stores, cx)
                .validate(move |draft, cx| {
                    let app = check.read(cx);
                    expose_problem(draft, saved_ports(app), proxy_port(app))
                })
                // Hosts pasted as URLs are split on blur, but ⌘S may come while the field
                // still has the focus.
                .prepare(|draft, _| Task::ready(Ok(normalize_expose(&draft))))
        });
        // Made before the editor's first `Shown`, so they hear it.
        let form = cx.new(|cx| PortForm::new(editor.clone(), app.clone(), window, cx));
        let pair = cx.new(|cx| {
            PairPanel::new(
                editor.clone(),
                app.clone(),
                stores.ui.clone(),
                devices.clone(),
                window,
                cx,
            )
        });
        let _subscriptions = vec![
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.observe(&devices, |_, _, cx| cx.notify()),
            cx.subscribe(
                &editor,
                |this, _, event: &RuleEditorEvent<ExposedPort>, cx| {
                    if let RuleEditorEvent::Request(request) = event {
                        if let Some(pair) = request.pair {
                            this.on_pair(pair, cx);
                        }
                    }
                },
            ),
        ];
        let props = props(app.clone());
        Self {
            editor,
            app,
            ui: stores.ui.clone(),
            devices,
            form,
            pair,
            props,
            _subscriptions,
        }
    }

    /// The `pair` command: show the port it names, or one that asks for pairing, and
    /// bring the pair panel into focus.
    fn on_pair(&mut self, pair: PairRequest, cx: &mut Context<Self>) {
        let app = self.app.read(cx);
        let all = saved_ports(app).to_vec();
        let proxy = proxy_port(app);
        let named = pair
            .port
            .and_then(|port| all.iter().find(|rule| rule.local_port == port));
        if let (Some(port), None) = (pair.port, named) {
            self.ui.update(cx, |ui, cx| {
                ui.show_toast(format!("Nothing is exposed on port {port}"), cx)
            });
        }
        let pick = named
            .or_else(|| all.iter().find(|rule| rule.paired_only && rule.enabled))
            .or_else(|| all.iter().find(|rule| rule.paired_only))
            .map(|rule| rule.id.clone());
        if let Some(id) = pick {
            self.editor.update(cx, |editor, cx| editor.select(&id, cx));
        } else if all.is_empty() {
            // No port at all: start the one the old Pair dialog offered, for the user to
            // save.
            let local_port = free_port(&all, proxy, FIRST_PORT);
            self.editor.update(cx, |editor, cx| {
                editor.create(cx);
                editor.edit(
                    |rule| {
                        rule.local_port = local_port;
                        rule.any_domain = true;
                        rule.paired_only = true;
                    },
                    cx,
                );
            });
        }
        self.pair.update(cx, |pair, cx| pair.request_focus(cx));
    }

    /// `${open} open · ${devices} paired`.
    fn status(&self, cx: &App) -> String {
        let (listeners, enabled) = listeners(&self.app, cx);
        let open = self
            .editor
            .read(cx)
            .rules(cx)
            .iter()
            .filter(|rule| {
                matches!(
                    port_state(rule, enabled, &listeners),
                    PortState::Open | PortState::Warn(_)
                )
            })
            .count();
        let paired = self
            .devices
            .read(cx)
            .list
            .as_ref()
            .map_or(0, |list| list.devices.len());
        format!(
            "{} open · {} paired",
            plural(open, "port", "ports"),
            plural(paired, "device", "devices")
        )
    }
}

impl Render for ExposeScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_draft = self.editor.read(cx).draft().is_some();
        let status = self.status(cx);
        let mut screen = rule_screen(&self.editor, self.props.clone()).status(status);
        if has_draft {
            screen = screen.rail(self.pair.clone()).child(self.form.clone());
        }
        screen
    }
}

/// What ExposeScreen.tsx hands `RuleScreen`.
fn props(app: Entity<AppModel>) -> RuleScreenProps<ExposedPort> {
    let (row_app, chip_app) = (app.clone(), app);
    RuleScreenProps {
        title: "Exposed ports",
        description:
            "A local port that stands in for a remote server. No certificate needed on the device.",
        noun: "exposed port",
        command: "expose <port> → <host | any>",
        counted: "flows",
        row: Rc::new(move |rule, cx| {
            let (listeners, enabled) = listeners(&row_app, cx);
            RowLines {
                matches: format!("localhost:{}", rule.local_port).into(),
                target: row_line(rule).into(),
                state: row_state(port_state(rule, enabled, &listeners), cx),
            }
        }),
        heading: Rc::new(|rule, t| {
            let port = if rule.local_port == 0 {
                "?".to_string()
            } else {
                rule.local_port.to_string()
            };
            vec![
                Run::plain(format!(":{port} ")),
                Run::colored("→", t.faint),
                Run::plain(format!(" {}", reach_line(rule))),
            ]
        }),
        chip: Some(Rc::new(move |rule, count, cx| {
            let (listeners, enabled) = listeners(&chip_app, cx);
            chip(
                port_state(rule, enabled, &listeners),
                count,
                rule.enabled,
                cx,
            )
        })),
        rail_width: 340.,
    }
}

/// The chip beside the title: what the port's listener says.
fn chip(state: PortState, count: usize, enabled: bool, cx: &App) -> AnyElement {
    let t = cx.tokens();
    match state {
        PortState::Open => live_chip("rule-state")
            .small(true)
            .text(format!("open · {}", plural(count, "flow", "flows")))
            .into_any_element(),
        PortState::Warn(reason) => live_chip("rule-state")
            .small(true)
            .tone(Tone::Warn)
            .title(format!(
                "{reason}. Requests to this port will fail until the remote host is corrected."
            ))
            .text(format!("open · {reason}"))
            .max_w_full()
            .into_any_element(),
        PortState::Err(reason) => live_chip("rule-state")
            .small(true)
            .tone(Tone::Err)
            .title(reason.clone())
            .text(format!("not open · {reason}"))
            .max_w_full()
            .into_any_element(),
        PortState::Starting => state_label("opening…", t).into_any_element(),
        PortState::Off => state_label(
            if enabled {
                "off: all exposed ports are switched off"
            } else {
                "off"
            },
            t,
        )
        .into_any_element(),
    }
}

/// What stands in for the count of a port in the list, when a number says too little.
fn row_state(state: PortState, cx: &App) -> Option<AnyElement> {
    let t = cx.tokens();
    match state {
        PortState::Err(reason) => Some(
            div()
                .id("port-state")
                .text_color(t.err)
                .tooltip(tooltip(reason))
                .child("not open")
                .into_any_element(),
        ),
        PortState::Warn(reason) => Some(
            div()
                .id("port-state")
                .text_color(t.warn)
                .tooltip(tooltip(reason))
                .child("warning")
                .into_any_element(),
        ),
        PortState::Starting => Some(
            div()
                .id("port-state")
                .tooltip(tooltip("Opening the port"))
                .child("…")
                .into_any_element(),
        ),
        _ => None,
    }
}

/// `copy` of PairPanel.tsx. gpui's clipboard reports no failure, so the toast is always
/// the one that says it worked.
fn copy(ui: &Entity<Ui>, text: String, what: &str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    let message = format!("Copied {what}");
    ui.update(cx, |ui, cx| ui.show_toast(message, cx));
}

/// A run of a paragraph: `<span className="font-mono text-fg">` and the like.
#[derive(Clone, Default)]
struct Span {
    text: String,
    color: Option<Hsla>,
    mono: bool,
    bold: bool,
}

impl Span {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    fn mono(text: impl Into<String>, color: Hsla) -> Self {
        Self {
            text: text.into(),
            color: Some(color),
            mono: true,
            bold: false,
        }
    }

    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
}

/// One paragraph of spans, wrapped as one text.
fn paragraph(spans: Vec<Span>) -> StyledText {
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut mono: Vec<(Range<usize>, SharedString)> = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let range = start..text.len();
        if span.color.is_some() || span.bold {
            highlights.push((
                range.clone(),
                HighlightStyle {
                    color: span.color,
                    font_weight: span.bold.then_some(FontWeight::SEMIBOLD),
                    ..HighlightStyle::default()
                },
            ));
        }
        if span.mono {
            mono.push((range, assets::MONO.into()));
        }
    }
    StyledText::new(text)
        .with_highlights(highlights)
        .with_font_family_overrides(mono)
}

/// `text-[11px]` and the like, in a colour.
fn line(size: f32, color: Hsla, text: impl Into<SharedString>) -> gpui::Div {
    div()
        .min_w_0()
        .text_size(px(size))
        .text_color(color)
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::Flows;
    use crate::model::ui::{RuleToolView, ToolTarget};
    use crate::screens::rules::editor::Saver;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use proxyboy_core::{DeviceList, Rules};
    use proxyboy_logic::drafts::new_exposed_port;
    use proxyboy_logic::expose_parts::Reach;

    struct Harness {
        screen: Entity<ExposeScreen>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .size_full()
                .flex()
                .child(self.screen.clone())
        }
    }

    fn port(id: &str, local_port: u16, paired_only: bool) -> ExposedPort {
        ExposedPort {
            local_port,
            remote_host: "stage.example.com".into(),
            paired_only,
            any_domain: paired_only,
            ..new_exposed_port(id.into())
        }
    }

    fn setup(
        cx: &mut TestAppContext,
        ports: Vec<ExposedPort>,
        pair: Option<PairRequest>,
    ) -> (Stores, Entity<ExposeScreen>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let ui = cx.new(Ui::new);
        let app = cx.new(|_| AppModel {
            rules: Some(Rules {
                exposed_ports: ports,
                exposed_ports_enabled: true,
                ..Rules::default()
            }),
            ..AppModel::default()
        });
        let flows = cx.new(|_| Flows::default());
        let devices = cx.new(|_| Devices {
            list: Some(DeviceList {
                token: "secret".into(),
                devices: Vec::new(),
            }),
        });
        let stores = Stores::new(&ui, &app, &flows);
        if let Some(pair) = pair {
            ui.update(cx, |ui, cx| {
                ui.open_tool_view(
                    RuleToolView::Expose,
                    ToolTarget {
                        pair: Some(pair),
                        ..ToolTarget::default()
                    },
                    cx,
                )
            });
        }
        let (stores2, devices2) = (Stores::new(&ui, &app, &flows), devices.clone());
        let (harness, cx) = cx.add_window_view(move |window, cx| Harness {
            screen: cx.new(|cx| ExposeScreen::new(stores2, devices2, window, cx)),
        });
        // Focus listeners (an input's blur) hear only an active window.
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let screen = harness.read_with(cx, |h, _| h.screen.clone());
        // Saves as the store does, without an engine.
        let saver: Saver = {
            let app = app.clone();
            Rc::new(move |rules, cx| {
                app.update(cx, |app, cx| {
                    app.rules = Some(rules);
                    cx.notify();
                });
                Task::ready(Ok(()))
            })
        };
        screen.update(cx, |screen, cx| {
            screen
                .editor
                .update(cx, |editor, _| editor.save_with(saver))
        });
        (stores, screen, cx)
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    fn draft(screen: &Entity<ExposeScreen>, cx: &mut VisualTestContext) -> ExposedPort {
        screen.read_with(cx, |screen, cx| {
            screen.editor.read(cx).draft().unwrap().clone()
        })
    }

    #[gpui::test]
    fn a_port_field_takes_digits_only(cx: &mut TestAppContext) {
        let (_, screen, cx) = setup(cx, vec![port("a", 4000, false)], None);
        click(cx, "expose-local-port");
        cx.simulate_keystrokes("cmd-a backspace");
        cx.simulate_input("8a0");
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).local_port, 80);
        let field = screen.read_with(cx, |screen, cx| {
            screen.form.read(cx).local_port.read(cx).value().to_string()
        });
        assert_eq!(field, "80");
        cx.simulate_input("99999");
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).local_port, 65535);
    }

    #[gpui::test]
    fn a_host_pasted_as_a_url_is_taken_apart_when_left(cx: &mut TestAppContext) {
        let (_, screen, cx) = setup(cx, vec![port("a", 4000, false)], None);
        click(cx, "expose-remote-host");
        cx.simulate_keystrokes("cmd-a backspace");
        cx.simulate_input("https://api.test:8443/v1");
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).remote_host, "https://api.test:8443/v1");
        click(cx, "expose-local-port");
        // Focus changes are told as the next frame is drawn.
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        let rule = draft(&screen, cx);
        assert_eq!(
            (rule.remote_host.as_str(), rule.remote_port),
            ("api.test", 8443)
        );
    }

    #[gpui::test]
    fn the_reaches_switch_keeps_the_domains_aside(cx: &mut TestAppContext) {
        let (_, screen, cx) = setup(cx, vec![port("a", 4000, false)], None);
        let form = screen.read_with(cx, |screen, _| screen.form.clone());
        let reach = |r, cx: &mut VisualTestContext| {
            form.update(cx, |form, cx| form.set_reach(r, cx));
            cx.run_until_parked();
        };
        reach(Reach::Several, cx);
        assert_eq!(draft(&screen, cx).targets.len(), 1);
        // A row is added and removed by click.
        click(cx, "expose-add-domain");
        assert_eq!(draft(&screen, cx).targets.len(), 2);
        click(cx, "expose-domain-host-1");
        cx.simulate_input("search.test");
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).targets[1].host, "search.test");
        reach(Reach::One, cx);
        assert!(draft(&screen, cx).targets.is_empty());
        assert!(cx.debug_bounds("expose-add-domain").is_none());
        reach(Reach::Several, cx);
        assert_eq!(draft(&screen, cx).targets[1].host, "search.test");
        // Any host asks for pairing with it.
        reach(Reach::Any, cx);
        let rule = draft(&screen, cx);
        assert!(rule.any_domain && rule.paired_only);
        assert!(cx.debug_bounds("expose-advanced").is_none());
    }

    #[gpui::test]
    fn advanced_and_the_pairing_tick_answer_clicks(cx: &mut TestAppContext) {
        let (_, screen, cx) = setup(cx, vec![port("a", 4000, false)], None);
        click(cx, "expose-advanced");
        let at = cx.debug_bounds("expose-advanced").unwrap();
        // The two settings unfold under it.
        let checkbox = gpui::point(
            at.origin.x + px(30.),
            at.origin.y + at.size.height + px(14.),
        );
        cx.simulate_click(checkbox, Modifiers::default());
        cx.run_until_parked();
        assert!(draft(&screen, cx).preserve_host);
        // The tick and its label, at the row's left: the rest of the row is no label.
        let row = cx.debug_bounds("expose-paired-only").unwrap();
        let tick = gpui::point(row.origin.x + px(7.), row.center().y);
        cx.simulate_click(tick, Modifiers::default());
        cx.run_until_parked();
        assert!(draft(&screen, cx).paired_only);
    }

    #[gpui::test]
    fn advanced_folds_again_after_a_trip_to_any_host(cx: &mut TestAppContext) {
        let (_, screen, cx) = setup(cx, vec![port("a", 4000, false)], None);
        let form = screen.read_with(cx, |screen, _| screen.form.clone());
        let open = |cx: &mut VisualTestContext| {
            form.read_with(cx, |form, _| {
                form.advanced.as_ref().is_some_and(|(_, o)| *o)
            })
        };
        click(cx, "expose-advanced");
        assert!(open(cx));
        for reach in [Reach::Any, Reach::One] {
            form.update(cx, |form, cx| form.set_reach(reach, cx));
            cx.run_until_parked();
        }
        assert!(!open(cx));
    }

    #[gpui::test]
    fn pair_scrolls_the_panel_into_view_when_it_wraps_under_the_form(cx: &mut TestAppContext) {
        let mut b = port("b", 4001, false);
        b.preserve_host = true;
        let ports = vec![port("a", 8888, true), b];
        let (stores, screen, cx) = setup(cx, ports, None);
        // The window's least size: the rail wraps under the form.
        cx.simulate_resize(gpui::size(px(900.), px(560.)));
        cx.run_until_parked();
        // The port with Advanced open makes the form tall.
        screen.update(cx, |screen, cx| {
            screen
                .editor
                .update(cx, |editor, cx| editor.select("b", cx))
        });
        cx.run_until_parked();
        let column = |cx: &mut VisualTestContext| {
            screen.read_with(cx, |screen, cx| screen.editor.read(cx).scroll().bounds())
        };
        let panel = cx.debug_bounds("pair-panel").unwrap();
        assert!(panel.top() >= column(cx).bottom(), "starts off screen");

        stores.ui.update(cx, |ui, cx| {
            ui.open_tool_view(
                RuleToolView::Expose,
                ToolTarget {
                    pair: Some(PairRequest { port: None }),
                    ..ToolTarget::default()
                },
                cx,
            )
        });
        for _ in 0..3 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        assert_eq!(draft(&screen, cx).id, "a");
        let (panel, view) = (cx.debug_bounds("pair-panel").unwrap(), column(cx));
        assert!(
            panel.top() >= view.top() && panel.top() < view.bottom(),
            "{panel:?} in {view:?}"
        );
        let focused = screen.update_in(cx, |screen, window, cx| {
            screen.pair.read(cx).focus.is_focused(window)
        });
        assert!(focused);
    }

    #[gpui::test]
    fn pair_with_no_port_starts_one_for_any_host(cx: &mut TestAppContext) {
        let (stores, screen, cx) = setup(cx, vec![], Some(PairRequest { port: None }));
        let rule = draft(&screen, cx);
        assert!(screen.read_with(cx, |s, cx| s.editor.read(cx).is_new()));
        assert_eq!(
            (rule.local_port, rule.any_domain, rule.paired_only),
            (8888, true, true)
        );
        assert!(stores.ui.read_with(cx, |ui, _| ui.toast.is_none()));
    }

    #[gpui::test]
    fn pair_names_a_port_or_says_there_is_none(cx: &mut TestAppContext) {
        let ports = vec![port("a", 4000, false), port("b", 8888, true)];
        let (stores, screen, cx) = setup(cx, ports, Some(PairRequest { port: Some(9999) }));
        assert_eq!(draft(&screen, cx).id, "b");
        assert_eq!(
            stores.ui.read_with(cx, |ui, _| ui.toast.clone()).as_deref(),
            Some("Nothing is exposed on port 9999")
        );
    }

    #[gpui::test]
    fn a_paired_only_port_shows_its_code_and_copies_its_endpoint(cx: &mut TestAppContext) {
        let ports = vec![port("a", 4000, false), port("b", 8888, true)];
        let (_, screen, cx) = setup(cx, ports, None);
        // Not paired-only: the ports that are, as buttons.
        assert!(cx.debug_bounds("pair-qr").is_none());
        click(cx, "pair-port-0");
        assert_eq!(draft(&screen, cx).id, "b");
        // No network known: the address is typed.
        assert!(cx.debug_bounds("pair-problem").is_some());
        click(cx, "pair-address");
        cx.simulate_input("10.0.0.5");
        cx.run_until_parked();
        assert!(cx.debug_bounds("pair-qr").is_some());
        click(cx, "pair-copy-endpoint");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("http://10.0.0.5:8888")
        );
        click(cx, "pair-copy-address");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("http://10.0.0.5:8888/proxyboy.gate/pair?token=secret")
        );
    }
}
