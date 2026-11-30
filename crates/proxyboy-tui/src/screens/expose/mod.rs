//! Exposed ports, from `crates/proxyboy-app/src/screens/expose/` (`mod.rs`,
//! `the_port.rs`, `how_the_app_calls_it.rs`, `pair_panel.rs`, `qr.rs`; ExposeScreen.tsx,
//! ThePort.tsx, HowTheAppCallsIt.tsx, PairPanel.tsx of the React original): a local port
//! that stands in for a remote server, on the rule screen scaffold (WP11), with the
//! port's form as the tool's panel (`PANEL`) and the pair panel as its rail (`RAIL`).
//!
//! What the app keeps in the form's and the panel's component state (the "Reaches"
//! choice while the domain table is empty, the domains put aside, Advanced's fold, the
//! network picked, the address typed) is `ExposeState`, kept in the editor as the other
//! tools keep theirs. The scaffold asks some questions with the editor alone (the stops,
//! the rows of a control); what they need of the rest of the model is copied into the
//! state after every message (`Snap`).
//!
//! What differs from the app, and why:
//! - The tooltips (the paired-only row's "This Mac is always allowed.", a device's name
//!   and pairing time, the buttons' titles) have no hover to show on, but for New code's
//!   warning, which the status bar shows while the button has the focus (`hint`).
//! - The pair panel takes the focus for `pair` as the app's does (`tabIndex={-1}`): it is
//!   a stop only while it has the focus, so Tab goes on into its controls.
//! - "Reaches" is one stop, Left and Right choosing, as `widgets::segmented` is
//!   everywhere in the TUI.
//! - The panel's curly quotes are straight ones, and the list's disc is `·` (D7).
//! - A copy that fails says so ("Could not copy to the clipboard"); gpui reports no
//!   failure, so the app always says it worked.

mod how_the_app_calls_it;
mod layout;
mod pair_panel;
mod qr;
mod the_port;

#[cfg(test)]
mod tests;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::Frame;

use proxyboy_core::engine::ExposedListenerStatus;
use proxyboy_core::rules::{ExposedPort, ExposedTarget};
use proxyboy_core::{DeviceList, Network};
use proxyboy_logic::expose_parts::{
    free_port, parse_host, reach_of, Reach, DEFAULT_SELECTOR_HEADER, FIRST_PORT,
};

use super::rules::editor::{self, Env};
use super::rules::specs::{ToolPanel, ToolRail, EXPOSE};
use crate::model::app::AppModel;
use crate::model::rules::{RuleEditor, RuleStop, Shown};
use crate::model::ui::{PairRequest, RuleToolView, Ui};
use crate::model::{Focus, Model, ScreenPart};
use crate::theme::Theme;
use crate::widgets::field::{field, Field};
use crate::widgets::segmented::{segmented, Segmented, SegmentedOption};
use crate::widgets::select::{select, Select};
use crate::widgets::WidgetEvent;

pub use qr::Qr;

type E = RuleEditor<ExposedPort>;

/// The controls of the port's form and of the pair panel that take the focus, in the
/// order of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExposeStop {
    // The port.
    LocalPort,
    Reach,
    RemoteHost,
    RemotePort,
    PairedOnly,
    /// A row of More domains: its header value, host, port and remove button.
    TargetName(usize),
    TargetHost(usize),
    TargetPort(usize),
    TargetRemove(usize),
    AddDomain,
    HeaderName,
    Advanced,
    PreserveHost,
    ForceTls,
    // The pair panel.
    /// The panel itself, which `pair` focuses.
    Pair,
    /// A port that asks for pairing, by its place among them.
    PortButton(usize),
    MakePort,
    OpenSettings,
    Network,
    Address,
    CopyAddress,
    NewCode,
    /// The choice of port when more than one asks for pairing.
    Port,
    CopyEndpoint,
    /// A paired device's Remove, by its place in the list.
    RemoveDevice(usize),
}

impl ExposeStop {
    pub fn in_rail(self) -> bool {
        matches!(
            self,
            ExposeStop::Pair
                | ExposeStop::PortButton(_)
                | ExposeStop::MakePort
                | ExposeStop::OpenSettings
                | ExposeStop::Network
                | ExposeStop::Address
                | ExposeStop::CopyAddress
                | ExposeStop::NewCode
                | ExposeStop::Port
                | ExposeStop::CopyEndpoint
                | ExposeStop::RemoveDevice(_)
        )
    }

    /// A field or a select: typed keys stay in it, Esc leaves it for the list.
    fn typing(self) -> bool {
        matches!(
            self,
            ExposeStop::LocalPort
                | ExposeStop::RemoteHost
                | ExposeStop::RemotePort
                | ExposeStop::TargetName(_)
                | ExposeStop::TargetHost(_)
                | ExposeStop::TargetPort(_)
                | ExposeStop::HeaderName
                | ExposeStop::Address
                | ExposeStop::Network
                | ExposeStop::Port
        )
    }
}

fn stop(s: ExposeStop) -> Focus {
    Focus::Screen(ScreenPart::Rule(RuleStop::Expose(s)))
}

fn expose_stop(at: RuleStop) -> Option<ExposeStop> {
    match at {
        RuleStop::Expose(s) => Some(s),
        _ => None,
    }
}

/// The fields of the form and the panel, by what they hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldId {
    LocalPort,
    RemoteHost,
    RemotePort,
    Header,
    TargetName(usize),
    TargetHost(usize),
    TargetPort(usize),
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectId {
    Network,
    Port,
}

/// The fields of one row of More domains.
#[derive(Debug)]
pub struct TargetRow {
    pub name: Field,
    pub host: Field,
    pub port: Field,
}

impl TargetRow {
    fn new() -> Self {
        TargetRow {
            name: field("").placeholder("search"),
            host: field("").placeholder("search.example.com"),
            port: field(""),
        }
    }
}

/// What the form and the panel read of the rest of the model, copied after every
/// message so the scaffold's questions that get the editor alone can be answered.
#[derive(Debug, Default)]
pub struct Snap {
    /// The ports as saved.
    pub saved: Vec<ExposedPort>,
    pub proxy_port: Option<u16>,
    pub allow_lan: bool,
    pub tool_enabled: bool,
    pub listeners: Vec<ExposedListenerStatus>,
    pub networks: Vec<Network>,
    /// This Mac's first address, or `localhost`.
    pub mac: String,
    /// The pairing token and the paired devices.
    pub devices: Option<DeviceList>,
    pub focus: Focus,
}

impl Snap {
    fn take(&mut self, app: &AppModel, focus: Focus) {
        let status = app.status.as_ref();
        self.saved = editor::list(&EXPOSE, app).to_vec();
        self.proxy_port = app.settings.as_ref().map(|s| s.port);
        self.allow_lan = app.settings.as_ref().is_none_or(|s| s.allow_lan);
        self.tool_enabled = app.rules.as_ref().is_some_and(|r| r.exposed_ports_enabled);
        self.listeners = status
            .map(|s| s.engine.exposed_listeners.clone())
            .unwrap_or_default();
        self.networks = status
            .map(|s| s.engine.networks.clone())
            .unwrap_or_default();
        self.mac = status
            .and_then(|s| s.engine.addresses.first().cloned())
            .unwrap_or_else(|| "localhost".to_string());
        self.focus = focus;
    }
}

/// What Exposed ports keeps beside its draft while it is shown.
#[derive(Debug)]
pub struct ExposeState {
    pub snap: Snap,
    pub local_port: Field,
    pub remote_host: Field,
    pub remote_port: Field,
    pub header: Field,
    pub targets: Vec<TargetRow>,
    /// "Reaches", drawn and clicked.
    pub reach: Segmented,
    /// "Several, picked by a header" was chosen: it stays chosen while the domain table
    /// is empty.
    pub several: bool,
    /// The domains of a port switched to "One host", so switching back brings them back.
    pub stashed: Option<Vec<ExposedTarget>>,
    /// `Advanced` is keyed by the rule: the rule it was opened for, and whether it is open.
    pub advanced: Option<(String, bool)>,
    /// The editor's `shown` last seen.
    seen_shown: Option<u64>,
    /// The focus at the last sync: leaving a host field takes a pasted URL apart.
    last_focus: Option<Focus>,
    /// A `pair` request waiting for the editor to take it.
    pair: Option<PairRequest>,
    /// The port the pair code is shown for; None while it is not shown.
    pub code_for: Option<String>,
    /// The network picked (its address, or `OTHER`); None for the engine's first.
    pub picked: Option<String>,
    /// The address typed by hand under "Other address…".
    pub typed: Field,
    pub network: Select,
    pub port: Select,
    /// The last code drawn, by what it holds.
    pub qr: Option<(String, Option<Qr>)>,
    /// Where the controls were drawn last, for clicks.
    hits: Vec<(Rect, ExposeStop)>,
}

impl Default for ExposeState {
    fn default() -> Self {
        ExposeState {
            snap: Snap::default(),
            local_port: field(""),
            remote_host: field("").placeholder("stage.example.com"),
            remote_port: field(""),
            header: field("").placeholder(DEFAULT_SELECTOR_HEADER),
            targets: Vec::new(),
            reach: segmented(
                the_port::REACHES
                    .iter()
                    .map(|(_, label)| SegmentedOption::new(*label))
                    .collect(),
                0,
                "Reaches",
            ),
            several: false,
            stashed: None,
            advanced: None,
            seen_shown: None,
            last_focus: None,
            pair: None,
            code_for: None,
            picked: None,
            typed: field("").placeholder("192.168.1.10"),
            network: select(Vec::new(), pair_panel::OTHER),
            port: select(Vec::new(), ""),
            qr: None,
            hits: Vec::new(),
        }
    }
}

impl ExposeState {
    /// A field by what it holds; None for a row that is gone.
    pub fn field(&self, id: FieldId) -> Option<&Field> {
        Some(match id {
            FieldId::LocalPort => &self.local_port,
            FieldId::RemoteHost => &self.remote_host,
            FieldId::RemotePort => &self.remote_port,
            FieldId::Header => &self.header,
            FieldId::Address => &self.typed,
            FieldId::TargetName(i) => &self.targets.get(i)?.name,
            FieldId::TargetHost(i) => &self.targets.get(i)?.host,
            FieldId::TargetPort(i) => &self.targets.get(i)?.port,
        })
    }

    fn field_mut(&mut self, id: FieldId) -> Option<&mut Field> {
        Some(match id {
            FieldId::LocalPort => &mut self.local_port,
            FieldId::RemoteHost => &mut self.remote_host,
            FieldId::RemotePort => &mut self.remote_port,
            FieldId::Header => &mut self.header,
            FieldId::Address => &mut self.typed,
            FieldId::TargetName(i) => &mut self.targets.get_mut(i)?.name,
            FieldId::TargetHost(i) => &mut self.targets.get_mut(i)?.host,
            FieldId::TargetPort(i) => &mut self.targets.get_mut(i)?.port,
        })
    }

    pub fn select(&self, id: SelectId) -> &Select {
        match id {
            SelectId::Network => &self.network,
            SelectId::Port => &self.port,
        }
    }

    fn select_mut(&mut self, id: SelectId) -> &mut Select {
        match id {
            SelectId::Network => &mut self.network,
            SelectId::Port => &mut self.port,
        }
    }

    /// The fields and selects know whether they have the focus.
    fn focus(&mut self, focus: Focus) {
        let on = |s: ExposeStop| focus == stop(s);
        self.local_port.focused = on(ExposeStop::LocalPort);
        self.remote_host.focused = on(ExposeStop::RemoteHost);
        self.remote_port.focused = on(ExposeStop::RemotePort);
        self.header.focused = on(ExposeStop::HeaderName);
        self.typed.focused = on(ExposeStop::Address);
        for (i, row) in self.targets.iter_mut().enumerate() {
            row.name.focused = on(ExposeStop::TargetName(i));
            row.host.focused = on(ExposeStop::TargetHost(i));
            row.port.focused = on(ExposeStop::TargetPort(i));
        }
        self.reach.focused = on(ExposeStop::Reach);
        self.network.focused = on(ExposeStop::Network);
        self.port.focused = on(ExposeStop::Port);
    }

    fn open_select(&self) -> Option<SelectId> {
        if self.network.open {
            Some(SelectId::Network)
        } else if self.port.open {
            Some(SelectId::Port)
        } else {
            None
        }
    }
}

/// The field a stop is, if it is one.
fn field_of(s: ExposeStop) -> Option<FieldId> {
    Some(match s {
        ExposeStop::LocalPort => FieldId::LocalPort,
        ExposeStop::RemoteHost => FieldId::RemoteHost,
        ExposeStop::RemotePort => FieldId::RemotePort,
        ExposeStop::HeaderName => FieldId::Header,
        ExposeStop::Address => FieldId::Address,
        ExposeStop::TargetName(i) => FieldId::TargetName(i),
        ExposeStop::TargetHost(i) => FieldId::TargetHost(i),
        ExposeStop::TargetPort(i) => FieldId::TargetPort(i),
        _ => return None,
    })
}

// ------------------------------------------------------------------- the editor's draft

/// Changes the draft. A patch that changes nothing is not passed on, so leaving a field
/// does not make an edit of nothing.
fn edit(e: &mut E, env: &mut Env, patch: impl FnOnce(&mut ExposedPort)) {
    let Some(draft) = &e.draft else {
        return;
    };
    let mut next = draft.clone();
    patch(&mut next);
    if &next != draft {
        editor::edit(e, env, |rule| *rule = next);
    }
}

/// A port as its field shows it: `value || ''`.
fn port_text(port: u16) -> String {
    if port == 0 {
        String::new()
    } else {
        port.to_string()
    }
}

/// Puts `text` in the field unless it holds it already (a field being typed in keeps its
/// cursor).
fn set(field: &mut Field, text: &str) {
    if field.text() != text {
        field.set_text(text);
    }
}

/// The fields show the draft.
fn show(rule: &ExposedPort, st: &mut ExposeState) {
    set(&mut st.local_port, &port_text(rule.local_port));
    set(&mut st.remote_host, &rule.remote_host);
    set(&mut st.remote_port, &port_text(rule.remote_port));
    set(&mut st.header, &rule.target_header);
    // Rows have no id of their own; by index, as React keys them: rows are only appended
    // or removed.
    st.targets.truncate(rule.targets.len());
    while st.targets.len() < rule.targets.len() {
        st.targets.push(TargetRow::new());
    }
    for (row, target) in st.targets.iter_mut().zip(&rule.targets) {
        set(&mut row.name, &target.name);
        set(&mut row.host, &target.host);
        set(&mut row.port, &port_text(target.port));
        row.name.placeholder = if target.host.is_empty() {
            "search".to_string()
        } else {
            target.host.clone()
        };
    }
    the_port::sync_reach(rule, st);
}

// ------------------------------------------------------------------------- the panel

/// The tooltip of a control, for the status bar (`rules::hint`): New code's warning.
pub fn hint(stop: ExposeStop) -> Option<&'static str> {
    match stop {
        ExposeStop::NewCode => Some("Anyone who scans the code can use the port: make a new one if it got around. Codes shown or photographed before stop working; devices already paired stay paired."),
        _ => None,
    }
}

/// What the scaffold calls for the port's form; its stops are the pair panel's too.
pub const PANEL: ToolPanel<ExposedPort> = ToolPanel {
    stops,
    typing: |e, at| expose_stop(at).is_some_and(|s| s.typing()) || e.expose.open_select().is_some(),
    sync,
    answered: |_, _, _| {},
    height,
    rows_of: |e, at, w| {
        let rule = e.draft.as_ref()?;
        let s = expose_stop(at).filter(|s| !s.in_rail())?;
        layout::span(&the_port::items(rule, &e.expose, Focus::default(), w), s)
    },
    draw,
    draw_popups: |f, area, e, theme| {
        e.expose.network.draw_popup(f, area, theme);
        e.expose.port.draw_popup(f, area, theme);
    },
    key,
    mouse,
    paste,
};

/// What the scaffold calls for the pair panel.
pub const RAIL: ToolRail<ExposedPort> = ToolRail {
    width: |e| pair_panel::width(&e.expose),
    height: pair_panel::height,
    owns: |at| expose_stop(at).is_some_and(ExposeStop::in_rail),
    rows_of: |e, at, w| pair_panel::span(e, expose_stop(at)?, w),
    draw: pair_panel::draw,
};

/// Before the editor's effects run: the paired devices are copied for the pair panel,
/// and a `pair` request waiting for the screen is noted, to be acted on once the editor
/// has taken it.
pub fn before_sync(model: &mut Model) {
    let pair = pair_waiting(&model.ui);
    if let Some(Shown::Expose(e)) = &mut model.rules.shown {
        if e.expose.snap.devices != model.devices.list {
            e.expose.snap.devices = model.devices.list.clone();
            model.dirty = true;
        }
        if pair.is_some() {
            e.expose.pair = pair;
        }
    }
}

fn pair_waiting(ui: &Ui) -> Option<PairRequest> {
    ui.tool_request
        .as_ref()
        .filter(|request| request.tool == RuleToolView::Expose)
        .and_then(|request| request.pair)
}

/// After the editor's effects: what the form and the panel follow.
fn sync(e: &mut E, env: &mut Env) {
    // Another rule shown, or the same one as saved: "Reaches" follows it.
    if e.expose.seen_shown != Some(e.shown) {
        e.expose.seen_shown = Some(e.shown);
        e.expose.several = e
            .draft
            .as_ref()
            .is_some_and(|rule| reach_of(rule) == Reach::Several);
        e.expose.stashed = None;
        *env.dirty = true;
    }
    // A host pasted as a URL is taken apart when its field is left; Ctrl+S before that is
    // handled by the save.
    let focus = *env.focus;
    let last = e.expose.last_focus.replace(focus);
    if let Some(last) = last.filter(|last| *last != focus) {
        if last == stop(ExposeStop::RemoteHost) {
            edit(e, env, |rule| {
                let (host, port) = parse_host(&rule.remote_host, rule.remote_port);
                rule.remote_host = host;
                rule.remote_port = port;
            });
        }
        if let Focus::Screen(ScreenPart::Rule(RuleStop::Expose(ExposeStop::TargetHost(i)))) = last {
            edit(e, env, |rule| {
                if let Some(t) = rule.targets.get_mut(i) {
                    let (host, port) = parse_host(&t.host, t.port);
                    t.host = host;
                    t.port = port;
                }
            });
        }
    }
    // The editor took the `pair` request.
    if e.expose.pair.is_some() && pair_waiting(env.ui).is_none() {
        if let Some(pair) = e.expose.pair.take() {
            on_pair(e, env, pair);
        }
    }
    if let Some(rule) = e.draft.clone() {
        // `Advanced` is keyed by the rule and not there for an any-host port: each time
        // it appears it is open from the start when either setting is on.
        if the_port::reach(&rule, &e.expose) == Reach::Any {
            e.expose.advanced = None;
        } else if e.expose.advanced.as_ref().map(|(id, _)| id) != Some(&rule.id) {
            e.expose.advanced = Some((rule.id.clone(), rule.preserve_host || rule.force_ssl));
        }
        show(&rule, &mut e.expose);
    }
    // Without a rule the form and the panel are not drawn: nothing of theirs is clicked.
    if e.draft.is_none() {
        e.expose.hits.clear();
    }
    e.expose.snap.take(env.app, *env.focus);
    pair_panel::sync(e, env);
}

/// The `pair` command: show the port it names, or one that asks for pairing, and bring
/// the pair panel into focus.
fn on_pair(e: &mut E, env: &mut Env, pair: PairRequest) {
    let all = editor::list(&EXPOSE, env.app).to_vec();
    let proxy = env.app.settings.as_ref().map(|s| s.port);
    let named = pair
        .port
        .and_then(|port| all.iter().find(|rule| rule.local_port == port));
    if let (Some(port), None) = (pair.port, named) {
        env.toast(format!("Nothing is exposed on port {port}"));
    }
    let pick = named
        .or_else(|| all.iter().find(|rule| rule.paired_only && rule.enabled))
        .or_else(|| all.iter().find(|rule| rule.paired_only))
        .map(|rule| rule.id.clone());
    if let Some(id) = pick {
        editor::select(e, &EXPOSE, env, &id);
    } else if all.is_empty() {
        // No port at all: start the one the old Pair dialog offered, for the user to save.
        let local_port = free_port(&all, proxy, FIRST_PORT);
        editor::create(e, &EXPOSE, env);
        // Unsaved edits made the start wait for the unsaved bar: they are not touched.
        if e.parked.is_none() {
            editor::edit(e, env, |rule| {
                rule.local_port = local_port;
                rule.any_domain = true;
                rule.paired_only = true;
            });
        }
    }
    *env.focus = stop(ExposeStop::Pair);
    *env.dirty = true;
}

/// The form's stops, then the panel's.
fn stops(e: &E) -> Vec<RuleStop> {
    let Some(rule) = &e.draft else {
        return Vec::new();
    };
    the_port::stops(rule, &e.expose)
        .into_iter()
        .chain(pair_panel::stops(e))
        .map(RuleStop::Expose)
        .collect()
}

fn height(e: &mut E, _: &mut Env, w: u16) -> u16 {
    // Asked once as each frame is laid out, before the form and the rail draw: where
    // they were drawn before is forgotten.
    e.expose.hits.clear();
    let Some(rule) = &e.draft else {
        return 0;
    };
    layout::height(&the_port::items(rule, &e.expose, Focus::default(), w))
}

/// Draws the form in `at`, `skip` rows of it scrolled away above.
fn draw(f: &mut Frame, at: Rect, skip: u16, e: &mut E, env: &mut Env, theme: &Theme) {
    let Some(rule) = e.draft.clone() else {
        return;
    };
    e.expose.focus(*env.focus);
    let items = the_port::items(&rule, &e.expose, *env.focus, at.width);
    let hits = layout::draw(f, at, skip, &items, &e.expose, theme);
    e.expose.hits.extend(hits);
}

// ------------------------------------------------------------------------------ input

/// A key while a control of the form or the panel has the focus; false when it is not
/// the control's.
fn key(e: &mut E, env: &mut Env, at: RuleStop, key: &KeyEvent, event: &Event) -> bool {
    let Some(at) = expose_stop(at) else {
        return false;
    };
    e.expose.focus(*env.focus);
    // A select's open list owns the keys, all but quitting.
    if let Some(id) = e.expose.open_select() {
        if crate::actions::is(crate::actions::Action::Quit, key) {
            return false;
        }
        if let Some(WidgetEvent::Selected(i)) = e.expose.select_mut(id).handle(event) {
            pair_panel::chose(e, env, id, i);
        }
        *env.dirty = true;
        return true;
    }
    if super::rules::window_key(key)
        || matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::Esc)
    {
        return false;
    }
    if let Some(id) = field_of(at) {
        let Some(field) = e.expose.field_mut(id) else {
            return false;
        };
        let answer = field.handle(event);
        *env.dirty = true;
        return match answer {
            Some(WidgetEvent::Changed) => {
                the_port::changed(e, env, id);
                true
            }
            Some(_) => true,
            // Letters and the field's own keys stay in the field.
            None => !key.modifiers.contains(KeyModifiers::CONTROL),
        };
    }
    if at.in_rail() {
        pair_panel::handle_key(e, env, at, key, event)
    } else {
        the_port::handle_key(e, env, at, key)
    }
}

/// A bracketed paste into the focused field.
fn paste(e: &mut E, env: &mut Env, at: RuleStop, text: &str) {
    let Some(id) = expose_stop(at).and_then(field_of) else {
        return;
    };
    e.expose.focus(*env.focus);
    let Some(field) = e.expose.field_mut(id) else {
        return;
    };
    if field.handle(&Event::Paste(text.to_string())) == Some(WidgetEvent::Changed) {
        the_port::changed(e, env, id);
    }
    *env.dirty = true;
}

/// A click on a control of the form or the panel, or anywhere while a select's list is
/// open; false for the scaffold (the wheel, the rest of the screen).
fn mouse(e: &mut E, env: &mut Env, mouse: &MouseEvent, event: &Event) -> bool {
    if mouse.kind != MouseEventKind::Down(MouseButton::Left) || e.draft.is_none() {
        return false;
    }
    // A select's open list takes the next click, wherever it is.
    if let Some(id) = e.expose.open_select() {
        if let Some(WidgetEvent::Selected(i)) = e.expose.select_mut(id).handle(event) {
            pair_panel::chose(e, env, id, i);
        }
        *env.dirty = true;
        return true;
    }
    let at = Position::new(mouse.column, mouse.row);
    let Some(s) = e
        .expose
        .hits
        .iter()
        .rev()
        .find(|(rect, _)| rect.contains(at))
        .map(|(_, s)| *s)
    else {
        return false;
    };
    // A press elsewhere while naming keeps the name before what the press does.
    if e.renaming.is_some() {
        editor::keep_name(e);
    }
    click(e, env, s, event);
    true
}

/// What a click on a control does.
fn click(e: &mut E, env: &mut Env, at: ExposeStop, event: &Event) {
    *env.dirty = true;
    // Fields and selects take the focus; a field puts its cursor where it was clicked.
    if let Some(id) = field_of(at) {
        *env.focus = stop(at);
        e.expose.focus(*env.focus);
        if let Some(field) = e.expose.field_mut(id) {
            let _ = field.handle(event);
        }
        return;
    }
    match at {
        ExposeStop::Network | ExposeStop::Port => {
            *env.focus = stop(at);
            e.expose.focus(*env.focus);
            let id = if at == ExposeStop::Network {
                SelectId::Network
            } else {
                SelectId::Port
            };
            let _ = e.expose.select_mut(id).handle(event);
        }
        ExposeStop::Reach => {
            if let Some(WidgetEvent::Selected(i)) = e.expose.reach.handle(event) {
                if let Some((next, _)) = the_port::REACHES.get(i) {
                    the_port::set_reach(e, env, *next);
                }
            }
        }
        ExposeStop::Pair => *env.focus = stop(at),
        // Buttons and ticks do not take the focus on a press, as the app's.
        _ if at.in_rail() => pair_panel::press(e, env, at),
        _ => the_port::press(e, env, at),
    }
}
