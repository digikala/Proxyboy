//! What the sources column keeps, from `crates/proxyboy-app/src/views/sources.rs`
//! (Sources.tsx with `useSourcesTree` of derived.ts): the client and host trees built
//! from every captured flow, the rows the column shows (All flows, Trace, the pinned
//! hosts, the apps on this machine, the devices and the hosts), what is folded, the
//! hosts filter, and the press of a pinned host being dragged to another place.
//!
//! The app's rows are buttons the Tab key walks one by one; the terminal has one stop
//! for the list and a cursor in it (`cursor`), plus the filter field as a second stop.
//! On the Pinned caption the cursor also reaches its `all` and sort buttons (`Part`).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use proxyboy_logic::filters::{Scope, EMPTY_SCOPE};
use proxyboy_logic::pins::{locale_compare, move_pinned, order_pinned, PinnedSort};
use proxyboy_logic::platform::THIS_MACHINE;

use super::devices::Devices;
use super::flows::Flows;
use super::ui::{Ui, View};
use crate::widgets::field::{field, Field};

pub const PINNED_SORT_LABELS: [(PinnedSort, &str); 4] = [
    (PinnedSort::Name, "Sort by name"),
    (PinnedSort::Requests, "Most flows first"),
    (PinnedSort::Recent, "Recently pinned first"),
    (PinnedSort::Manual, "Manual order"),
];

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
pub fn is_device(client: &str) -> bool {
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
pub fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

// ---- the rows ----

/// What a row's click opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opens {
    Scope(Scope),
    Trace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowItem {
    pub label: String,
    /// Shown after the label in a quieter colour, such as the name of a paired device.
    pub detail: Option<String>,
    pub count: Option<usize>,
    pub active: bool,
    pub opens: Opens,
    /// A host listed under the app or device that called it: the key of that row.
    pub parent: Option<String>,
    /// Set on a row that has hosts under it: whether they are shown, and the key that
    /// folds them.
    pub expanded: Option<(bool, String)>,
    /// The host whose menu a right-click opens.
    pub menu_host: Option<String>,
    /// A pinned host that can be dragged to another place.
    pub drag_host: Option<String>,
    /// Being dragged: drawn where it would land, quieter.
    pub dragging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinnedActions {
    pub all_active: bool,
    pub sort: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionItem {
    pub key: &'static str,
    pub title: String,
    pub open: bool,
    pub pinned: Option<PinnedActions>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Row(RowItem),
    Section(SectionItem),
    NoHost(String),
}

impl Item {
    /// Rows and section captions take the cursor; the "no host" line does not.
    pub fn selectable(&self) -> bool {
        !matches!(self, Item::NoHost(_))
    }
}

/// What the column shows: its items by key, the index of the first pinned host among
/// them, every pinned host in order and those on screen.
#[derive(Clone, Debug, Default)]
pub struct Rows {
    pub items: Vec<(String, Item)>,
    pub first_pinned: Option<usize>,
    pub all_pinned: Vec<String>,
    pub shown_pinned: Vec<String>,
}

impl Rows {
    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.items.iter().position(|(k, _)| k == key)
    }
}

/// Which button of a row the cursor is on: the row itself, or on the Pinned caption its
/// `all` and sort buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Main,
    All,
    Sort,
}

/// What a rectangle of the column stands for, for a click: a row (by its index among
/// the rows drawn), the chevron that folds an app's or a device's hosts, the Pinned
/// caption's `all` and sort buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceHit {
    Row(u16),
    Toggle(u16),
    All,
    Sort,
}

/// What an item of the column's menus does, once the menu has closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourcesCommand {
    TogglePin(String),
    CopyHost(String),
    Skip(String),
    ClearHost(String),
    Sort(PinnedSort),
}

/// A pinned host being pressed: it becomes a drag once the pointer has moved to another
/// row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub host: String,
    /// The terminal row it was pressed on.
    pub row: u16,
    /// The place among the shown hosts it would land in; none until it is a drag.
    pub index: Option<usize>,
    /// What the press saw: every pinned host in order, and those on screen.
    pub all: Vec<String>,
    pub shown: Vec<String>,
}

pub struct SourcesState {
    tree: Rc<SourcesTree>,
    tree_version: Option<u64>,
    /// Sections that are folded away, and the apps and devices whose hosts are shown.
    pub folded: HashSet<String>,
    /// "Filter hosts".
    pub filter: Field,
    /// The item the cursor is on, by key, and which of its buttons.
    pub cursor: Option<(String, Part)>,
    /// The first item on screen.
    pub offset: usize,
    /// How many items the list showed at the last draw.
    pub height: usize,
    /// The keys of the items drawn, top to bottom, for `SourceHit::Row`.
    pub drawn: Vec<String>,
    pub press: Option<Press>,
    /// Whether the column is on screen. React mounts it with capture and the sources
    /// toggle; a remount starts with nothing folded, no filter and the list at its top.
    pub mounted: bool,
    /// Hosts skipped from the menu whose save has not answered yet: the message follows
    /// the save, whatever it answered.
    pub skipping: Vec<String>,
}

impl Default for SourcesState {
    fn default() -> Self {
        Self {
            tree: Rc::default(),
            tree_version: None,
            folded: HashSet::new(),
            filter: field("").placeholder("Filter hosts"),
            cursor: None,
            offset: 0,
            height: 0,
            drawn: Vec::new(),
            press: None,
            mounted: true,
            skipping: Vec::new(),
        }
    }
}

impl SourcesState {
    pub fn query(&self) -> &str {
        self.filter.text()
    }

    /// True when it changed.
    pub fn set_mounted(&mut self, mounted: bool) -> bool {
        if mounted == self.mounted {
            return false;
        }
        self.mounted = mounted;
        if !mounted {
            self.folded.clear();
            self.filter.set_text("");
            self.press = None;
            self.offset = 0;
            self.cursor = None;
            self.drawn.clear();
        }
        true
    }

    pub fn toggle(&mut self, key: &str) {
        if !self.folded.remove(key) {
            self.folded.insert(key.to_string());
        }
    }

    pub fn section_open(&self, key: &str) -> bool {
        !self.folded.contains(key)
    }

    /// The other way round for apps and devices: their hosts stay folded until asked for.
    pub fn client_open(&self, client: &str) -> bool {
        self.folded.contains(&format!("client:{client}"))
    }

    /// The rows of the column (`useSourcesTree` and the JSX of Sources.tsx).
    pub fn rows(&mut self, flows: &Flows, ui: &Ui, devices: &Devices) -> Rows {
        if self.tree_version != Some(flows.version) {
            self.tree_version = Some(flows.version);
            self.tree = Rc::new(sources_tree(flows));
        }
        let line_count = flows.trace_lines.len();
        let tree = self.tree.clone();
        // A paired device's flows are grouped under its address; its name says whose it is.
        let device_names: HashMap<String, String> = devices
            .list
            .iter()
            .flat_map(|list| &list.devices)
            .filter(|device| !device.name.is_empty())
            .map(|device| (device.ip.to_string(), device.name.clone()))
            .collect();

        let query = self.query().trim().to_string();
        let needle = query.to_lowercase();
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

        // While a drag would move the host, the rows show where it would land.
        let drag = self
            .press
            .as_ref()
            .and_then(|press| press.index.map(|index| (press.host.clone(), index)));
        let pinned_rows: Vec<HostNode> = match &drag {
            Some((host, index)) => move_pinned(&shown_hosts, &shown_hosts, host, *index)
                .map(|order| {
                    order
                        .iter()
                        .filter_map(|h| shown_pinned.iter().find(|n| &n.host == h).cloned())
                        .collect()
                })
                .unwrap_or_else(|| shown_pinned.clone()),
            None => shown_pinned.clone(),
        };

        let row = |label: &str, count: Option<usize>, active: bool, opens: Opens| RowItem {
            label: label.to_string(),
            detail: None,
            count,
            active,
            opens,
            parent: None,
            expanded: None,
            menu_host: None,
            drag_host: None,
            dragging: false,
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

        let mut first_pinned = None;
        if !pinned.is_empty() {
            let every_pinned = Scope {
                client: None,
                host: None,
                pinned_only: true,
            };
            let open = self.section_open("pinned");
            let sort = pinned.len() > 1;
            items.push((
                "section:pinned".into(),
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
                first_pinned = Some(items.len());
                for h in &pinned_rows {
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
                let key = format!("client:{}", c.client);
                items.push((
                    key.clone(),
                    Item::Row(RowItem {
                        detail: device_names.get(&c.client).cloned(),
                        expanded: Some((open, key.clone())),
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
                                parent: Some(key.clone()),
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
                    title,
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
                // The app's curly quotes are outside the glyphs of D7.
                items.push((
                    "no-host".into(),
                    Item::NoHost(format!("no host contains \"{query}\"")),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use proxyboy_core::flow::FlowEvent;

    fn from(id: u64, client: &str, host: &str) -> proxyboy_core::flow::FlowSummary {
        let mut f = flow(id, host, "http", Some(200));
        f.client = client.into();
        f
    }

    #[test]
    fn the_tree_counts_flows_by_client_and_host_sorted_by_name() {
        let mut flows = Flows::default();
        let _ = flows.apply(vec![FlowEvent::Upsert {
            flows: vec![
                from(1, "curl", "b.test"),
                from(2, "curl", "a.test"),
                from(3, "Safari", "b.test"),
                from(4, "192.168.1.20", "B.test"),
                from(5, "curl", "b.test"),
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

    #[test]
    fn a_remount_forgets_folds_the_filter_and_the_place() {
        let mut state = SourcesState::default();
        state.toggle("hosts");
        state.filter.set_text("api");
        state.offset = 4;
        assert!(state.set_mounted(false));
        assert!(state.folded.is_empty() && state.query().is_empty() && state.offset == 0);
        assert!(!state.set_mounted(false));
        assert!(state.set_mounted(true));
    }
}
