//! `PairPanel` of `src/features/expose/PairPanel.tsx`: the right rail of Exposed ports.
//! The QR code a device scans to be let into the selected port, when only paired devices
//! may use it, and the devices let in so far. The code holds the address of the port's
//! pair page with the secret token; asking for that page is what pairs a device.
//!
//! `PairCode`'s state (the network picked, an address typed by hand) is keyed by the port
//! shown, as React keys the component by it.

use std::cell::Cell;
use std::rc::Rc;

use chrono::TimeZone as _;
use gpui::{
    canvas, div, prelude::*, px, App, Bounds, Context, Entity, FocusHandle, Focusable as _,
    FontWeight, Pixels, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::select::{SelectEvent, SelectState};
use proxyboy_core::rules::ExposedPort;
use proxyboy_core::{Device, DeviceList, Network, NetworkKind};

use super::qr::{qr_code, Qr};
use super::{copy, line, paragraph, proxy_port, saved_ports, Span};
use crate::assets;
use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::ui::{ConnectPart, Ui};
use crate::screens::rules::RuleEditor;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::button::{button, ButtonSize, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::field::field;
use crate::widgets::icon_button::icon_button;
use crate::widgets::select::{select, select_state, Options, SelectOption};
use crate::widgets::tag::tag;
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::drafts::new_exposed_port;
use proxyboy_logic::expose_parts::{free_port, reach_line, FIRST_PORT};
use proxyboy_logic::format::new_id;
use proxyboy_logic::networks::{network_name, recommended_network, scan_hint};
use proxyboy_logic::pairing::{endpoint_url, pairing_url};
use proxyboy_logic::platform::{THIS_MACHINE, THIS_MACHINE_TITLE};

/// The choice of network that stands for an address typed by hand.
const OTHER: &str = "other";

pub struct PairPanel {
    editor: Entity<RuleEditor<ExposedPort>>,
    app: Entity<AppModel>,
    ui: Entity<Ui>,
    devices: Entity<Devices>,
    pub(super) focus: FocusHandle,
    /// The `pair` command asked for the panel: it takes the focus once it is on screen.
    focus_requested: bool,
    /// Where the panel was last painted, in the window.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The port `PairCode` is shown for; None while it is not shown.
    code_for: Option<String>,
    /// The network picked (its address, or `OTHER`); None for the engine's first.
    picked: Option<String>,
    typed: Entity<InputState>,
    network: Entity<SelectState<Options>>,
    network_options: Options,
    port: Entity<SelectState<Options>>,
    port_options: Options,
    /// The last code drawn, by what it holds.
    qr: Option<(String, Option<Rc<Qr>>)>,
    _subscriptions: Vec<Subscription>,
}

impl PairPanel {
    pub fn new(
        editor: Entity<RuleEditor<ExposedPort>>,
        app: Entity<AppModel>,
        ui: Entity<Ui>,
        devices: Entity<Devices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let typed = cx.new(|cx| input_state("192.168.1.10", window, cx));
        let network = cx.new(|cx| select_state(Vec::new(), OTHER, window, cx));
        let port = cx.new(|cx| select_state(Vec::new(), "", window, cx));
        let _subscriptions = vec![
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.observe(&devices, |_, _, cx| cx.notify()),
            cx.subscribe(&typed, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&network, |this, _, event: &SelectEvent<Options>, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    this.picked = Some(value.to_string());
                    cx.notify();
                }
            }),
            cx.subscribe(&port, |this, _, event: &SelectEvent<Options>, cx| {
                if let SelectEvent::Confirm(Some(id)) = event {
                    let id = id.to_string();
                    this.editor.update(cx, |editor, cx| editor.select(&id, cx));
                }
            }),
        ];
        Self {
            editor,
            app,
            ui,
            devices,
            focus: cx.focus_handle(),
            focus_requested: false,
            bounds: Rc::default(),
            code_for: None,
            picked: None,
            typed,
            network,
            network_options: Vec::new(),
            port,
            port_options: Vec::new(),
            qr: None,
            _subscriptions,
        }
    }

    /// Scrolls the panel into view and gives it the focus, once it is on screen.
    pub fn request_focus(&mut self, cx: &mut Context<Self>) {
        self.focus_requested = true;
        cx.notify();
    }

    fn toast(&self, message: String, cx: &mut App) {
        self.ui.update(cx, |ui, cx| ui.show_toast(message, cx));
    }

    /// As the old Pair dialog offered: a port for any host on the usual number, limited
    /// to paired devices.
    fn make_port(&mut self, cx: &mut Context<Self>) {
        let Some(mut rules) = self.app.read(cx).rules.clone() else {
            return;
        };
        let rule = ExposedPort {
            local_port: free_port(
                &rules.exposed_ports,
                proxy_port(self.app.read(cx)),
                FIRST_PORT,
            ),
            any_domain: true,
            paired_only: true,
            ..new_exposed_port(new_id())
        };
        let id = rule.id.clone();
        rules.exposed_ports.push(rule);
        let saved = self.app.update(cx, |app, cx| app.save_rules(rules, cx));
        let (app, editor) = (self.app.clone(), self.editor.clone());
        cx.spawn(async move |_, cx| {
            let _ = saved.await;
            let there = app.read_with(cx, |app, _| {
                saved_ports(app).iter().any(|other| other.id == id)
            });
            if there {
                editor.update(cx, |editor, cx| editor.select(&id, cx));
            }
        })
        .detach();
    }

    /// The select's options and choice follow what they show.
    fn sync_select(
        state: &Entity<SelectState<Options>>,
        cached: &mut Options,
        options: Options,
        value: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *cached != options {
            *cached = options.clone();
            state.update(cx, |select, cx| select.set_items(options, window, cx));
        }
        if state.read(cx).selected_value().map(|v| v.as_ref()) != Some(value) {
            let value = SharedString::from(value.to_string());
            state.update(cx, |select, cx| {
                select.set_selected_value(&value, window, cx)
            });
        }
    }

    fn qr(&mut self, link: &str) -> Option<Rc<Qr>> {
        if self.qr.as_ref().is_none_or(|(of, _)| of != link) {
            self.qr = Some((link.to_string(), Qr::new(link).map(Rc::new)));
        }
        self.qr.as_ref().and_then(|(_, qr)| qr.clone())
    }
}

/// Why there is no code to show for a port, and whether Settings can help; None when
/// there is one.
fn problem(
    rule: &ExposedPort,
    address: &str,
    app: &AppModel,
    list: Option<&DeviceList>,
) -> Option<(String, bool)> {
    let allow_lan = app.settings.as_ref().is_none_or(|s| s.allow_lan);
    let tool_enabled = app.rules.as_ref().is_some_and(|r| r.exposed_ports_enabled);
    let listener = app.status.as_ref().and_then(|status| {
        status
            .engine
            .exposed_listeners
            .iter()
            .find(|l| l.rule_id == rule.id)
    });
    if !allow_lan {
        return Some((format!("Other devices cannot reach {THIS_MACHINE}. Allow phones and other devices to connect in Settings."), true));
    }
    if !tool_enabled {
        return Some(("Exposed ports are switched off, so nothing listens on this port. Switch them on at the top of the list.".into(), false));
    }
    if !rule.enabled {
        return Some((
            "This port is switched off, so nothing listens on it. Switch it on in the list.".into(),
            false,
        ));
    }
    if let Some(error) = listener.and_then(|l| l.error.as_ref().filter(|e| !e.is_empty())) {
        return Some((format!("The port is not open: {error}."), false));
    }
    if address.trim().is_empty() {
        return Some((
            format!("Enter the address of {THIS_MACHINE} on the network the device is on."),
            false,
        ));
    }
    if list.is_none() {
        return Some(("Loading the pairing code…".into(), false));
    }
    None
}

/// `new Date(device.pairedAt).toLocaleString()` as en-US writes it (PLAN.md: dates stay
/// en-US).
fn paired_at(ms: u64) -> String {
    chrono::Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|t| t.format("%-m/%-d/%Y, %-I:%M:%S %p").to_string())
        .unwrap_or_default()
}

impl Render for PairPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        if self.focus_requested {
            // Once this frame is painted, where the panel is known: scrolled into view
            // (`block: 'nearest'`) and focused without scrolling (`onFocused`). After the
            // frame also because the rule screen takes the focus as it first appears.
            self.focus_requested = false;
            let (focus, bounds, editor) =
                (self.focus.clone(), self.bounds.clone(), self.editor.clone());
            window.on_next_frame(move |window, cx| {
                editor.read(cx).scroll_into_view(bounds.get());
                window.focus(&focus, cx);
                window.refresh();
            });
        }
        let (draft, is_new, rules) = {
            let editor = self.editor.read(cx);
            (
                editor.draft().cloned(),
                editor.is_new(),
                editor.rules(cx).to_vec(),
            )
        };
        // The port as it is saved: that is what listens, and what a code can point at.
        let saved = draft
            .as_ref()
            .filter(|_| !is_new)
            .and_then(|draft| rules.iter().find(|rule| rule.id == draft.id).cloned());
        let paired: Vec<ExposedPort> = rules.iter().filter(|r| r.paired_only).cloned().collect();

        let body = match saved.filter(|saved| saved.paired_only) {
            Some(saved) => self.pair_code(&saved, &paired, &t, window, cx),
            None => {
                self.code_for = None;
                let proxy = proxy_port(self.app.read(cx));
                let editor = self.editor.clone();
                let this = cx.entity();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(if is_new && draft.as_ref().is_some_and(|d| d.paired_only) {
                        div().child("Save this port to show its code.")
                    } else {
                        div().child("This port is open to every device, paired or not. Tick “Only paired devices may use it” to limit it to the devices you pair here.")
                    })
                    .map(|this_div| {
                        if paired.is_empty() {
                            this_div.child("No port asks for pairing yet.").child(
                                div().flex().child(
                                    button("pair-make-port")
                                        .on_click(move |_, _, cx| {
                                            this.update(cx, |this, cx| this.make_port(cx))
                                        })
                                        .child(format!(
                                            "Make a port for any host on {}",
                                            free_port(&rules, proxy, FIRST_PORT)
                                        )),
                                ),
                            )
                        } else {
                            this_div.child("These ports ask for pairing:").child(
                                div().flex().flex_col().gap(px(6.)).children(
                                    paired.iter().enumerate().map(|(i, port)| {
                                        let (editor, id) = (editor.clone(), port.id.clone());
                                        div()
                                            .flex()
                                            .debug_selector(move || format!("pair-port-{i}"))
                                            .child(button(SharedString::from(format!("pair-port-{i}")))
                                            .flex_1()
                                            .variant(ButtonVariant::Ghost)
                                            .justify_start()
                                            .font_family(assets::MONO)
                                            .on_click(move |_, _, cx| {
                                                editor.update(cx, |editor, cx| {
                                                    editor.select(&id, cx)
                                                })
                                            })
                                            .child(format!(
                                                ":{} → {}",
                                                port.local_port,
                                                reach_line(port)
                                            )))
                                    }),
                                ),
                            )
                        }
                    })
                    .into_any_element()
            }
        };

        // `<section tabIndex={-1} aria-label="Pair a device" className="flex flex-col
        // gap-3.5 rounded-lg border border-line bg-panel p-[18px] outline-none
        // focus-visible:border-wire">`
        let wire = t.wire;
        div()
            .id("pair-panel")
            .debug_selector(|| "pair-panel".into())
            .track_focus(&self.focus)
            .relative()
            .child({
                let cell = self.bounds.clone();
                // Over the whole panel, border included: an absolute child without
                // insets would sit at the padding's edge.
                canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .top(px(-1.))
                    .left(px(-1.))
                    .right(px(-1.))
                    .bottom(px(-1.))
            })
            .role(gpui::Role::Region)
            .aria_label("Pair a device")
            .flex()
            .flex_col()
            .gap(px(14.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .p(px(18.))
            .focus_visible(move |s| s.border_color(wire))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(tag("pair"))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Scan to pair a device"),
                    ),
            )
            .child(body)
            .child(self.paired(&t, cx))
            .child(line(
                12.,
                t.muted,
                "Pairing keeps other people on the network off the port. It is not a login: the code and the traffic cross the network in plain HTTP.",
            ))
    }
}

impl PairPanel {
    /// `PairCode`: the code, its address and what goes with it, for a port that only
    /// paired devices may use.
    fn pair_code(
        &mut self,
        rule: &ExposedPort,
        ports: &[ExposedPort],
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if self.code_for.as_deref() != Some(rule.id.as_str()) {
            // Shown for another port: as a component mounted anew.
            self.code_for = Some(rule.id.clone());
            self.picked = None;
            self.typed
                .update(cx, |typed, cx| typed.set_value("", window, cx));
            // Networks come and go (a VPN switched on, another Wi-Fi): look again when
            // the code is shown.
            // (Without an engine, as in the tests, there is nothing to ask.)
            if cx.has_global::<crate::bridge::Host>() {
                let app = self.app.clone();
                cx.defer(move |cx| app.update(cx, |app, cx| app.refresh_status(cx).detach()));
            }
        }
        let networks: Vec<Network> = self
            .app
            .read(cx)
            .status
            .as_ref()
            .map(|s| s.engine.networks.clone())
            .unwrap_or_default();
        let list = self.devices.read(cx).list.clone();
        // The code holds one of this Mac's addresses, and only a device on that network
        // can use it: with a VPN up a phone on the Wi-Fi cannot reach the VPN address. The
        // engine lists the likeliest network first; another one, or an address typed by
        // hand, can be picked.
        let network: Option<Network> = if self.picked.as_deref() == Some(OTHER) {
            None
        } else {
            networks
                .iter()
                .find(|n| Some(n.ip.as_str()) == self.picked.as_deref())
                .or(networks.first())
                .cloned()
        };
        let typed = self.typed.read(cx).value().to_string();
        let address = network.as_ref().map_or(typed, |n| n.ip.clone());
        let problem = problem(rule, &address, self.app.read(cx), list.as_ref());

        let endpoint = endpoint_url(address.trim(), rule.local_port);
        let link = list
            .as_ref()
            .map(|list| pairing_url(address.trim(), rule.local_port, &list.token))
            .unwrap_or_default();
        // The token is a secret of sorts: the line under the code stops where it starts.
        let shown = match link.find("token=") {
            Some(at) => format!("{}token=…", &link[..at]),
            None => link.clone(),
        };

        // The selects.
        let recommended = recommended_network(&networks).map(|n| n.ip.clone());
        let mut options: Options = networks
            .iter()
            .map(|n| {
                let tail = if recommended.as_deref() == Some(n.ip.as_str()) && networks.len() > 1 {
                    " (recommended)"
                } else {
                    ""
                };
                SelectOption::new(
                    n.ip.clone(),
                    format!("{} · {}{tail}", network_name(n), n.ip),
                )
            })
            .collect();
        options.push(SelectOption::new(OTHER, "Other address…"));
        let value = network.as_ref().map_or(OTHER.to_string(), |n| n.ip.clone());
        Self::sync_select(
            &self.network,
            &mut self.network_options,
            options,
            &value,
            window,
            cx,
        );
        if ports.len() > 1 {
            let options: Options = ports
                .iter()
                .map(|port| {
                    SelectOption::new(
                        port.id.clone(),
                        format!(":{} → {}", port.local_port, reach_line(port)),
                    )
                })
                .collect();
            Self::sync_select(
                &self.port,
                &mut self.port_options,
                options,
                &rule.id,
                window,
                cx,
            );
        }

        let qr = if problem.is_none() {
            self.qr(&link)
        } else {
            None
        };
        let ui = self.ui.clone();
        let code = match &problem {
            // Dark on white in both themes, the one literal white in the app: scanners
            // expect a light quiet zone around dark modules, and a code drawn in the dark
            // theme's colours does not scan reliably.
            None => div()
                .self_center()
                .rounded(px(6.))
                .bg(gpui::white())
                .p(px(8.))
                .map(|this| match qr {
                    Some(qr) => this.child(qr_code(qr, 160.)),
                    None => this.child(div().size(px(160.))),
                })
                .into_any_element(),
            Some((text, settings)) => {
                let open = ui.clone();
                div()
                    .debug_selector(|| "pair-problem".into())
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .self_center()
                    .size(px(176.))
                    .rounded(px(6.))
                    .border_1()
                    .border_dashed()
                    .border_color(t.strong)
                    .bg(t.raised)
                    .px(px(12.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(text.clone())
                    .when(*settings, |this| {
                        this.child(
                            button("pair-open-settings")
                                .size(ButtonSize::Xs)
                                .variant(ButtonVariant::Ghost)
                                .on_click(move |_, _, cx| {
                                    open.update(cx, |ui, cx| {
                                        ui.open_connect(Some(ConnectPart::Settings), cx)
                                    })
                                })
                                .child("Open Settings"),
                        )
                    })
                    .into_any_element()
            }
        };

        let vpn = network.as_ref().is_some_and(|n| n.kind == NetworkKind::Vpn);
        let (copy_ui, copy_link) = (ui.clone(), link.clone());
        let reset = self.devices.clone();
        let (endpoint_ui, endpoint_text) = (ui.clone(), endpoint.clone());
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(code)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .debug_selector(|| "pair-network".into())
                            .child(
                                select(&self.network, false, false, cx)
                                    .w_full()
                                    .accessibility_label("The network the device is on"),
                            ),
                    )
                    .when(network.is_none(), |this| {
                        this.child(
                            div()
                                .debug_selector(|| "pair-address".into())
                                .child(
                                    text_input(&self.typed, false, false, cx)
                                        .w_full()
                                        .aria_label(format!("{THIS_MACHINE_TITLE}'s address")),
                                ),
                        )
                    })
                    .child(line(
                        11.,
                        if vpn { t.warn } else { t.faint },
                        scan_hint(network.as_ref()),
                    )),
            )
            .child(
                div()
                    .id("pair-link")
                    .debug_selector(|| "pair-link".into())
                    .text_center()
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.muted)
                    .when(problem.is_none(), |this| {
                        this.tooltip(tooltip("Opening this address on a device pairs that device"))
                    })
                    .child(if problem.is_some() { endpoint.clone() } else { shown }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div().flex().flex_1().debug_selector(|| "pair-copy-address".into()).child(
                        button("pair-copy-address")
                            .flex_1()
                            .disabled(problem.is_some())
                            .title("The address inside the code. Opening it on a device pairs that device.")
                            .on_click(move |_, _, cx| {
                                copy(&copy_ui, copy_link.clone(), "the pairing address", cx)
                            })
                            .child("Copy address"),
                    ))
                    .child(
                        button("pair-new-code")
                            .flex_1()
                            .variant(ButtonVariant::Ghost)
                            .disabled(list.is_none())
                            .title("Anyone who scans the code can use the port: make a new one if it got around. Codes shown or photographed before stop working; devices already paired stay paired.")
                            .on_click(move |_, _, cx| {
                                reset.update(cx, |devices, cx| devices.reset_token(cx))
                            })
                            .child("New code"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(ports.len() > 1, |this| {
                        this.child(
                            field("pair-port", "Port")
                                .focus(self.port.focus_handle(cx))
                                .child(select(&self.port, false, false, cx).w_full()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap(px(6.))
                            .child(line(11., t.muted, "Endpoint"))
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .font_family(assets::MONO)
                                            .text_size(px(11.))
                                            .child(endpoint.clone()),
                                    )
                                    .child(
                                        div().debug_selector(|| "pair-copy-endpoint".into()).child(
                                        icon_button("pair-copy-endpoint", "copy", px(13.), "Copy the endpoint")
                                            .on_click(move |_, _, cx| {
                                                copy(&endpoint_ui, endpoint_text.clone(), "the endpoint", cx)
                                            }),
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(t.faint)
                                    .child(if rule.any_domain {
                                        paragraph(vec![Span::plain(
                                            "The app puts this in front of each URL it calls.",
                                        )])
                                    } else {
                                        paragraph(vec![
                                            Span::plain("The app sends its requests here and they go on to "),
                                            Span::mono(rule.remote_host.clone(), t.muted),
                                            Span::plain("."),
                                        ])
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// `Paired`: the paired devices, each with Remove. Devices are paired with the Mac,
    /// not with one port, so the list is the same for every port.
    fn paired(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let devices: Vec<Device> = self
            .devices
            .read(cx)
            .list
            .as_ref()
            .map(|list| list.devices.clone())
            .unwrap_or_default();
        let this = cx.entity();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .border_t_1()
            .border_color(t.line)
            .pt(px(12.))
            .child(caption("Paired"))
            .when(devices.is_empty(), |this| {
                this.child(line(
                    12.,
                    t.faint,
                    format!("No device has paired yet. {THIS_MACHINE_TITLE} never needs to."),
                ))
            })
            .children(devices.into_iter().enumerate().map(|(i, device)| {
                let ip = device.ip.to_string();
                let name = device.name.clone();
                let label = format!(
                    "Remove {}",
                    if name.is_empty() {
                        ip.as_str()
                    } else {
                        name.as_str()
                    }
                );
                let title = format!(
                    "{}, paired {}",
                    if name.is_empty() {
                        "No name"
                    } else {
                        name.as_str()
                    },
                    paired_at(device.paired_at)
                );
                let (this, remove_ip) = (this.clone(), ip.clone());
                div()
                    .id(SharedString::from(format!("paired-{i}")))
                    .flex()
                    .h(px(30.))
                    .items_center()
                    .gap(px(8.))
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .tooltip(tooltip(title))
                    .child(div().flex_none().child(ip))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_color(t.muted)
                            .child(paragraph(if name.is_empty() {
                                vec![
                                    Span::plain("· "),
                                    Span {
                                        text: "no name".into(),
                                        color: Some(t.faint),
                                        ..Span::default()
                                    },
                                ]
                            } else {
                                vec![Span::plain(format!("· {name}"))]
                            })),
                    )
                    .child(
                        button(SharedString::from(format!("paired-remove-{i}")))
                            .size(ButtonSize::Xs)
                            .variant(ButtonVariant::Ghost)
                            .aria_label(label)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    let removed = this
                                        .devices
                                        .update(cx, |devices, cx| devices.remove(&remove_ip, cx));
                                    if let Err(error) = removed {
                                        this.toast(
                                            format!("Could not remove the device: {error}"),
                                            cx,
                                        );
                                    }
                                })
                            })
                            .child("Remove"),
                    )
            }))
    }
}
