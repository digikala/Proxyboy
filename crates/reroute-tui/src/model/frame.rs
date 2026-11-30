//! What the frame keeps between draws that the app kept in its views' fields
//! (`crates/reroute-app/src/views/frame.rs`, `top_bar.rs`, `context_menu.rs`): the
//! splitters' sizes, the open context menu, where the focus goes back to when the command
//! bar or a menu closes, and the hit map the mouse is looked up in (ARCHITECTURE.md D5).

use ratatui::layout::{Position, Rect};

use super::sources::{SourceHit, SourcesCommand};
use super::table::{ColumnKey, FlowCommand};
use super::{Focus, Split, StatusStop, TopStop};
use crate::prefs::Prefs;
use crate::widgets::splitter::{splitter, Direction, Fixed, Splitter};

/// What a rectangle of the last frame stands for, for a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Top(TopStop),
    Status(StatusStop),
    /// A region that takes the focus when clicked (sources, flows, inspector, a screen's
    /// part, the live rules, the find row).
    Region(Focus),
    /// The command bar's panel.
    CommandBar,
    /// A row of the command bar's list, by its place among the rows (WP10).
    CommandRow(usize),
    /// An item of the open menu, by its index in `Menu::items`, and the menu's surface.
    MenuItem(usize),
    Menu,
    /// The open dialog's surface.
    Dialog,
    /// The flow table's column header (sorts), the edge after it (resizes) and a row.
    FlowHeader(ColumnKey),
    FlowEdge(ColumnKey),
    FlowRow(u64),
    /// A row of the sources column and its buttons (WP7).
    Source(SourceHit),
    /// A control of the Connect screen (WP18).
    Connect(super::connect::ConnectStop),
    /// A rule screen's list, controls and rail (WP11).
    Rule(super::rules::RuleHit),
    /// The Store panel of Scripting.
    Store(super::store::StoreHit),
}

/// The rectangles of the last draw, in drawing order. A click goes to the last one that
/// holds it, which is the one drawn on top.
#[derive(Clone, Debug, Default)]
pub struct HitMap {
    regions: Vec<(Rect, Target)>,
}

impl HitMap {
    pub fn clear(&mut self) {
        self.regions.clear();
    }

    pub fn push(&mut self, area: Rect, target: Target) {
        if area.width > 0 && area.height > 0 {
            self.regions.push((area, target));
        }
    }

    pub fn at(&self, position: Position) -> Option<Target> {
        self.regions
            .iter()
            .rev()
            .find(|(area, _)| area.contains(position))
            .map(|(_, target)| *target)
    }

    pub fn rect(&self, target: Target) -> Option<Rect> {
        self.regions
            .iter()
            .find(|(_, t)| *t == target)
            .map(|(area, _)| *area)
    }
}

/// What choosing a menu item does. The networks list of `+1` copies an address; the flow
/// table and the sources add theirs (WP6, WP7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    Copy(String),
    /// An item of the app's menu bar, by its id (`reroute_logic::menu`).
    MenuBar(&'static str),
    /// An item of the flow table's row menu or column menu.
    Flow(FlowCommand),
    /// An item of the sources column's host menu or sort menu (WP7).
    Sources(SourcesCommand),
    /// An item of a trace row's menu (WP17).
    Trace(super::trace::TraceCommand),
}

/// `MenuEntry` of the app's `context_menu.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub label: String,
    pub command: MenuCommand,
    pub disabled: bool,
    pub danger: bool,
    /// Set on the choices of a group where one is in effect; the chosen one gets a tick.
    pub checked: Option<bool>,
    /// The key that does the same, shown at the right, written the Mac way.
    pub hint: Option<String>,
}

impl MenuEntry {
    pub fn new(label: impl Into<String>, command: MenuCommand) -> Self {
        Self {
            label: label.into(),
            command,
            disabled: false,
            danger: false,
            checked: None,
            hint: None,
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Item(MenuEntry),
    Separator,
}

/// Which menu is open, so its owner can refresh its items while it is (the `+1` list
/// follows a status refresh) and tell a second press on its button from a new menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOwner {
    Networks,
    /// A flow row's menu, and the column header's.
    FlowRow,
    FlowColumns,
    /// A host's menu in the sources column, and the pinned hosts' sort menu.
    SourcesHost,
    SourcesSort,
    /// A trace row's menu (WP17).
    TraceRow,
}

/// The one open context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub owner: MenuOwner,
    /// The cell its top-left corner goes at, before it is kept inside the frame.
    pub at: Position,
    pub items: Vec<MenuItem>,
    /// The item the arrows have reached (the terminal's stand-in for the pointer).
    pub selected: Option<usize>,
    /// Where the focus goes back to when it closes.
    pub return_focus: Focus,
}

impl Menu {
    pub fn enabled(&self, index: usize) -> bool {
        matches!(self.items.get(index), Some(MenuItem::Item(entry)) if !entry.disabled)
    }

    /// The next enabled item after (or before) the selected one, wrapping.
    pub fn step(&mut self, forward: bool) {
        let len = self.items.len();
        if len == 0 {
            return;
        }
        let mut at = self.selected.unwrap_or(if forward { len - 1 } else { 0 });
        for _ in 0..len {
            at = if forward {
                (at + 1) % len
            } else {
                (at + len - 1) % len
            };
            if self.enabled(at) {
                self.selected = Some(at);
                return;
            }
        }
    }

    pub fn first(&mut self) {
        self.selected = (0..self.items.len()).find(|at| self.enabled(*at));
    }

    pub fn last(&mut self) {
        self.selected = (0..self.items.len()).rev().find(|at| self.enabled(*at));
    }
}

/// The splitters of App.tsx in columns and rows: the app's 228, 416 and 380 px and their
/// bounds, scaled to what a terminal cell holds and to the breakpoints of D6.
pub fn sources_splitter(prefs: &Prefs) -> Splitter {
    splitter(Direction::Row, Fixed::First, 26, "sources")
        .min(18)
        .max(52)
        .min_other(50)
        .stored(prefs.splitter("sources"))
}

pub fn inspector_right_splitter(prefs: &Prefs) -> Splitter {
    splitter(Direction::Row, Fixed::Second, 46, "inspector-right")
        .min(30)
        .max(160)
        .min_other(40)
        .stored(prefs.splitter("inspector-right"))
}

pub fn inspector_bottom_splitter(prefs: &Prefs) -> Splitter {
    splitter(Direction::Column, Fixed::Second, 12, "inspector-bottom")
        .min(6)
        .max(120)
        .min_other(5)
        .stored(prefs.splitter("inspector-bottom"))
}

pub struct FrameState {
    pub hit: HitMap,
    pub menu: Option<Menu>,
    /// Where the focus was when the command bar opened; it goes back there on close,
    /// unless what the bar ran put it elsewhere (`Frame::sync_command_bar`).
    pub before_command: Option<Focus>,
    pub sources: Splitter,
    pub inspector_right: Splitter,
    pub inspector_bottom: Splitter,
    /// The find row's and the live rules' own state (`views/find_row.rs`, `views/live_rules.rs`).
    pub find: crate::views::find_row::FindState,
    pub live: crate::views::live_rules::LiveState,
    /// The file and folder picker, while it is open (WP12).
    pub picker: Option<crate::screens::mock::pick::Picking>,
}

impl FrameState {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            hit: HitMap::default(),
            menu: None,
            before_command: None,
            sources: sources_splitter(prefs),
            inspector_right: inspector_right_splitter(prefs),
            inspector_bottom: inspector_bottom_splitter(prefs),
            find: Default::default(),
            live: Default::default(),
            picker: None,
        }
    }

    pub fn splitter_mut(&mut self, split: Split, bottom: bool) -> &mut Splitter {
        match (split, bottom) {
            (Split::Sources, _) => &mut self.sources,
            (Split::Inspector, false) => &mut self.inspector_right,
            (Split::Inspector, true) => &mut self.inspector_bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(items: Vec<MenuItem>) -> Menu {
        Menu {
            owner: MenuOwner::Networks,
            at: Position::new(0, 0),
            items,
            selected: None,
            return_focus: Focus::Flows,
        }
    }

    fn item(label: &str) -> MenuItem {
        MenuItem::Item(MenuEntry::new(label, MenuCommand::Copy(label.into())))
    }

    #[test]
    fn the_arrows_skip_separators_and_disabled_items_and_wrap() {
        let mut m = menu(vec![
            item("a"),
            MenuItem::Separator,
            MenuItem::Item(MenuEntry::new("b", MenuCommand::Copy("b".into())).disabled(true)),
            item("c"),
        ]);
        m.step(true);
        assert_eq!(m.selected, Some(0));
        m.step(true);
        assert_eq!(m.selected, Some(3));
        m.step(true);
        assert_eq!(m.selected, Some(0));
        m.step(false);
        assert_eq!(m.selected, Some(3));
        m.first();
        assert_eq!(m.selected, Some(0));
        m.last();
        assert_eq!(m.selected, Some(3));
    }

    #[test]
    fn the_last_drawn_region_takes_the_click() {
        let mut hit = HitMap::default();
        hit.push(Rect::new(0, 0, 10, 10), Target::Region(Focus::Flows));
        hit.push(Rect::new(2, 2, 3, 1), Target::Menu);
        hit.push(Rect::new(0, 0, 0, 5), Target::Dialog);
        assert_eq!(hit.at(Position::new(3, 2)), Some(Target::Menu));
        assert_eq!(
            hit.at(Position::new(8, 8)),
            Some(Target::Region(Focus::Flows))
        );
        assert_eq!(hit.at(Position::new(20, 2)), None);
        assert_eq!(hit.rect(Target::Menu), Some(Rect::new(2, 2, 3, 1)));
    }
}
