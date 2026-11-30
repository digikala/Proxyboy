//! The editor's body of Exposed ports, from `crates/proxyboy-app/src/screens/expose/
//! the_port.rs` (ThePort.tsx, ExposeScreen.tsx): `ThePort` (the local port, what it
//! reaches, who may use it), `MoreDomains` (the header values that pick another server),
//! `HowTheAppCallsIt` for an any-host port, and `Advanced`.
//!
//! The fields are controlled by the editor's draft, as in React: they show the draft
//! again whenever it changes (`show` in `sync`), and a port field drops what is not a
//! digit as it is typed.

use crossterm::event::{KeyCode, KeyEvent};

use proxyboy_core::rules::{ExposedPort, ExposedTarget};
use proxyboy_logic::expose_parts::{listen_hint, port_of, Reach, DEFAULT_SELECTOR_HEADER};
use proxyboy_logic::platform::THIS_MACHINE;

use super::layout::{
    caption, cell, gap, lines, paragraph, run, text_width, wrap, Ctl, Item, Run, Text, Tone,
};
use super::{edit, port_text, stop, ExposeState, ExposeStop, FieldId};
use crate::model::rules::RuleEditor;
use crate::model::Focus;
use crate::screens::rules::editor::{self, Env};
use crate::widgets::button::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::{is_activate, width};

/// `REACHES`
pub const REACHES: [(Reach, &str); 3] = [
    (Reach::One, "One host"),
    (Reach::Several, "Several, picked by a header"),
    (Reach::Any, "Any host, named in the path"),
];

/// The width of a port's field (`w-[110px]`).
const PORT_W: u16 = 12;

/// What the port reaches, as the "Reaches" control says it.
pub fn reach(rule: &ExposedPort, st: &ExposeState) -> Reach {
    if rule.any_domain {
        Reach::Any
    } else if st.several || !rule.targets.is_empty() {
        Reach::Several
    } else {
        Reach::One
    }
}

fn advanced_open(rule: &ExposedPort, st: &ExposeState) -> bool {
    st.advanced
        .as_ref()
        .is_some_and(|(id, open)| *id == rule.id && *open)
}

/// The form's stops, in the order of the page.
pub fn stops(rule: &ExposedPort, st: &ExposeState) -> Vec<ExposeStop> {
    let r = reach(rule, st);
    let mut stops = vec![ExposeStop::LocalPort, ExposeStop::Reach];
    if r != Reach::Any {
        stops.extend([ExposeStop::RemoteHost, ExposeStop::RemotePort]);
    }
    stops.push(ExposeStop::PairedOnly);
    if r == Reach::Several {
        for i in 0..rule.targets.len() {
            stops.extend([
                ExposeStop::TargetName(i),
                ExposeStop::TargetHost(i),
                ExposeStop::TargetPort(i),
                ExposeStop::TargetRemove(i),
            ]);
        }
        stops.extend([ExposeStop::AddDomain, ExposeStop::HeaderName]);
    }
    if r != Reach::Any {
        stops.push(ExposeStop::Advanced);
        if advanced_open(rule, st) {
            stops.extend([ExposeStop::PreserveHost, ExposeStop::ForceTls]);
        }
    }
    stops
}

/// "Reaches" shows what the port reaches.
pub fn sync_reach(rule: &ExposedPort, st: &mut ExposeState) {
    let r = reach(rule, st);
    st.reach.value = REACHES.iter().position(|(id, _)| *id == r).unwrap_or(0);
}

/// A label over a control: muted, wire while the control has the focus.
fn label(text: &str, on: bool) -> Run {
    run(text, if on { Tone::Wire } else { Tone::Muted })
}

/// Labels over controls at their columns, as one line.
fn labels(at: &[(u16, Run)]) -> Text {
    let mut line: Text = Vec::new();
    let mut x = 0;
    for (col, label) in at {
        if *col > x {
            line.push(run(" ".repeat((*col - x) as usize), Tone::Text));
            x = *col;
        }
        x += width(&label.0) as u16;
        line.push(label.clone());
    }
    line
}

/// The fragment of ExposeScreen.tsx, laid out in `w` columns.
pub fn items(rule: &ExposedPort, st: &ExposeState, focus: Focus, w: u16) -> Vec<Item> {
    let on = |s: ExposeStop| focus == stop(s);
    let r = reach(rule, st);
    let mut items = the_port(rule, r, st, &st.snap.networks, &on, w);
    if r == Reach::Several {
        items.push(gap());
        items.extend(more_domains(rule, &on, w));
    }
    if r == Reach::Any {
        items.push(gap());
        items.extend(super::how_the_app_calls_it::items(
            &st.snap.mac,
            rule.local_port,
            w,
        ));
    }
    if r != Reach::Any {
        items.push(gap());
        items.extend(advanced(rule, st, &on, w));
    }
    items
}

/// `ThePort`: "THE PORT", the local port, what it reaches, and who may use it.
fn the_port(
    rule: &ExposedPort,
    r: Reach,
    st: &ExposeState,
    networks: &[proxyboy_core::Network],
    on: &dyn Fn(ExposeStop) -> bool,
    w: u16,
) -> Vec<Item> {
    let mut items = vec![caption("The port")];
    let seg_w = st.reach.width();
    // `flex flex-wrap items-end gap-3`: side by side when both fit.
    if PORT_W + 2 + seg_w <= w {
        items.push(lines(
            0,
            vec![labels(&[
                (0, label("Local port", on(ExposeStop::LocalPort))),
                (PORT_W + 2, label("Reaches", on(ExposeStop::Reach))),
            ])],
            None,
        ));
        items.push(Item::Row(vec![
            cell(
                0,
                PORT_W,
                Ctl::Field(FieldId::LocalPort),
                Some(ExposeStop::LocalPort),
            ),
            cell(PORT_W + 2, seg_w, Ctl::Reach, Some(ExposeStop::Reach)),
        ]));
    } else {
        items.push(lines(
            0,
            vec![vec![label("Local port", on(ExposeStop::LocalPort))]],
            Some(ExposeStop::LocalPort),
        ));
        items.push(Item::Row(vec![cell(
            0,
            PORT_W.min(w),
            Ctl::Field(FieldId::LocalPort),
            Some(ExposeStop::LocalPort),
        )]));
        items.push(lines(
            0,
            vec![vec![label("Reaches", on(ExposeStop::Reach))]],
            None,
        ));
        items.push(Item::Row(vec![cell(
            0,
            seg_w.min(w),
            Ctl::Reach,
            Some(ExposeStop::Reach),
        )]));
    }
    items.push(paragraph(
        0,
        vec![run(listen_hint(networks, rule.local_port), Tone::Faint)],
        w,
    ));

    if r != Reach::Any {
        let several = r == Reach::Several;
        let host_label = if several {
            "Default host"
        } else {
            "Remote host"
        };
        items.push(gap());
        if w >= 20 + 2 + PORT_W {
            let host_w = w - PORT_W - 2;
            items.push(lines(
                0,
                vec![labels(&[
                    (0, label(host_label, on(ExposeStop::RemoteHost))),
                    (host_w + 2, label("Port", on(ExposeStop::RemotePort))),
                ])],
                None,
            ));
            items.push(Item::Row(vec![
                cell(
                    0,
                    host_w,
                    Ctl::Field(FieldId::RemoteHost),
                    Some(ExposeStop::RemoteHost),
                ),
                cell(
                    host_w + 2,
                    PORT_W,
                    Ctl::Field(FieldId::RemotePort),
                    Some(ExposeStop::RemotePort),
                ),
            ]));
        } else {
            for (text, s, id, fw) in [
                (host_label, ExposeStop::RemoteHost, FieldId::RemoteHost, w),
                (
                    "Port",
                    ExposeStop::RemotePort,
                    FieldId::RemotePort,
                    PORT_W.min(w),
                ),
            ] {
                items.push(lines(0, vec![vec![label(text, on(s))]], Some(s)));
                items.push(Item::Row(vec![cell(0, fw, Ctl::Field(id), Some(s))]));
            }
        }
        items.push(paragraph(
            0,
            vec![run(
                format!(
                    "{}TLS is used for the connection to the remote host only when its port is 443, unless Advanced says otherwise.",
                    if several {
                        "Requests without the header go here. "
                    } else {
                        ""
                    }
                ),
                Tone::Faint,
            )],
            w,
        ));
    }

    // The paired-only tick and its label, which wraps under itself.
    items.push(gap());
    let label_runs = vec![
        run("Only paired devices may use it", Tone::Text),
        run(" (everyone else gets a 403)", Tone::Muted),
    ];
    let mut wrapped = wrap(&label_runs, w.saturating_sub(4)).into_iter();
    let first = wrapped.next().unwrap_or_default();
    let first_w = text_width(&first);
    items.push(Item::Row(vec![
        cell(
            0,
            3,
            Ctl::Checkbox(checkbox(rule.paired_only, "").focused(on(ExposeStop::PairedOnly))),
            Some(ExposeStop::PairedOnly),
        ),
        cell(4, first_w, Ctl::Text(first), Some(ExposeStop::PairedOnly)),
    ]));
    let rest: Vec<Text> = wrapped.collect();
    if !rest.is_empty() {
        items.push(lines(4, rest, Some(ExposeStop::PairedOnly)));
    }
    if !rule.paired_only && r == Reach::Any {
        items.push(paragraph(
            4,
            vec![run(
                format!("Anyone on your network can reach any server through this port, including services running on {THIS_MACHINE}."),
                Tone::Warn,
            )],
            w,
        ));
    }
    items
}

/// The box drawing of a table's frame, in the line colour.
fn frame_line(left: &str, right: &str, w: u16) -> Text {
    vec![run(
        format!("{left}{}{right}", "─".repeat(w.saturating_sub(2) as usize)),
        Tone::Line,
    )]
}

fn side() -> Ctl {
    Ctl::Text(vec![run("│", Tone::Line)])
}

/// `MoreDomains`: "MORE DOMAINS", the header values that pick another server, and the
/// header's name.
fn more_domains(rule: &ExposedPort, on: &dyn Fn(ExposeStop) -> bool, w: u16) -> Vec<Item> {
    let header_name = match rule.target_header.trim() {
        "" => DEFAULT_SELECTOR_HEADER.to_string(),
        name => name.to_string(),
    };
    let mut items = vec![
        caption("More domains"),
        paragraph(
            0,
            vec![
                run("A request carrying ", Tone::Muted),
                run(format!("{header_name}: <value>"), Tone::Text),
                run(
                    " goes to the matching domain below; requests without the header go to the default host.",
                    Tone::Muted,
                ),
            ],
            w,
        ),
    ];
    let count = rule.targets.len();
    if count > 0 && w >= 16 {
        // `grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)_96px_28px] gap-x-3 px-3.5`, in a
        // frame.
        let (port_w, remove_w) = (8u16, 3u16);
        let inner = w - 4;
        let rest = inner.saturating_sub(port_w + remove_w + 3);
        let name_w = rest * 2 / 5;
        let host_w = rest - name_w;
        let xs = [2, 2 + name_w + 1, 2 + name_w + 1 + host_w + 1];
        let remove_x = xs[2] + port_w + 1;
        items.push(lines(0, vec![frame_line("┌", "┐", w)], None));
        items.push(Item::Row(vec![
            cell(0, 1, side(), None),
            cell(
                xs[0],
                name_w,
                Ctl::Text(vec![run("HEADER VALUE", Tone::Faint)]),
                None,
            ),
            cell(
                xs[1],
                host_w,
                Ctl::Text(vec![run("HOST", Tone::Faint)]),
                None,
            ),
            cell(
                xs[2],
                port_w,
                Ctl::Text(vec![run("PORT", Tone::Faint)]),
                None,
            ),
            cell(w - 1, 1, side(), None),
        ]));
        items.push(lines(0, vec![frame_line("├", "┤", w)], None));
        for i in 0..count {
            let ring = if on(ExposeStop::TargetRemove(i)) {
                Tone::Wire
            } else {
                Tone::Faint
            };
            items.push(Item::Row(vec![
                cell(0, 1, side(), None),
                cell(
                    xs[0],
                    name_w,
                    Ctl::Field(FieldId::TargetName(i)),
                    Some(ExposeStop::TargetName(i)),
                ),
                cell(
                    xs[1],
                    host_w,
                    Ctl::Field(FieldId::TargetHost(i)),
                    Some(ExposeStop::TargetHost(i)),
                ),
                cell(
                    xs[2],
                    port_w,
                    Ctl::Field(FieldId::TargetPort(i)),
                    Some(ExposeStop::TargetPort(i)),
                ),
                cell(
                    remove_x,
                    remove_w,
                    Ctl::Text(vec![run("[", ring), run("✗", Tone::Muted), run("]", ring)]),
                    Some(ExposeStop::TargetRemove(i)),
                ),
                cell(w - 1, 1, side(), None),
            ]));
        }
        items.push(lines(0, vec![frame_line("└", "┘", w)], None));
    }
    // `flex flex-wrap items-center gap-3`: Add domain, then the header's name.
    let add = button("+ Add domain").focused(on(ExposeStop::AddDomain));
    let add_w = add.width();
    let name = "Header name";
    let name_w = width(name) as u16;
    let header_label = label(name, on(ExposeStop::HeaderName));
    if add_w + 2 + name_w + 1 + 24 <= w {
        let x = add_w + 2;
        items.push(Item::Row(vec![
            cell(0, add_w, Ctl::Button(add), Some(ExposeStop::AddDomain)),
            cell(
                x,
                name_w,
                Ctl::Text(vec![header_label]),
                Some(ExposeStop::HeaderName),
            ),
            cell(
                x + name_w + 1,
                24,
                Ctl::Field(FieldId::Header),
                Some(ExposeStop::HeaderName),
            ),
        ]));
    } else {
        items.push(Item::Row(vec![cell(
            0,
            add_w.min(w),
            Ctl::Button(add),
            Some(ExposeStop::AddDomain),
        )]));
        items.push(Item::Row(vec![
            cell(
                0,
                name_w,
                Ctl::Text(vec![header_label]),
                Some(ExposeStop::HeaderName),
            ),
            cell(
                name_w + 1,
                24.min(w.saturating_sub(name_w + 1)),
                Ctl::Field(FieldId::Header),
                Some(ExposeStop::HeaderName),
            ),
        ]));
    }
    items
}

/// `Advanced`: Preserve Host and Force TLS, folded away; open from the start when either
/// is on.
fn advanced(
    rule: &ExposedPort,
    st: &ExposeState,
    on: &dyn Fn(ExposeStop) -> bool,
    w: u16,
) -> Vec<Item> {
    let open = advanced_open(rule, st);
    let tone = if on(ExposeStop::Advanced) {
        Tone::Wire
    } else {
        Tone::Muted
    };
    let toggle = vec![
        run(if open { "▾" } else { "▸" }, tone),
        run(" Advanced", tone),
    ];
    let toggle_w = text_width(&toggle);
    let mut items = vec![Item::Row(vec![cell(
        0,
        toggle_w,
        Ctl::Text(toggle),
        Some(ExposeStop::Advanced),
    )])];
    if open {
        for (s, checked, text, hint) in [
            (
                ExposeStop::PreserveHost,
                rule.preserve_host,
                "Preserve the Host header",
                "The Host header of requests is not changed to the remote host.",
            ),
            (
                ExposeStop::ForceTls,
                rule.force_ssl,
                "Force TLS to the remote port",
                "Use TLS regardless of the remote port number.",
            ),
        ] {
            let tick = checkbox(checked, text).focused(on(s));
            let tick_w = tick.width().min(w.saturating_sub(2));
            items.push(Item::Row(vec![cell(
                2,
                tick_w,
                Ctl::Checkbox(tick),
                Some(s),
            )]));
            items.push(paragraph(6, vec![run(hint, Tone::Faint)], w));
        }
    }
    items
}

// ------------------------------------------------------------------------------ input

/// A field's text changed: the draft follows.
pub fn changed(e: &mut RuleEditor<ExposedPort>, env: &mut Env, id: FieldId) {
    let Some(text) = e.expose.field(id).map(|f| f.text().to_string()) else {
        return;
    };
    // `PortInput`: digits only, never past the last port there is; the field shows the
    // port as it is taken.
    let port = |field: &mut crate::widgets::field::Field| {
        let port = port_of(&text);
        let shown = port_text(port);
        if text != shown {
            field.set_text(shown);
        }
        port
    };
    match id {
        FieldId::LocalPort => {
            let p = port(&mut e.expose.local_port);
            edit(e, env, |rule| rule.local_port = p);
        }
        FieldId::RemotePort => {
            let p = port(&mut e.expose.remote_port);
            edit(e, env, |rule| rule.remote_port = p);
        }
        FieldId::TargetPort(i) => {
            let Some(row) = e.expose.targets.get_mut(i) else {
                return;
            };
            let p = port(&mut row.port);
            edit(e, env, |rule| {
                if let Some(t) = rule.targets.get_mut(i) {
                    t.port = p;
                }
            });
        }
        FieldId::RemoteHost => edit(e, env, |rule| rule.remote_host = text),
        FieldId::Header => edit(e, env, |rule| rule.target_header = text),
        FieldId::TargetName(i) => edit(e, env, |rule| {
            if let Some(t) = rule.targets.get_mut(i) {
                t.name = text;
            }
        }),
        FieldId::TargetHost(i) => edit(e, env, |rule| {
            if let Some(t) = rule.targets.get_mut(i) {
                t.host = text;
            }
        }),
        FieldId::Address => {}
    }
}

/// A new empty row of More domains (`port: 443`).
fn new_target() -> ExposedTarget {
    ExposedTarget {
        name: String::new(),
        host: String::new(),
        port: 443,
    }
}

pub fn set_reach(e: &mut RuleEditor<ExposedPort>, env: &mut Env, next: Reach) {
    let Some(rule) = e.draft.clone() else {
        return;
    };
    if next == reach(&rule, &e.expose) {
        return;
    }
    match next {
        // An open port that reaches any server is the risky combination, so pairing
        // comes on with it.
        Reach::Any => edit(e, env, |rule| {
            rule.any_domain = true;
            rule.paired_only = true;
        }),
        Reach::One => {
            if !rule.targets.is_empty() {
                e.expose.stashed = Some(rule.targets.clone());
            }
            e.expose.several = false;
            edit(e, env, |rule| {
                rule.any_domain = false;
                rule.targets = Vec::new();
            });
        }
        Reach::Several => {
            let targets = if !rule.targets.is_empty() {
                rule.targets.clone()
            } else {
                e.expose
                    .stashed
                    .clone()
                    .unwrap_or_else(|| vec![new_target()])
            };
            e.expose.several = true;
            edit(e, env, |rule| {
                rule.any_domain = false;
                rule.targets = targets;
            });
        }
    }
    // `Advanced` follows at once, as the app's render does.
    if next == Reach::Any {
        e.expose.advanced = None;
    } else if e.expose.advanced.is_none() {
        if let Some(rule) = &e.draft {
            e.expose.advanced = Some((rule.id.clone(), rule.preserve_host || rule.force_ssl));
        }
    }
    sync_reach_of(e);
    *env.dirty = true;
}

fn sync_reach_of(e: &mut RuleEditor<ExposedPort>) {
    if let Some(rule) = e.draft.clone() {
        super::show(&rule, &mut e.expose);
    }
}

/// A button or a tick of the form, by key or by click.
pub fn press(e: &mut RuleEditor<ExposedPort>, env: &mut Env, at: ExposeStop) {
    match at {
        ExposeStop::PairedOnly => edit(e, env, |rule| rule.paired_only = !rule.paired_only),
        ExposeStop::PreserveHost => edit(e, env, |rule| rule.preserve_host = !rule.preserve_host),
        ExposeStop::ForceTls => edit(e, env, |rule| rule.force_ssl = !rule.force_ssl),
        ExposeStop::AddDomain => editor::edit(e, env, |rule| rule.targets.push(new_target())),
        ExposeStop::TargetRemove(i) => editor::edit(e, env, |rule| {
            if i < rule.targets.len() {
                rule.targets.remove(i);
            }
        }),
        ExposeStop::Advanced => {
            if let Some((_, open)) = &mut e.expose.advanced {
                *open = !*open;
            }
        }
        _ => return,
    }
    sync_reach_of(e);
    *env.dirty = true;
}

/// A key on a control of the form that is no field.
pub fn handle_key(
    e: &mut RuleEditor<ExposedPort>,
    env: &mut Env,
    at: ExposeStop,
    key: &KeyEvent,
) -> bool {
    if at == ExposeStop::Reach {
        // A radio group: Left and Right choose the one beside.
        let Some(rule) = &e.draft else {
            return false;
        };
        let now = REACHES
            .iter()
            .position(|(id, _)| *id == reach(rule, &e.expose))
            .unwrap_or(0);
        let next = match key.code {
            KeyCode::Left => now.checked_sub(1),
            KeyCode::Right => Some(now + 1).filter(|&i| i < REACHES.len()),
            _ => return false,
        };
        if let Some(next) = next {
            set_reach(e, env, REACHES[next].0);
        }
        return true;
    }
    if !is_activate(key) {
        return false;
    }
    press(e, env, at);
    // A removed row's button goes with it: the keyboard goes to the row before, or to
    // Add domain.
    if let ExposeStop::TargetRemove(i) = at {
        let count = e.draft.as_ref().map_or(0, |rule| rule.targets.len());
        *env.focus = if count == 0 {
            stop(ExposeStop::AddDomain)
        } else {
            stop(ExposeStop::TargetRemove(i.min(count - 1)))
        };
    }
    true
}
