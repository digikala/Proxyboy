//! `PairPanel`, from `crates/proxyboy-app/src/screens/expose/pair_panel.rs`
//! (PairPanel.tsx): the rail of Exposed ports. The QR code a device scans to be let into
//! the selected port, when only paired devices may use it, and the devices let in so
//! far. The code holds the address of the port's pair page with the secret token; asking
//! for that page is what pairs a device.
//!
//! `PairCode`'s state (the network picked, an address typed by hand) is keyed by the port
//! shown, as React keys the component by it: shown for another port, it starts again and
//! the networks are asked for again (a VPN switched on, another Wi-Fi).

use crossterm::event::{Event, KeyEvent};
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Borders};
use ratatui::Frame;

use proxyboy_core::rules::ExposedPort;
use proxyboy_core::{DeviceList, Network, NetworkKind};
use proxyboy_logic::drafts::new_exposed_port;
use proxyboy_logic::expose_parts::{free_port, reach_line, FIRST_PORT};
use proxyboy_logic::format::new_id;
use proxyboy_logic::networks::{network_name, recommended_network, scan_hint};
use proxyboy_logic::pairing::{endpoint_url, pairing_url};
use proxyboy_logic::platform::{THIS_MACHINE, THIS_MACHINE_TITLE};

use super::layout::{
    self, caption, cell, centred, gap, lines, paragraph, run, wrap, Ctl, Item, Text, Tone,
};
use super::qr::Qr;
use super::{stop, ExposeState, ExposeStop, FieldId, SelectId, Snap};
use crate::model::rules::RuleEditor;
use crate::model::ui::ConnectPart;
use crate::model::Focus;
use crate::msg::HostRequest;
use crate::screens::rules::editor::{self, Env};
use crate::screens::rules::specs::EXPOSE;
use crate::theme::Theme;
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::select::{Select, SelectOption};
use crate::widgets::{is_activate, WidgetEvent};

/// The choice of network that stands for an address typed by hand.
pub const OTHER: &str = "other";

/// The rail's narrowest beside the form (`railWidth`, 340 px).
const MIN_W: u16 = 34;

/// The port as it is saved, when only paired devices may use it: that is what listens,
/// and what a code can point at.
fn saved_paired(e: &RuleEditor<ExposedPort>) -> Option<ExposedPort> {
    e.saved(&e.expose.snap.saved)
        .filter(|rule| rule.paired_only)
}

fn paired_ports(st: &ExposeState) -> Vec<ExposedPort> {
    st.snap
        .saved
        .iter()
        .filter(|rule| rule.paired_only)
        .cloned()
        .collect()
}

/// What `PairCode` shows for a port.
struct Code {
    rule: ExposedPort,
    /// The ports that ask for pairing.
    ports: Vec<ExposedPort>,
    networks: Vec<Network>,
    /// The network picked; None for an address typed by hand.
    network: Option<Network>,
    /// Why there is no code, and whether Settings can help.
    problem: Option<(String, bool)>,
    endpoint: String,
    link: String,
    /// The link without its token.
    shown: String,
    loaded: bool,
}

fn code(e: &RuleEditor<ExposedPort>) -> Option<Code> {
    let st = &e.expose;
    let rule = saved_paired(e)?;
    let networks = st.snap.networks.clone();
    // The code holds one of this Mac's addresses, and only a device on that network can
    // use it. The engine lists the likeliest network first; another one, or an address
    // typed by hand, can be picked.
    let network = if st.picked.as_deref() == Some(OTHER) {
        None
    } else {
        networks
            .iter()
            .find(|n| Some(n.ip.as_str()) == st.picked.as_deref())
            .or(networks.first())
            .cloned()
    };
    let address = network
        .as_ref()
        .map_or_else(|| st.typed.text().to_string(), |n| n.ip.clone());
    let list = st.snap.devices.as_ref();
    let problem = problem(&rule, &address, &st.snap);
    let endpoint = endpoint_url(address.trim(), rule.local_port);
    let link = list
        .map(|list| pairing_url(address.trim(), rule.local_port, &list.token))
        .unwrap_or_default();
    // The token is a secret of sorts: the line under the code stops where it starts.
    let shown = match link.find("token=") {
        Some(at) => format!("{}token=…", &link[..at]),
        None => link.clone(),
    };
    Some(Code {
        rule,
        ports: paired_ports(st),
        networks,
        network,
        problem,
        endpoint,
        link,
        shown,
        loaded: list.is_some(),
    })
}

/// Why there is no code to show for a port, and whether Settings can help; None when
/// there is one.
fn problem(rule: &ExposedPort, address: &str, snap: &Snap) -> Option<(String, bool)> {
    let listener = snap.listeners.iter().find(|l| l.rule_id == rule.id);
    if !snap.allow_lan {
        return Some((format!("Other devices cannot reach {THIS_MACHINE}. Allow phones and other devices to connect in Settings."), true));
    }
    if !snap.tool_enabled {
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
    if snap.devices.is_none() {
        return Some(("Loading the pairing code…".into(), false));
    }
    None
}

/// The select's options and choice follow what they show; an open list stays open.
fn sync_select(select: &mut Select, options: Vec<SelectOption>, value: &str) {
    if select.options != options {
        select.options = options;
        select.highlighted = select
            .highlighted
            .min(select.options.len().saturating_sub(1));
    }
    let at = select.options.iter().position(|o| o.value == value);
    if select.selected != at {
        select.selected = at;
        if !select.open {
            select.highlighted = at.unwrap_or(0);
        }
    }
}

fn network_options(networks: &[Network]) -> Vec<SelectOption> {
    let recommended = recommended_network(networks).map(|n| n.ip.clone());
    let mut options: Vec<SelectOption> = networks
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
    options
}

/// After every message: the code's state is keyed by the port shown, the selects follow
/// the networks and the ports, and the code is made again when what it holds changed.
pub fn sync(e: &mut RuleEditor<ExposedPort>, env: &mut Env) {
    match saved_paired(e) {
        Some(rule) if e.expose.code_for.as_deref() != Some(rule.id.as_str()) => {
            e.expose.code_for = Some(rule.id.clone());
            e.expose.picked = None;
            e.expose.typed.set_text("");
            env.requests.push(HostRequest::GetStatus);
            *env.dirty = true;
        }
        Some(_) => {}
        None => {
            e.expose.code_for = None;
            e.expose.qr = None;
        }
    }
    let Some(c) = code(e) else {
        return;
    };
    let value = c
        .network
        .as_ref()
        .map_or(OTHER.to_string(), |n| n.ip.clone());
    sync_select(&mut e.expose.network, network_options(&c.networks), &value);
    if c.ports.len() > 1 {
        let options = c
            .ports
            .iter()
            .map(|port| {
                SelectOption::new(
                    port.id.clone(),
                    format!(":{} → {}", port.local_port, reach_line(port)),
                )
            })
            .collect();
        sync_select(&mut e.expose.port, options, &c.rule.id);
    }
    if c.problem.is_none() && e.expose.qr.as_ref().is_none_or(|(of, _)| *of != c.link) {
        e.expose.qr = Some((c.link.clone(), Qr::new(&c.link)));
        *env.dirty = true;
    }
}

/// The columns the panel wants beside the form: room for its code in its frame.
pub fn width(st: &ExposeState) -> u16 {
    let code = st
        .qr
        .as_ref()
        .and_then(|(_, qr)| qr.as_ref())
        .map_or(0, |qr| qr.cells as u16);
    (code + 4).max(MIN_W)
}

/// The panel's stops: the panel itself while it has the focus, then its controls.
pub fn stops(e: &RuleEditor<ExposedPort>) -> Vec<ExposeStop> {
    let st = &e.expose;
    let mut stops = Vec::new();
    if st.snap.focus == stop(ExposeStop::Pair) {
        stops.push(ExposeStop::Pair);
    }
    match code(e) {
        Some(c) => {
            if c.problem.as_ref().is_some_and(|(_, settings)| *settings) {
                stops.push(ExposeStop::OpenSettings);
            }
            stops.push(ExposeStop::Network);
            if c.network.is_none() {
                stops.push(ExposeStop::Address);
            }
            if c.problem.is_none() {
                stops.push(ExposeStop::CopyAddress);
            }
            if c.loaded {
                stops.push(ExposeStop::NewCode);
            }
            if c.ports.len() > 1 {
                stops.push(ExposeStop::Port);
            }
            stops.push(ExposeStop::CopyEndpoint);
        }
        None => {
            let paired = paired_ports(st);
            if paired.is_empty() {
                stops.push(ExposeStop::MakePort);
            } else {
                stops.extend((0..paired.len()).map(ExposeStop::PortButton));
            }
        }
    }
    let count = st.snap.devices.as_ref().map_or(0, |l| l.devices.len());
    stops.extend((0..count).map(ExposeStop::RemoveDevice));
    stops
}

/// The panel's content in `w` columns (its frame and padding outside them).
fn items(e: &RuleEditor<ExposedPort>, focus: Focus, w: u16) -> Vec<Item> {
    let st = &e.expose;
    let on = |s: ExposeStop| focus == stop(s);
    let mut items = vec![Item::Row(vec![cell(
        0,
        w,
        Ctl::Text(vec![
            run(" pair ", Tone::Tag),
            run(" ", Tone::Text),
            run("Scan to pair a device", Tone::Bold),
        ]),
        None,
    )])];
    items.push(gap());
    match code(e) {
        Some(c) => items.extend(pair_code(&c, st, &on, w)),
        None => {
            let draft_paired = e.draft.as_ref().is_some_and(|d| d.paired_only);
            let text = if e.is_new && draft_paired {
                "Save this port to show its code.".to_string()
            } else {
                "This port is open to every device, paired or not. Tick \"Only paired devices may use it\" to limit it to the devices you pair here.".to_string()
            };
            items.push(paragraph(0, vec![run(text, Tone::Muted)], w));
            items.push(gap());
            let paired = paired_ports(st);
            if paired.is_empty() {
                let port = free_port(&st.snap.saved, st.snap.proxy_port, FIRST_PORT);
                items.push(paragraph(
                    0,
                    vec![run("No port asks for pairing yet.", Tone::Muted)],
                    w,
                ));
                items.push(gap());
                let b = button(format!("Make a port for any host on {port}"))
                    .focused(on(ExposeStop::MakePort));
                items.push(Item::Row(vec![cell(
                    0,
                    b.width().min(w),
                    Ctl::Button(b),
                    Some(ExposeStop::MakePort),
                )]));
            } else {
                items.push(paragraph(
                    0,
                    vec![run("These ports ask for pairing:", Tone::Muted)],
                    w,
                ));
                for (i, port) in paired.iter().enumerate() {
                    let b = button(format!(":{} → {}", port.local_port, reach_line(port)))
                        .variant(ButtonVariant::Ghost)
                        .focused(on(ExposeStop::PortButton(i)));
                    items.push(Item::Row(vec![cell(
                        0,
                        b.width().min(w),
                        Ctl::Button(b),
                        Some(ExposeStop::PortButton(i)),
                    )]));
                }
            }
        }
    }
    items.extend(paired(st.snap.devices.as_ref(), &on, w));
    items.push(gap());
    items.push(paragraph(
        0,
        vec![run(
            "Pairing keeps other people on the network off the port. It is not a login: the code and the traffic cross the network in plain HTTP.",
            Tone::Muted,
        )],
        w,
    ));
    items
}

/// `PairCode`: the code, its address and what goes with it.
fn pair_code(c: &Code, st: &ExposeState, on: &dyn Fn(ExposeStop) -> bool, w: u16) -> Vec<Item> {
    let mut items = Vec::new();
    match &c.problem {
        None => {
            let qr = st
                .qr
                .as_ref()
                .filter(|(of, _)| *of == c.link)
                .and_then(|(_, qr)| qr.as_ref());
            match qr {
                Some(qr) => {
                    let rows = qr
                        .text_rows()
                        .into_iter()
                        .map(|row| centred(vec![run(row, Tone::Qr)], w))
                        .collect();
                    items.push(Item::Lines(rows, None));
                }
                // Too much for a code: the room it would take, empty.
                None => items.push(gap()),
            }
        }
        Some((text, settings)) => items.extend(problem_box(text, *settings, on, w)),
    }
    items.push(gap());
    items.push(Item::Row(vec![cell(
        0,
        w,
        Ctl::Select(SelectId::Network),
        Some(ExposeStop::Network),
    )]));
    if c.network.is_none() {
        items.push(Item::Row(vec![cell(
            0,
            w,
            Ctl::Field(FieldId::Address),
            Some(ExposeStop::Address),
        )]));
    }
    let vpn = c
        .network
        .as_ref()
        .is_some_and(|n| n.kind == NetworkKind::Vpn);
    items.push(paragraph(
        0,
        vec![run(
            scan_hint(c.network.as_ref()),
            if vpn { Tone::Warn } else { Tone::Faint },
        )],
        w,
    ));
    items.push(gap());
    let link = if c.problem.is_some() {
        &c.endpoint
    } else {
        &c.shown
    };
    items.push(Item::Lines(
        wrap(&[run(link.clone(), Tone::Muted)], w)
            .into_iter()
            .map(|line| centred(line, w))
            .collect(),
        None,
    ));
    items.push(gap());
    let copy = button("Copy address")
        .disabled(c.problem.is_some())
        .focused(on(ExposeStop::CopyAddress));
    let new_code = button("New code")
        .variant(ButtonVariant::Ghost)
        .disabled(!c.loaded)
        .focused(on(ExposeStop::NewCode));
    let half = w / 2;
    items.push(Item::Row(vec![
        cell(
            0,
            copy.width().min(half),
            Ctl::Button(copy),
            Some(ExposeStop::CopyAddress),
        ),
        cell(
            half,
            new_code.width().min(w - half),
            Ctl::Button(new_code),
            Some(ExposeStop::NewCode),
        ),
    ]));
    if c.ports.len() > 1 {
        items.push(gap());
        let tone = if on(ExposeStop::Port) {
            Tone::Wire
        } else {
            Tone::Muted
        };
        items.push(lines(
            0,
            vec![vec![run("Port", tone)]],
            Some(ExposeStop::Port),
        ));
        items.push(Item::Row(vec![cell(
            0,
            w,
            Ctl::Select(SelectId::Port),
            Some(ExposeStop::Port),
        )]));
    }
    items.push(gap());
    items.push(lines(0, vec![vec![run("Endpoint", Tone::Muted)]], None));
    let ring = if on(ExposeStop::CopyEndpoint) {
        Tone::Wire
    } else {
        Tone::Faint
    };
    let copy_w = 6;
    items.push(Item::Row(vec![
        cell(
            0,
            w.saturating_sub(copy_w + 1),
            Ctl::Text(vec![run(c.endpoint.clone(), Tone::Text)]),
            None,
        ),
        cell(
            w.saturating_sub(copy_w),
            copy_w,
            Ctl::Text(vec![
                run("[", ring),
                run("copy", Tone::Muted),
                run("]", ring),
            ]),
            Some(ExposeStop::CopyEndpoint),
        ),
    ]));
    let note = if c.rule.any_domain {
        vec![run(
            "The app puts this in front of each URL it calls.",
            Tone::Faint,
        )]
    } else {
        vec![
            run(
                "The app sends its requests here and they go on to ",
                Tone::Faint,
            ),
            run(c.rule.remote_host.clone(), Tone::Muted),
            run(".", Tone::Faint),
        ]
    };
    items.push(paragraph(0, note, w));
    items
}

/// Why there is no code, where the code would be: a dashed box, with Open Settings when
/// Settings can help.
fn problem_box(text: &str, settings: bool, on: &dyn Fn(ExposeStop) -> bool, w: u16) -> Vec<Item> {
    let box_w = w.clamp(8, MIN_W - 4);
    let x0 = (w - box_w.min(w)) / 2;
    let inner = box_w.saturating_sub(4);
    let edge = |left: &str, right: &str| -> (u16, Text) {
        (
            x0,
            vec![run(
                format!(
                    "{left}{}{right}",
                    "┄".repeat(box_w.saturating_sub(2) as usize)
                ),
                Tone::Strong,
            )],
        )
    };
    let side_line = |content: Text| -> (u16, Text) {
        let (pad, content) = centred(content, inner);
        let used = pad + layout::text_width(&content);
        let mut line = vec![
            run("┆ ", Tone::Strong),
            run(" ".repeat(pad as usize), Tone::Text),
        ];
        line.extend(content);
        line.push(run(
            " ".repeat(inner.saturating_sub(used) as usize),
            Tone::Text,
        ));
        line.push(run(" ┆", Tone::Strong));
        (x0, line)
    };
    let mut top = vec![edge("┌", "┐"), side_line(Vec::new())];
    top.extend(
        wrap(&[run(text, Tone::Muted)], inner)
            .into_iter()
            .map(side_line),
    );
    let mut items = vec![Item::Lines(top, None)];
    if settings {
        items.push(Item::Lines(vec![side_line(Vec::new())], None));
        let b = button("Open Settings")
            .variant(ButtonVariant::Ghost)
            .focused(on(ExposeStop::OpenSettings));
        let bw = b.width().min(inner);
        items.push(Item::Row(vec![
            cell(x0, 1, Ctl::Text(vec![run("┆", Tone::Strong)]), None),
            cell(
                x0 + 2 + (inner - bw) / 2,
                bw,
                Ctl::Button(b),
                Some(ExposeStop::OpenSettings),
            ),
            cell(
                x0 + box_w - 1,
                1,
                Ctl::Text(vec![run("┆", Tone::Strong)]),
                None,
            ),
        ]));
    }
    items.push(Item::Lines(
        vec![side_line(Vec::new()), edge("└", "┘")],
        None,
    ));
    items
}

/// `Paired`: the paired devices, each with Remove. Devices are paired with the Mac, not
/// with one port, so the list is the same for every port.
fn paired(devices: Option<&DeviceList>, on: &dyn Fn(ExposeStop) -> bool, w: u16) -> Vec<Item> {
    let mut items = vec![
        gap(),
        lines(0, vec![vec![run("─".repeat(w as usize), Tone::Line)]], None),
        caption("Paired"),
    ];
    let list = devices.map(|l| l.devices.clone()).unwrap_or_default();
    if list.is_empty() {
        items.push(paragraph(
            0,
            vec![run(
                format!("No device has paired yet. {THIS_MACHINE_TITLE} never needs to."),
                Tone::Faint,
            )],
            w,
        ));
    }
    for (i, device) in list.iter().enumerate() {
        let ip = device.ip.to_string();
        let ip_w = crate::widgets::width(&ip) as u16;
        let remove = button("Remove")
            .variant(ButtonVariant::Ghost)
            .focused(on(ExposeStop::RemoveDevice(i)));
        let remove_w = remove.width();
        let name = if device.name.is_empty() {
            vec![run("· ", Tone::Muted), run("no name", Tone::Faint)]
        } else {
            vec![run(format!("· {}", device.name), Tone::Muted)]
        };
        items.push(Item::Row(vec![
            cell(0, ip_w.min(w), Ctl::Text(vec![run(ip, Tone::Text)]), None),
            cell(
                ip_w + 1,
                w.saturating_sub(ip_w + 2 + remove_w),
                Ctl::Text(name),
                None,
            ),
            cell(
                w.saturating_sub(remove_w),
                remove_w.min(w),
                Ctl::Button(remove),
                Some(ExposeStop::RemoveDevice(i)),
            ),
        ]));
    }
    items
}

/// The panel's rows in `w` columns, its frame included.
pub fn height(e: &RuleEditor<ExposedPort>, w: u16) -> u16 {
    if e.draft.is_none() {
        return 0;
    }
    layout::height(&items(e, Focus::default(), w.saturating_sub(4))) + 2
}

/// The rows of a control of the panel, its frame included.
pub fn span(e: &RuleEditor<ExposedPort>, s: ExposeStop, w: u16) -> Option<(u16, u16)> {
    if s == ExposeStop::Pair {
        // `block: 'nearest'` for the whole panel; its top when it does not fit.
        return Some((0, height(e, w)));
    }
    layout::span(&items(e, Focus::default(), w.saturating_sub(4)), s).map(|(t, b)| (t + 1, b + 1))
}

/// Draws the rows of the panel from `skip` into `at`; `total` is all of its rows.
pub fn draw(
    f: &mut Frame,
    at: Rect,
    skip: u16,
    e: &mut RuleEditor<ExposedPort>,
    env: &mut Env,
    theme: &Theme,
) {
    let total = height(e, at.width);
    e.expose.focus(*env.focus);
    let top = skip == 0;
    let bottom = skip + at.height >= total;
    let mut borders = Borders::LEFT | Borders::RIGHT;
    if top {
        borders |= Borders::TOP;
    }
    if bottom {
        borders |= Borders::BOTTOM;
    }
    let ring = if *env.focus == stop(ExposeStop::Pair) {
        theme.focused_border()
    } else {
        theme.border()
    };
    f.render_widget(
        Block::new()
            .borders(borders)
            .border_style(ring)
            .style(theme.panel_style()),
        at,
    );
    // A click on the panel focuses it; its controls lie over it.
    e.expose.hits.push((at, ExposeStop::Pair));
    let rows = at.height.saturating_sub(u16::from(top) + u16::from(bottom));
    let content = Rect::new(
        at.x + 2,
        at.y + u16::from(top),
        at.width.saturating_sub(4),
        rows,
    );
    let items = items(e, *env.focus, content.width);
    let hits = layout::draw(f, content, skip.saturating_sub(1), &items, &e.expose, theme);
    e.expose.hits.extend(hits);
}

// ------------------------------------------------------------------------------ input

/// As the old Pair dialog offered: a port for any host on the usual number, limited to
/// paired devices. Saved at once, then shown.
fn make_port(e: &mut RuleEditor<ExposedPort>, env: &mut Env) {
    let Some(mut rules) = env.app.rules.clone() else {
        return;
    };
    let proxy = env.app.settings.as_ref().map(|s| s.port);
    let rule = ExposedPort {
        local_port: free_port(&rules.exposed_ports, proxy, FIRST_PORT),
        any_domain: true,
        paired_only: true,
        ..new_exposed_port(new_id())
    };
    let id = rule.id.clone();
    rules.exposed_ports.push(rule);
    // As every save of the screen: the model shows it at once, the host is told.
    *env.next_tag += 1;
    let tag = *env.next_tag;
    *env.dirty |= env.app.set_rules(rules.clone());
    env.requests.push(HostRequest::SaveRulesTagged(rules, tag));
    editor::select(e, &EXPOSE, env, &id);
}

/// `copy` of PairPanel.tsx.
fn copy(env: &mut Env, text: &str, what: &str) {
    // The tests do not touch the machine's clipboard.
    let copied = if cfg!(test) {
        Ok(())
    } else {
        crate::widgets::clipboard::copy(text)
    };
    match copied {
        Ok(()) => env.toast(format!("Copied {what}")),
        Err(_) => env.toast("Could not copy to the clipboard"),
    }
}

/// A button of the panel, by key or by click.
pub fn press(e: &mut RuleEditor<ExposedPort>, env: &mut Env, at: ExposeStop) {
    match at {
        ExposeStop::MakePort => make_port(e, env),
        ExposeStop::PortButton(i) => {
            if let Some(port) = paired_ports(&e.expose).get(i) {
                let id = port.id.clone();
                editor::select(e, &EXPOSE, env, &id);
            }
        }
        ExposeStop::OpenSettings => {
            *env.dirty |= env.ui.open_connect(Some(ConnectPart::Settings));
        }
        ExposeStop::CopyAddress | ExposeStop::CopyEndpoint => {
            let Some(c) = code(e) else {
                return;
            };
            if at == ExposeStop::CopyEndpoint {
                copy(env, &c.endpoint, "the endpoint");
            } else if c.problem.is_none() {
                copy(env, &c.link, "the pairing address");
            }
        }
        ExposeStop::NewCode => {
            if e.expose.snap.devices.is_some() {
                env.requests.push(HostRequest::ResetPairingToken);
            }
        }
        ExposeStop::RemoveDevice(i) => {
            if let Some(device) = e
                .expose
                .snap
                .devices
                .as_ref()
                .and_then(|l| l.devices.get(i))
            {
                env.requests
                    .push(HostRequest::RemoveDevice(device.ip.to_string()));
            }
        }
        _ => {}
    }
    *env.dirty = true;
}

/// An option of a select was chosen.
pub fn chose(e: &mut RuleEditor<ExposedPort>, env: &mut Env, id: SelectId, i: usize) {
    let Some(value) = e.expose.select(id).options.get(i).map(|o| o.value.clone()) else {
        return;
    };
    match id {
        SelectId::Network => e.expose.picked = Some(value),
        SelectId::Port => editor::select(e, &EXPOSE, env, &value),
    }
    *env.dirty = true;
}

/// A key on a control of the panel that is no field.
pub fn handle_key(
    e: &mut RuleEditor<ExposedPort>,
    env: &mut Env,
    at: ExposeStop,
    key: &KeyEvent,
    event: &Event,
) -> bool {
    match at {
        ExposeStop::Network | ExposeStop::Port => {
            let id = if at == ExposeStop::Network {
                SelectId::Network
            } else {
                SelectId::Port
            };
            let answer = e.expose.select_mut(id).handle(event);
            if let Some(WidgetEvent::Selected(i)) = answer {
                chose(e, env, id, i);
            }
            *env.dirty = true;
            answer.is_some()
        }
        ExposeStop::Pair => false,
        _ if is_activate(key) => {
            press(e, env, at);
            true
        }
        _ => false,
    }
}
