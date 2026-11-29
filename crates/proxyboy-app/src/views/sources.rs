//! `Sources` of `src/components/Sources.tsx`, with `useSourcesTree` of
//! `src/store/derived.ts`: the left column. All flows, Trace, the pinned hosts (sorted
//! by the chosen order, or arranged by dragging), the apps on this machine, the devices
//! and the hosts, each a scope of the flow table; a menu on every host (pin, copy, skip,
//! clear) and a field that filters the hosts.
//!
//! The rows are drawn in gpui's `list`: one list of rows, section captions and the
//! "no host" line, each kept by its own key so that the list keeps its place when rows
//! come and go.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    canvas, div, list, prelude::*, px, AnyElement, App, Bounds, Context, CursorStyle,
    DragMoveEvent, ElementId, Entity, FontWeight, ListAlignment, ListState, MouseButton,
    MouseDownEvent, Pixels, Point, Role, SharedString, Subscription, Toggled, WeakEntity, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::Scrollbar;
use gpui_component::ElementExt as _;

use crate::assets;
use crate::bridge;
use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::flows::Flows;
use crate::model::ui::{Ui, View};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::context_menu::{ContextMenu, MenuEntry, MenuItem};
use crate::widgets::reveal::stop;
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::tooltip::tooltip;
use crate::widgets::{focus_ring, icon};
use proxyboy_logic::filters::{Scope, EMPTY_SCOPE};
use proxyboy_logic::pins::{locale_compare, move_pinned, order_pinned, PinnedSort};
use proxyboy_logic::platform::THIS_MACHINE;

const PINNED_SORT_LABELS: [(PinnedSort, &str); 4] = [
    (PinnedSort::Name, "Sort by name"),
    (PinnedSort::Requests, "Most flows first"),
    (PinnedSort::Recent, "Recently pinned first"),
    (PinnedSort::Manual, "Manual order"),
];

/// How far the pointer has to travel before a press on a pinned host becomes a drag.
const DRAG_THRESHOLD_PX: f32 = 4.;

/// `py-2` of the scrolling part of the column.
const LIST_PADDING: f32 = 8.;

/// `h-[26px]`: every row of the column.
const ROW_HEIGHT: f32 = 26.;

// ---- useSourcesTree ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostNode {
    pub host: String,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientNode {
    pub client: String,
    pub count: usize,
    pub hosts: Vec<HostNode>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourcesTree {
    pub clients: Vec<ClientNode>,
    pub hosts: Vec<HostNode>,
    pub total: usize,
}

fn to_nodes(map: HashMap<&str, usize>) -> Vec<HostNode> {
    let mut nodes: Vec<HostNode> = map
        .into_iter()
        .map(|(host, count)| HostNode {
            host: host.to_string(),
            count,
        })
        .collect();
    nodes.sort_by(|a, b| locale_compare(&a.host, &b.host));
    nodes
}

/// Client → host and host trees for the sources column, built from every captured flow.
pub fn sources_tree(flows: &Flows) -> SourcesTree {
    let mut clients: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    let mut hosts: HashMap<&str, usize> = HashMap::new();
    for flow in flows.by_id.values() {
        *hosts.entry(flow.host.as_str()).or_default() += 1;
        *clients
            .entry(flow.client.as_str())
            .or_default()
            .entry(flow.host.as_str())
            .or_default() += 1;
    }
    let mut clients: Vec<ClientNode> = clients
        .into_iter()
        .map(|(client, map)| ClientNode {
            client: client.to_string(),
            count: map.values().sum(),
            hosts: to_nodes(map),
        })
        .collect();
    clients.sort_by(|a, b| locale_compare(&a.client, &b.client));
    SourcesTree {
        clients,
        hosts: to_nodes(hosts),
        total: flows.by_id.len(),
    }
}

/// A phone or another machine is listed by its address; a program on this Mac by its name.
fn is_device(client: &str) -> bool {
    let dotted_quad = {
        let parts: Vec<&str> = client.split('.').collect();
        parts.len() == 4
            && parts.iter().all(|part| {
                (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
            })
    };
    dotted_quad || client.contains(':')
}

/// `host.replace(/:\d+$/, '')`: the host a skip names, without its port.
fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

// ---- the rows ----

/// Which side of a row the drop line is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edge {
    Top,
    Bottom,
}

/// What a row's click opens.
#[derive(Clone, Debug)]
enum Opens {
    Scope(Scope),
    Trace,
}

#[derive(Clone)]
struct RowItem {
    label: SharedString,
    /// Shown after the label in a quieter colour, such as the name of a paired device.
    detail: Option<SharedString>,
    count: Option<usize>,
    active: bool,
    opens: Opens,
    /// A host listed under the app or device that called it.
    nested: bool,
    /// Set on a row that has hosts under it: whether they are shown, and the key that
    /// folds them.
    expanded: Option<(bool, String)>,
    /// The host whose menu a right-click opens.
    menu_host: Option<String>,
    /// A pinned host that can be dragged to another place.
    drag_host: Option<String>,
    dragging: bool,
    drop_edge: Option<Edge>,
}

#[derive(Clone, Copy)]
struct PinnedActions {
    all_active: bool,
    sort: bool,
}

#[derive(Clone)]
struct SectionItem {
    key: &'static str,
    title: SharedString,
    open: bool,
    pinned: Option<PinnedActions>,
}

#[derive(Clone)]
enum Item {
    Row(RowItem),
    Section(SectionItem),
    NoHost(SharedString),
}

/// What the column shows: its items by key, the index of the first pinned host among
/// them, every pinned host in order and those on screen.
struct Rows {
    items: Vec<(String, Item)>,
    first_pinned: usize,
    all_pinned: Vec<String>,
    shown_pinned: Vec<String>,
}

/// A pinned host being pressed: it becomes a drag once the pointer has moved.
struct Press {
    host: String,
    start_y: Pixels,
    /// The place among the shown hosts it would land in; none until it is a drag.
    index: Option<usize>,
    /// What the press saw: every pinned host in order, and those on screen.
    all: Vec<String>,
    shown: Vec<String>,
    /// gpui took the press for a drag: it sends no click on the release.
    dragged: bool,
    /// Escape came before the press became a drag: it never becomes one, and the
    /// release is still a click.
    escaped: bool,
    /// Escape gives the drag up with the button still down; dropped once used.
    _escape: Option<Subscription>,
}

/// The payload of a pinned host being dragged.
struct PinDrag;

/// A drag draws nothing under the pointer.
struct NoGhost;

impl Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct Sources {
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    ui: Entity<Ui>,
    devices: Entity<Devices>,
    tree: Rc<SourcesTree>,
    tree_version: Option<u64>,
    /// Sections that are folded away, and the apps and devices whose hosts are shown.
    folded: HashSet<String>,
    query: String,
    filter: Entity<InputState>,
    menu: Option<(Entity<ContextMenu>, Subscription)>,
    press: Option<Press>,
    list: ListState,
    /// The key of each item the list holds, to tell it which ones changed.
    keys: Vec<String>,
    /// Where the sort button was last drawn: its menu opens under it.
    sort_button: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Whether the column is on screen. React mounts it with capture and the sources
    /// toggle; a remount starts with nothing folded, no filter and the list at its top.
    mounted: bool,
    _subscriptions: Vec<Subscription>,
}

impl Sources {
    pub fn new(
        app: Entity<AppModel>,
        flows: Entity<Flows>,
        ui: Entity<Ui>,
        devices: Entity<Devices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| input_state("Filter hosts", window, cx));
        let _subscriptions = vec![
            cx.observe(&flows, |_, _, cx| cx.notify()),
            cx.observe_in(&ui, window, |this, ui, window, cx| {
                let ui = ui.read(cx);
                this.set_mounted(ui.view == View::Capture && ui.sources_visible, window, cx);
                cx.notify();
            }),
            cx.observe(&devices, |_, _, cx| cx.notify()),
            cx.subscribe(&filter, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];
        Self {
            app,
            flows,
            ui,
            devices,
            tree: Rc::default(),
            tree_version: None,
            folded: HashSet::new(),
            query: String::new(),
            filter,
            menu: None,
            press: None,
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            keys: Vec::new(),
            sort_button: Rc::default(),
            mounted: true,
            _subscriptions,
        }
    }

    fn set_mounted(&mut self, mounted: bool, window: &mut Window, cx: &mut Context<Self>) {
        if mounted == self.mounted {
            return;
        }
        self.mounted = mounted;
        if !mounted {
            self.folded.clear();
            self.query.clear();
            self.filter
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.menu = None;
            self.press = None;
            self.list.reset(0);
            self.keys.clear();
        }
    }

    fn toggle(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.folded.remove(key) {
            self.folded.insert(key.to_string());
        }
        cx.notify();
    }

    fn section_open(&self, key: &str) -> bool {
        !self.folded.contains(key)
    }

    /// The other way round for apps and devices: their hosts stay folded until asked for.
    fn client_open(&self, client: &str) -> bool {
        self.folded.contains(&format!("client:{client}"))
    }

    fn open(&mut self, opens: &Opens, cx: &mut Context<Self>) {
        match opens {
            Opens::Scope(scope) => {
                let scope = scope.clone();
                self.ui.update(cx, |ui, cx| ui.set_scope(scope, cx));
            }
            Opens::Trace => self.ui.update(cx, |ui, cx| ui.set_view(View::Trace, cx)),
        }
    }

    fn open_menu(
        &mut self,
        position: Point<Pixels>,
        items: Vec<MenuItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = ContextMenu::open(position, items, window, cx);
        let subscription = cx.subscribe(&menu, |this, menu, _: &gpui::DismissEvent, cx| {
            if this.menu.as_ref().is_some_and(|(open, _)| *open == menu) {
                this.menu = None;
                cx.notify();
            }
        });
        self.menu = Some((menu, subscription));
        cx.notify();
    }

    fn host_menu(
        &mut self,
        host: String,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pinned = self.ui.read(cx).pinned_hosts.contains(&host);
        let ui = self.ui.clone();
        let app = self.app.clone();
        let flows = self.flows.clone();
        let items = vec![
            MenuEntry::new(if pinned { "Unpin" } else { "Pin" }, {
                let (ui, host) = (ui.clone(), host.clone());
                move |_, cx| ui.update(cx, |ui, cx| ui.toggle_pinned(&host, cx))
            })
            .into(),
            MenuEntry::new("Copy host", {
                let host = host.clone();
                move |_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(host.clone()))
            })
            .into(),
            MenuItem::Separator,
            MenuEntry::new("Skip this host", {
                let host = host.clone();
                move |_, cx| skip_host(&host, &app, &ui, cx)
            })
            .into(),
            MenuEntry::new("Clear flows of this host", move |_, cx| {
                let ids: Vec<u64> = flows
                    .read(cx)
                    .by_id
                    .values()
                    .filter(|flow| flow.host == host)
                    .map(|flow| flow.id)
                    .collect();
                bridge::host(cx).clear_flows(Some(ids));
            })
            .danger()
            .into(),
        ];
        self.open_menu(position, items, window, cx);
    }

    fn open_sort_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = self.sort_button.get() else {
            return;
        };
        let current = self.ui.read(cx).pinned_sort;
        let items = PINNED_SORT_LABELS
            .iter()
            .map(|&(sort, label)| {
                let ui = self.ui.clone();
                MenuEntry::new(label, move |_, cx| {
                    ui.update(cx, |ui, cx| ui.set_pinned_sort(sort, cx))
                })
                .checked(sort == current)
                .into()
            })
            .collect();
        let at = Point::new(bounds.left(), bounds.bottom() + px(4.));
        self.open_menu(at, items, window, cx);
    }

    /// Starts watching a press on a pinned host; it becomes a drag once the pointer has
    /// moved.
    fn press_pinned(
        &mut self,
        host: String,
        event: &MouseDownEvent,
        all: Vec<String>,
        shown: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shown.len() < 2 {
            return;
        }
        let this = cx.entity().downgrade();
        let target = window.window_handle();
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key != "escape" || window.window_handle() != target {
                return;
            }
            // The drag is given up; the view stays. Before it was a drag, the press is
            // only no longer watched: its release is still a click.
            let _ = this.update(cx, |this, cx| match this.press.as_mut() {
                Some(press) if press.index.is_none() => {
                    press.escaped = true;
                    press._escape = None;
                }
                Some(_) => {
                    this.press = None;
                    cx.notify();
                }
                None => {}
            });
            cx.stop_propagation();
        });
        self.press = Some(Press {
            host,
            start_y: event.position.y,
            index: None,
            all,
            shown,
            dragged: false,
            escaped: false,
            _escape: Some(escape),
        });
    }

    fn drag_to(&mut self, y: Pixels, first_pinned: usize, cx: &mut Context<Self>) {
        let Some(press) = self.press.as_mut() else {
            return;
        };
        press.dragged = true;
        // Only up-and-down movement counts towards a drag.
        if press.escaped
            || press.index.is_none() && f32::from((y - press.start_y).abs()) < DRAG_THRESHOLD_PX
        {
            return;
        }
        // The host lands before the first row whose middle is below the pointer. The
        // pinned rows are one height and follow each other, so one drawn row places
        // them all.
        let count = press.shown.len();
        let top = (0..count).find_map(|position| {
            item_bounds(&self.list, first_pinned + position)
                .map(|bounds| bounds.top() - px(ROW_HEIGHT * position as f32))
        });
        let Some(top) = top else {
            return;
        };
        let above = (0..count)
            .filter(|&position| y > top + px(ROW_HEIGHT * position as f32 + ROW_HEIGHT / 2.))
            .count();
        let index = above.min(count);
        if press.index != Some(index) {
            press.index = Some(index);
            cx.notify();
        }
    }

    fn release(&mut self, at: Point<Pixels>, first_pinned: usize, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else {
            return;
        };
        cx.notify();
        match press.index {
            Some(index) => {
                if let Some(order) = move_pinned(&press.all, &press.shown, &press.host, index) {
                    self.ui.update(cx, |ui, cx| ui.arrange_pinned(order, cx));
                }
            }
            // Not a drag: released on its row, the press was a click, which gpui does
            // not send once it took the press for a drag.
            None if press.dragged && self.on_pinned_row(&press, at, first_pinned) => {
                let scope = Scope {
                    client: None,
                    host: Some(press.host),
                    pinned_only: false,
                };
                self.ui.update(cx, |ui, cx| ui.set_scope(scope, cx));
            }
            None => {}
        }
    }

    /// Whether `at` is on the row of the pressed host (its button, inside the row's
    /// margin).
    fn on_pinned_row(&self, press: &Press, at: Point<Pixels>, first_pinned: usize) -> bool {
        let Some(position) = press.shown.iter().position(|host| *host == press.host) else {
            return false;
        };
        item_bounds(&self.list, first_pinned + position).is_some_and(|bounds| {
            at.y >= bounds.top()
                && at.y < bounds.bottom()
                && at.x >= bounds.left() + px(6.)
                && at.x < bounds.right() - px(6.)
        })
    }

    /// Brings the list's items in line with `keys`, keeping what did not change.
    fn splice(&mut self, keys: Vec<String>) {
        if keys == self.keys {
            return;
        }
        let prefix = self
            .keys
            .iter()
            .zip(&keys)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.keys[prefix..]
            .iter()
            .rev()
            .zip(keys[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        self.list.splice(
            prefix..self.keys.len() - suffix,
            keys.len() - prefix - suffix,
        );
        self.keys = keys;
    }

    /// The rows of the column (`useSourcesTree` and the JSX of Sources.tsx).
    fn items(&mut self, cx: &mut Context<Self>) -> Rows {
        let flows = self.flows.read(cx);
        if self.tree_version != Some(flows.version) {
            self.tree_version = Some(flows.version);
            self.tree = Rc::new(sources_tree(flows));
        }
        let line_count = flows.trace_lines.len();
        let tree = self.tree.clone();
        let ui = self.ui.read(cx);
        // A paired device's flows are grouped under its address; its name says whose it is.
        let device_names: HashMap<String, String> = self
            .devices
            .read(cx)
            .list
            .iter()
            .flat_map(|list| &list.devices)
            .filter(|device| !device.name.is_empty())
            .map(|device| (device.ip.to_string(), device.name.clone()))
            .collect();

        let needle = self.query.trim().to_lowercase();
        let visible = |hosts: &[HostNode]| -> Vec<HostNode> {
            hosts
                .iter()
                .filter(|h| needle.is_empty() || h.host.to_lowercase().contains(&needle))
                .cloned()
                .collect()
        };
        let in_capture = ui.view == View::Capture;
        let scope = &ui.filter.scope;
        let is_active = |other: &Scope| in_capture && scope == other;

        let counts: HashMap<String, usize> = tree
            .hosts
            .iter()
            .map(|h| (h.host.clone(), h.count))
            .collect();
        // Every pinned host in order; only those with traffic have a row.
        let all_pinned = order_pinned(&ui.pinned_hosts, &counts, ui.pinned_sort, &ui.pinned_order);
        let pinned: Vec<HostNode> = all_pinned
            .iter()
            .filter_map(|host| {
                counts.get(host).map(|&count| HostNode {
                    host: host.clone(),
                    count,
                })
            })
            .collect();
        let shown_pinned = visible(&pinned);
        let shown_hosts: Vec<String> = shown_pinned.iter().map(|h| h.host.clone()).collect();

        let drag = self
            .press
            .as_ref()
            .and_then(|press| press.index.map(|index| (press.host.clone(), index)));
        // Where the line goes for the row at `position`; none while the drag would change
        // nothing.
        let drop_edge = |position: usize| -> Option<Edge> {
            let (host, index) = drag.as_ref()?;
            // A host no longer listed is at -1, as `findIndex` says.
            let from = shown_pinned.iter().position(|h| &h.host == host);
            let unchanged = match from {
                Some(from) => *index == from || *index == from + 1,
                None => *index == 0,
            };
            if unchanged {
                return None;
            }
            if *index == position {
                return Some(Edge::Top);
            }
            (*index == shown_pinned.len() && position + 1 == shown_pinned.len())
                .then_some(Edge::Bottom)
        };

        let row = |label: &str, count: Option<usize>, active: bool, opens: Opens| RowItem {
            label: label.to_string().into(),
            detail: None,
            count,
            active,
            opens,
            nested: false,
            expanded: None,
            menu_host: None,
            drag_host: None,
            dragging: false,
            drop_edge: None,
        };

        let mut items: Vec<(String, Item)> = Vec::new();
        items.push((
            "all".into(),
            Item::Row(row(
                "All flows",
                Some(tree.total),
                is_active(&EMPTY_SCOPE),
                Opens::Scope(EMPTY_SCOPE),
            )),
        ));
        items.push((
            "trace".into(),
            Item::Row(row(
                "Trace",
                Some(line_count),
                ui.view == View::Trace,
                Opens::Trace,
            )),
        ));

        let mut first_pinned = 0;
        if !pinned.is_empty() {
            let every_pinned = Scope {
                client: None,
                host: None,
                pinned_only: true,
            };
            let open = self.section_open("pinned");
            let sort = pinned.len() > 1;
            items.push((
                format!("section:pinned:{sort}"),
                Item::Section(SectionItem {
                    key: "pinned",
                    title: "Pinned".into(),
                    open,
                    pinned: Some(PinnedActions {
                        all_active: is_active(&every_pinned),
                        sort,
                    }),
                }),
            ));
            if open {
                first_pinned = items.len();
                for (position, h) in shown_pinned.iter().enumerate() {
                    let own = Scope {
                        client: None,
                        host: Some(h.host.clone()),
                        pinned_only: false,
                    };
                    items.push((
                        format!("pinned:{}", h.host),
                        Item::Row(RowItem {
                            menu_host: Some(h.host.clone()),
                            drag_host: Some(h.host.clone()),
                            dragging: drag.as_ref().is_some_and(|(host, _)| *host == h.host),
                            drop_edge: drop_edge(position),
                            // The same host is listed again under Hosts; one selection,
                            // shown once.
                            ..row(&h.host, Some(h.count), is_active(&own), Opens::Scope(own))
                        }),
                    ));
                }
            }
        }

        let apps: Vec<&ClientNode> = tree
            .clients
            .iter()
            .filter(|c| !is_device(&c.client))
            .collect();
        let phones: Vec<&ClientNode> = tree
            .clients
            .iter()
            .filter(|c| is_device(&c.client))
            .collect();
        // An app or a device, with the hosts it called under it once unfolded or while
        // the filter finds one.
        let client_rows = |items: &mut Vec<(String, Item)>, clients: &[&ClientNode]| {
            for c in clients {
                let hosts = visible(&c.hosts);
                if !needle.is_empty() && hosts.is_empty() {
                    continue;
                }
                let open = self.client_open(&c.client) || !needle.is_empty();
                let own = Scope {
                    client: Some(c.client.clone()),
                    host: None,
                    pinned_only: false,
                };
                items.push((
                    format!("client:{}", c.client),
                    Item::Row(RowItem {
                        detail: device_names.get(&c.client).map(|name| name.clone().into()),
                        expanded: Some((open, format!("client:{}", c.client))),
                        ..row(&c.client, Some(c.count), is_active(&own), Opens::Scope(own))
                    }),
                ));
                if open {
                    for h in &hosts {
                        let under = Scope {
                            client: Some(c.client.clone()),
                            host: Some(h.host.clone()),
                            pinned_only: false,
                        };
                        items.push((
                            format!("client:{}:{}", c.client, h.host),
                            Item::Row(RowItem {
                                nested: true,
                                menu_host: Some(h.host.clone()),
                                ..row(
                                    &h.host,
                                    Some(h.count),
                                    is_active(&under),
                                    Opens::Scope(under),
                                )
                            }),
                        ));
                    }
                }
            }
        };

        let section = |items: &mut Vec<(String, Item)>, key: &'static str, title: String| {
            let open = self.section_open(key);
            items.push((
                format!("section:{key}"),
                Item::Section(SectionItem {
                    key,
                    title: title.into(),
                    open,
                    pinned: None,
                }),
            ));
            open
        };
        if !apps.is_empty() && section(&mut items, "apps", format!("Apps on {THIS_MACHINE}")) {
            client_rows(&mut items, &apps);
        }
        if !phones.is_empty() && section(&mut items, "devices", "Devices".into()) {
            client_rows(&mut items, &phones);
        }
        if !tree.hosts.is_empty() && section(&mut items, "hosts", "Hosts".into()) {
            let hosts = visible(&tree.hosts);
            for h in &hosts {
                let own = Scope {
                    client: None,
                    host: Some(h.host.clone()),
                    pinned_only: false,
                };
                // A pinned host shows its selection in the Pinned list above.
                let active = is_active(&own) && !shown_hosts.contains(&h.host);
                items.push((
                    format!("host:{}", h.host),
                    Item::Row(RowItem {
                        menu_host: Some(h.host.clone()),
                        ..row(&h.host, Some(h.count), active, Opens::Scope(own))
                    }),
                ));
            }
            if !needle.is_empty() && hosts.is_empty() {
                items.push((
                    "no-host".into(),
                    Item::NoHost(format!("no host contains “{}”", self.query.trim()).into()),
                ));
            }
        }
        Rows {
            items,
            first_pinned,
            all_pinned,
            shown_pinned: shown_hosts,
        }
    }
}

/// Where an item of the list is drawn, in window coordinates. `bounds_for_item` leaves
/// out the list's top padding, which the list draws every item below.
fn item_bounds(list: &ListState, index: usize) -> Option<Bounds<Pixels>> {
    list.bounds_for_item(index).map(|bounds| {
        Bounds::new(
            bounds.origin + Point::new(px(0.), px(LIST_PADDING)),
            bounds.size,
        )
    })
}

/// Skip this host: left encrypted from now on, saved with the settings.
fn skip_host(host: &str, app: &Entity<AppModel>, ui: &Entity<Ui>, cx: &mut App) {
    let name = without_port(host).to_string();
    let Some(settings) = app.read(cx).settings.clone() else {
        return;
    };
    if settings.ssl_exclude.contains(&name) {
        return;
    }
    let mut next = settings;
    next.ssl_exclude.push(name.clone());
    let saved = app.update(cx, |app, cx| app.save_settings(next, cx));
    let ui = ui.clone();
    cx.spawn(async move |cx| {
        saved.await;
        // As the TSX does: the message follows the save whatever it answered.
        ui.update(cx, |ui, cx| {
            ui.show_toast(format!("{name} is skipped: left encrypted from now on"), cx)
        });
    })
    .detach();
}

/// The group a row's chevron and a section's caption light up with.
const TOGGLE_GROUP: &str = "sources-toggle";
const SECTION_GROUP: &str = "sources-section";
const SORT_GROUP: &str = "sources-sort";

struct RowContext {
    this: WeakEntity<Sources>,
    tips: bool,
    all_pinned: Rc<Vec<String>>,
    shown_pinned: Rc<Vec<String>>,
    sort_button: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// An element id made of the item's key, so that what an element keeps (a tooltip, a
/// hover) stays with its host when the rows move.
fn key_id(part: &str, key: &str) -> ElementId {
    ElementId::Name(format!("{part}:{key}").into())
}

fn render_row(key: &str, row: &RowItem, rcx: &RowContext, t: &Tokens) -> AnyElement {
    let title: SharedString = match &row.detail {
        Some(detail) => format!("{} · {detail}", row.label).into(),
        None => row.label.clone(),
    };
    // `min-w-0 flex-1 truncate`: the label and, quieter, the detail.
    let label = {
        let text = match &row.detail {
            Some(detail) => format!("{} · {detail}", row.label),
            None => row.label.to_string(),
        };
        let mut highlights = Vec::new();
        if row.detail.is_some() {
            let start = row.label.len();
            highlights.push((
                start..text.len(),
                gpui::HighlightStyle {
                    color: Some(t.faint),
                    font_weight: Some(FontWeight::NORMAL),
                    ..Default::default()
                },
            ));
        }
        div()
            .min_w_0()
            .flex_1()
            .truncate()
            .child(gpui::StyledText::new(text).with_highlights(highlights))
    };
    let opens = row.opens.clone();
    let main = stop(
        div()
            .id(key_id("open", key))
            .role(Role::Button)
            .aria_label(title.clone())
            .focus_visible(|s| s.shadow(focus_ring(t)))
            .rounded(px(5.))
            .flex()
            .h_full()
            .min_w_0()
            .flex_1()
            .items_center()
            .gap(px(6.))
            .pr(px(8.))
            .pl(px(if row.nested { 20. } else { 8. }))
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click({
                let this = rcx.this.clone();
                move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| this.open(&opens, cx));
                }
            })
            .when(rcx.tips, |this| this.tooltip(tooltip(title)))
            .child(label)
            .when_some(row.count, |this, count| {
                this.child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.faint)
                        .child(count.to_string()),
                )
            }),
    );

    let toggle = row.expanded.clone().map(|(expanded, fold)| {
        let this = rcx.this.clone();
        // In the row's left padding, so the labels of all rows stay in one line.
        stop(
            div()
                .id(key_id("toggle", key))
                .group(TOGGLE_GROUP)
                .role(Role::Button)
                .aria_expanded(expanded)
                .aria_label(format!(
                    "{} the hosts of {}",
                    if expanded { "Hide" } else { "Show" },
                    row.label
                ))
                .focus_visible(|s| s.shadow(focus_ring(t)))
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(-6.))
                .w(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .on_any_mouse_down(|_, window, _| window.prevent_default())
                .on_click(move |_, _, cx| {
                    // Drawn over the row's own button: the click is this one's alone.
                    cx.stop_propagation();
                    let _ = this.update(cx, |this, cx| this.toggle(&fold, cx));
                })
                .child(
                    icon(
                        if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        px(9.),
                        t.faint,
                    )
                    .group_hover(TOGGLE_GROUP, |s| s.text_color(t.fg)),
                ),
        )
    });

    let drop_line = row.drop_edge.map(|edge| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .h(px(2.))
            .rounded_full()
            .bg(t.wire)
            .map(|this| match edge {
                Edge::Top => this.top(px(-1.)),
                Edge::Bottom => this.bottom(px(-1.)),
            })
    });

    let menu_host = row.menu_host.clone();
    let drag_host = row.drag_host.clone();
    // `mx-1.5`: a list item spans the list, so the margin is the padding of a wrapper.
    let row = div()
        .id(key_id("row", key))
        .relative()
        .w_full()
        .flex()
        .h(px(ROW_HEIGHT))
        .items_center()
        .rounded(px(5.))
        .font_family(assets::MONO)
        .text_size(px(12.))
        .map(|this| {
            if row.active {
                this.bg(t.select)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.fg)
            } else {
                this.text_color(t.muted).hover(|s| s.bg(t.hover))
            }
        })
        .when(row.dragging, |this| this.opacity(0.5))
        .when_some(menu_host, |this, host| {
            let sources = rcx.this.clone();
            this.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let host = host.clone();
                let _ = sources.update(cx, |this, cx| {
                    this.host_menu(host, event.position, window, cx)
                });
            })
        })
        .when_some(drag_host, |this, host| {
            let sources = rcx.this.clone();
            let all = rcx.all_pinned.clone();
            let shown = rcx.shown_pinned.clone();
            this.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let (host, all, shown) = (host.clone(), all.to_vec(), shown.to_vec());
                let _ = sources.update(cx, |this, cx| {
                    this.press_pinned(host, event, all, shown, window, cx)
                });
            })
            .when(rcx.shown_pinned.len() >= 2, |this| {
                this.on_drag(PinDrag, |_, _, _, cx| cx.new(|_| NoGhost))
            })
        })
        .child(main)
        .children(toggle)
        .children(drop_line);
    div().w_full().px(px(6.)).child(row).into_any_element()
}

fn render_section(key: &str, section: &SectionItem, rcx: &RowContext, t: &Tokens) -> AnyElement {
    let fold = section.key;
    let this = rcx.this.clone();
    let open = section.open;
    let title = stop(
        div()
            .id(key_id("section", key))
            .group(SECTION_GROUP)
            .role(Role::Button)
            .aria_expanded(open)
            .aria_label(section.title.clone())
            .focus_visible(|s| s.shadow(focus_ring(t)))
            .flex()
            .min_w_0()
            .flex_1()
            .items_center()
            .gap(px(4.))
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(move |_, _, cx| {
                let _ = this.update(cx, |this, cx| this.toggle(fold, cx));
            })
            // `<Caption className="truncate group-hover:text-fg">`
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(assets::MONO)
                    .text_size(px(10.))
                    .text_color(t.faint)
                    .group_hover(SECTION_GROUP, |s| s.text_color(t.fg))
                    .child(section.title.to_uppercase()),
            )
            .when(!open, |this| {
                this.child(icon("chevron-right", px(9.), t.faint))
            }),
    );

    let actions = section.pinned.map(|actions| {
        let all = {
            let ui = rcx.this.clone();
            stop(
                div()
                    .id("pinned-all")
                    .role(Role::Button)
                    .aria_toggled(if actions.all_active {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .focus_visible(|s| s.shadow(focus_ring(t)))
                    .rounded(px(3.))
                    .px(px(4.))
                    .font_family(assets::MONO)
                    .text_size(px(10.))
                    .map(|this| {
                        if actions.all_active {
                            this.bg(t.select)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                        } else {
                            this.text_color(t.faint).hover(|s| s.text_color(t.fg))
                        }
                    })
                    .when(rcx.tips, |this| {
                        this.tooltip(tooltip("Show the flows of every pinned host"))
                    })
                    .on_any_mouse_down(|_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| {
                        let _ = ui.update(cx, |this, cx| {
                            this.open(
                                &Opens::Scope(Scope {
                                    client: None,
                                    host: None,
                                    pinned_only: true,
                                }),
                                cx,
                            )
                        });
                    })
                    .child("all"),
            )
        };
        let sort = actions.sort.then(|| {
            let this = rcx.this.clone();
            let bounds = rcx.sort_button.clone();
            stop(
                div()
                    .id("pinned-sort")
                    .group(SORT_GROUP)
                    .role(Role::Button)
                    .aria_label("Sort pinned hosts")
                    .focus_visible(|s| s.shadow(focus_ring(t)))
                    .flex()
                    .size(px(16.))
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .when(rcx.tips, |this| this.tooltip(tooltip("Sort pinned hosts")))
                    .on_any_mouse_down(|_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| this.open_sort_menu(window, cx));
                    })
                    .on_prepaint(move |b, _, _| bounds.set(Some(b)))
                    .child(
                        icon("arrow-down-up", px(10.), t.faint)
                            .group_hover(SORT_GROUP, |s| s.text_color(t.fg)),
                    ),
            )
        });
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(all)
            .children(sort)
    });

    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(4.))
        .pt(px(12.))
        .pr(px(10.))
        .pb(px(4.))
        .pl(px(14.))
        .child(title)
        .children(actions)
        .into_any_element()
}

impl Render for Sources {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let Rows {
            items,
            first_pinned,
            all_pinned,
            shown_pinned,
        } = self.items(cx);
        let (keys, items): (Vec<String>, Vec<Item>) = items.into_iter().unzip();
        self.splice(keys.clone());
        let keys = Rc::new(keys);
        let items = Rc::new(items);
        let rcx = Rc::new(RowContext {
            this: cx.entity().downgrade(),
            // While a menu is open, a tooltip that was on its way would land over it.
            tips: self.menu.is_none(),
            all_pinned: Rc::new(all_pinned),
            shown_pinned: Rc::new(shown_pinned),
            sort_button: self.sort_button.clone(),
        });
        let dragging = self
            .press
            .as_ref()
            .is_some_and(|press| press.index.is_some());

        let rows = {
            let (items, rcx, keys) = (items.clone(), rcx.clone(), keys.clone());
            list(self.list.clone(), move |index, _, cx| {
                let t = cx.tokens().clone();
                match items.get(index) {
                    Some(Item::Row(row)) => render_row(&keys[index], row, &rcx, &t),
                    Some(Item::Section(section)) => render_section(&keys[index], section, &rcx, &t),
                    // `px-3.5 py-1 font-mono text-[11px] text-faint`
                    Some(Item::NoHost(text)) => div()
                        .px(px(14.))
                        .py(px(4.))
                        .font_family(assets::MONO)
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child(text.clone())
                        .into_any_element(),
                    None => div().into_any_element(),
                }
            })
            .size_full()
            .py(px(LIST_PADDING))
        };

        let query_set = !self.query.is_empty();
        div()
            .id("sources")
            .debug_selector(|| "sources".into())
            .role(Role::Navigation)
            .aria_label("Sources")
            .flex()
            .flex_col()
            .size_full()
            .bg(t.sidebar)
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<PinDrag>, _, cx| {
                    this.drag_to(event.event.position.y, first_pinned, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseUpEvent, _, cx| {
                    this.release(event.position, first_pinned, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseUpEvent, _, cx| {
                    this.release(event.position, first_pinned, cx)
                }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(rows)
                    .child(Scrollbar::vertical(&self.list)),
            )
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(t.line)
                    .p(px(8.))
                    // Escape empties the field first; an empty field lets it through.
                    .on_action(
                        cx.listener(move |this, _: &crate::actions::Back, window, cx| {
                            if query_set {
                                this.filter
                                    .update(cx, |state, cx| state.set_value("", window, cx));
                                this.query.clear();
                                cx.notify();
                            } else {
                                cx.propagate();
                            }
                        }),
                    )
                    .child(gpui::Styled::h(
                        text_input(&self.filter, true, false, cx).aria_label("Filter hosts"),
                        px(26.),
                    )),
            )
            // The pointer is a closed hand for the whole drag, wherever it goes.
            .when(dragging, |this| {
                this.child(
                    canvas(
                        |_, _, _| {},
                        |_, _, window, _| window.set_window_cursor_style(CursorStyle::ClosedHand),
                    )
                    .absolute()
                    .size_0(),
                )
            })
            .children(self.menu.as_ref().map(|(menu, _)| menu.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_core::flow::{FlowEvent, FlowSource, FlowState, FlowSummary};

    fn flow(id: u64, client: &str, host: &str) -> FlowSummary {
        FlowSummary {
            id,
            method: "GET".into(),
            url: format!("http://{host}/"),
            scheme: "http".into(),
            host: host.into(),
            path: "/".into(),
            client: client.into(),
            client_addr: "127.0.0.1:1".into(),
            status: Some(200),
            state: FlowState::Completed,
            started_at: 0,
            duration_ms: None,
            request_size: 0,
            response_size: None,
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: vec![],
            rule_ids: vec![],
            is_websocket: false,
            error: None,
        }
    }

    #[test]
    fn the_tree_counts_flows_by_client_and_host_sorted_by_name() {
        let mut flows = Flows::default();
        flows.apply(vec![FlowEvent::Upsert {
            flows: vec![
                flow(1, "curl", "b.test"),
                flow(2, "curl", "a.test"),
                flow(3, "Safari", "b.test"),
                flow(4, "192.168.1.20", "B.test"),
                flow(5, "curl", "b.test"),
            ],
        }]);
        let tree = sources_tree(&flows);
        assert_eq!(tree.total, 5);
        let hosts: Vec<(&str, usize)> = tree
            .hosts
            .iter()
            .map(|h| (h.host.as_str(), h.count))
            .collect();
        assert_eq!(hosts, [("a.test", 1), ("b.test", 3), ("B.test", 1)]);
        let clients: Vec<(&str, usize)> = tree
            .clients
            .iter()
            .map(|c| (c.client.as_str(), c.count))
            .collect();
        assert_eq!(clients, [("192.168.1.20", 1), ("curl", 3), ("Safari", 1)]);
        let curl: Vec<(&str, usize)> = tree.clients[1]
            .hosts
            .iter()
            .map(|h| (h.host.as_str(), h.count))
            .collect();
        assert_eq!(curl, [("a.test", 1), ("b.test", 2)]);
    }

    #[test]
    fn devices_are_addresses_and_apps_are_names() {
        assert!(is_device("192.168.1.20"));
        assert!(is_device("fe80::1"));
        assert!(!is_device("curl"));
        assert!(!is_device("1.2.3"));
        assert!(!is_device("1234.1.1.1"));
        assert!(!is_device("Google Chrome"));
    }

    #[test]
    fn a_skip_names_the_host_without_its_port() {
        assert_eq!(without_port("api.test:8443"), "api.test");
        assert_eq!(without_port("api.test"), "api.test");
        assert_eq!(without_port("api.test:"), "api.test:");
        assert_eq!(without_port("api.test:x1"), "api.test:x1");
    }
}
