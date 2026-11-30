//! The state the screen is drawn from, ported from `crates/reroute-app/src/model/`
//! (ARCHITECTURE.md D4). The app's entities (`AppModel`, `Flows`, `Ui`, `Devices`,
//! `UpdateModel`) are plain structs owned by one `Model`, with the focus, the loop's
//! flags and the clock beside them.
//!
//! The dirty convention: there is one `dirty` flag, on `Model`. Every sub-model method
//! that called `cx.notify()` in the app returns `bool` instead ("the screen changed"),
//! marked `#[must_use]`, and the caller ORs it in: `self.dirty |= self.ui.set_follow(on)`.
//! Nothing below `Model` holds a flag of its own. A method that needs the clock takes
//! `now: u64`, the tick count; a method that needs the host pushes a `HostRequest`.

// WP5 onwards draw from and act on what `update` does not touch yet.
#![allow(dead_code)]

pub mod app;
pub mod command;
pub mod compare;
pub mod connect;
pub mod derived;
pub mod devices;
pub mod flows;
pub mod frame;
pub mod inspector;
pub mod rules;
pub mod sources;
pub mod store;
pub mod table;
pub mod trace;
pub mod ui;
pub mod update;

use crossterm::event::Event;
use reroute_logic::theme::{ThemeBase, ThemeChoice, ThemeId};

use crate::actions::Action;

use crate::msg::{HostRequest, HostResult, Msg};
use crate::prefs::Prefs;
use app::AppModel;
use compare::{Compare, DiffStop};
use derived::{DeepSearch, VisibleFlows};
use devices::Devices;
use flows::Flows;
use frame::FrameState;
use table::TableState;
use ui::{ConnectPart, Ui, View};
use update::UpdateModel;

/// The loop's tick, in milliseconds: the clock every timer of the model counts in.
pub const TICK_MS: u64 = 100;

/// The tabs across the top of the inspector (`TopTab` of `views/inspector/mod.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Summary,
    Request,
    Response,
    Cookies,
    Auth,
}

/// The parts of a screen that take the focus, from the focus handles of the app's
/// `screens/` and the stops of `views/tab_order.rs`: the rule screens (Mock, Redirect,
/// Script, Expose) are a list, an editor and a rail (Script has none); Trace is its
/// filters, list and detail; Diff is one column; Connect is its cards and the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenPart {
    RuleList,
    RuleEditor,
    RuleRail,
    TraceFilters,
    TraceList,
    TraceDetail,
    /// Diff's card: the list of differences, or the left text area while the text areas
    /// are shown.
    Diff,
    /// Diff's other controls (WP16).
    DiffStop(DiffStop),
    /// Connect's controls (WP18).
    ConnectStop(connect::ConnectStop),
    Connect(ConnectPart),
    /// A control of a rule screen beside its list, rail and tool panel (WP11).
    Rule(rules::RuleStop),
    /// The Store panel of Scripting: its list, or its editor while a value is edited.
    Store,
}

/// The tab stops of the top bar (`views/top_bar.rs`), in the order Tab reaches them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopStop {
    /// The sources toggle, on capture.
    Sources,
    /// The command field.
    Command,
    Pair,
    /// The listening chip's IP, then its port: each copies.
    Ip,
    Port,
    /// `+1`: every address of this machine.
    Networks,
    /// Pause or resume.
    Capturing,
    Clear,
    /// The `capture` link of every other view.
    Capture,
}

/// The tab stops of the status bar (`views/status_bar.rs`): the follow toggle, each key
/// hint (by its action) and the update notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusStop {
    Follow,
    Hint(Action),
    Update,
}

/// The two splitters of capture: the sources column's and the inspector's. Their lines
/// are tab stops in the app (`views/tab_order.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Sources,
    Inspector,
}

/// Where the keys go (ARCHITECTURE.md D5), in place of gpui's focus handles. Tab and
/// Shift+Tab walk the app's order (`views/tab_order.rs`): top bar, live rules, find row,
/// sources, flows, inspector, status bar; on a tool's view its parts stand between the
/// bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    TopBar(TopStop),
    Sources,
    /// The sources column's "Filter hosts" field.
    SourcesFilter,
    #[default]
    Flows,
    /// A column's header in the flow table, a button that sorts (WP22).
    FlowHeader(table::ColumnKey),
    /// The edge after a column's header, moved with the arrows (WP22).
    FlowEdge(table::ColumnKey),
    Inspector(InspectorTab),
    Splitter(Split),
    CommandBar,
    Find,
    /// The live rules strip between the top bar and the find row.
    LiveRules,
    StatusBar(StatusStop),
    Screen(ScreenPart),
    /// A context menu, the network list: drawn last, owning the keys.
    Popup,
}

/// The whole state the screen is drawn from.
pub struct Model {
    pub app: AppModel,
    pub flows: Flows,
    pub ui: Ui,
    pub devices: Devices,
    pub update: UpdateModel,
    /// Diff's sides and what its screen keeps (the app's `Compare` global and `DiffScreen`).
    pub compare: Compare,
    /// The inspector: the flow shown, its tabs, panes and find boxes (WP8).
    pub inspector: inspector::InspectorState,
    /// The command bar while it is open, and the commands waiting for the host (WP10).
    pub command: command::CommandState,
    /// The Connect screen while it is shown, and what was done to devices (WP18).
    pub connect: connect::ConnectState,
    /// `ui-prefs.json`, shared with the app.
    pub prefs: Prefs,
    /// What the user chose (`theme <name>`); `theme/` paints it.
    pub theme: ThemeChoice,
    /// `useVisibleFlows`: the flow table's memo.
    pub visible: VisibleFlows,
    /// `useDeepSearch`.
    pub deep: DeepSearch,
    /// The flow table's sort, layout, rows in order and scroll.
    pub table: TableState,
    /// The Trace screen's rows, scroll, controls and data tree (WP17).
    pub trace: trace::TraceState,
    /// The sources column's folds, filter, cursor and drag (WP7).
    pub sources: sources::SourcesState,
    /// The rule screen shown, its draft and its counts (WP11).
    pub rules: rules::RulesState,
    /// The Store panel of Scripting (0.1.1).
    pub store: store::StoreState,
    /// Host calls asked for while applying messages; the loop drains them after each
    /// `update` (`take_requests`).
    pub requests: Vec<HostRequest>,
    pub focus: Focus,
    /// What the frame keeps between draws: the hit map, the open menu, the splitters.
    pub frame: FrameState,
    /// Draw before the next wait.
    pub dirty: bool,
    pub quit: bool,
    /// Ticks since the start, 10 a second: the clock of every timer here.
    pub ticks: u64,
    /// The terminal's columns and rows, from the last resize.
    pub size: (u16, u16),
}

impl Default for Model {
    fn default() -> Self {
        Model::new(Prefs::unavailable())
    }
}

impl Model {
    pub fn new(prefs: Prefs) -> Self {
        let theme = prefs.theme_choice();
        let frame = FrameState::new(&prefs);
        let table = TableState::new(&prefs);
        Model {
            app: AppModel::default(),
            flows: Flows::default(),
            ui: Ui::new(&prefs),
            devices: Devices::default(),
            update: UpdateModel::default(),
            compare: Compare::default(),
            inspector: inspector::InspectorState::default(),
            command: command::CommandState::default(),
            connect: connect::ConnectState::default(),
            prefs,
            theme,
            visible: VisibleFlows::default(),
            deep: DeepSearch::default(),
            table,
            sources: sources::SourcesState::default(),
            rules: rules::RulesState::default(),
            store: store::StoreState::default(),
            trace: trace::TraceState::default(),
            requests: Vec::new(),
            focus: Focus::default(),
            frame,
            dirty: true,
            quit: false,
            ticks: 0,
            size: (0, 0),
        }
    }

    /// The entry point of the loop: applies one message. Synchronous, never awaits.
    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Term(Event::Resize(columns, rows)) => {
                self.size = (columns, rows);
                // A menu is closed by the window being resized (ContextMenu.tsx).
                self.frame.menu = None;
                if self.focus == Focus::Popup {
                    self.focus = Focus::default();
                }
                crate::views::tab_order::settle(self);
                self.dirty = true;
            }
            // Keys, the mouse, pastes and focus changes go to the frame, which hands them
            // on to the view that has the focus (`views::frame::handle`).
            Msg::Term(event) => crate::views::frame::handle(self, &event),
            Msg::Flows(batch) => self.dirty |= self.flows.apply(batch),
            Msg::Host(result) => self.apply_host(result),
            Msg::External(change) => self.dirty |= self.app.apply_change(change),
            Msg::Tick => {
                self.ticks += 1;
                // The spinner in the status bar turns on the tick; nothing else does.
                self.dirty |= self.ticks.is_multiple_of(5);
                self.dirty |= self.ui.expire_toast(self.ticks);
                self.update.tick(self.ticks, &mut self.requests);
            }
        }
        self.after_update();
    }

    /// What follows every message: the deep search's effect, and the search it has
    /// waited long enough to send.
    fn after_update(&mut self) {
        // The flow table's effects: follow new traffic, bring a focused flow into view.
        self.dirty |= self
            .table
            .refresh(&self.flows, &mut self.ui, &mut self.visible);
        self.dirty |= self.deep.refresh(&mut self.ui, &self.flows, self.ticks);
        // The trace's effects, while Trace is shown (WP17).
        self.dirty |= self.trace.refresh(&self.flows, &mut self.ui);
        // The inspector follows the focused flow and asks for its detail.
        self.dirty |= crate::views::inspector::refresh(self);
        // The rule screen follows the rules, its request and the flows (WP11).
        crate::screens::rules::refresh(self);
        // The Store panel asks for its list while it is on screen.
        crate::screens::script::store::refresh(self);
        crate::screens::connect::refresh(self);
        // Diff's typed text is compared once typing has paused.
        self.dirty |= self.compare.settle(self.ticks);
        if let Some((scope, query)) = self.deep.due(self.ticks) {
            self.requests.push(HostRequest::Search { query, scope });
        }
        // The command bar's suggestions follow the flows, once a second at most (WP10).
        if let Some(bar) = &mut self.command.bar {
            self.dirty |= bar.steady(&self.flows, self.ticks);
        }
    }

    /// The host calls asked for since the last call; the loop sends them.
    pub fn take_requests(&mut self) -> Vec<HostRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Where each answer of the host goes: what the app's model did in the continuation
    /// of its `cx.spawn`. Answers for the screens of later packages (flow detail, script
    /// logs, the redirect preview, mock files, CA and device results) are not kept yet:
    /// their screens take them (WP8, WP12–WP15, WP18).
    fn apply_host(&mut self, result: HostResult) {
        let now = self.ticks;
        // A command waiting for this answer goes on first (WP10).
        crate::commands::answered(self, &result);
        // So does the Connect screen (WP18).
        crate::screens::connect::answered(self, &result);
        // A rule screen's save goes on (WP11), then counts as any save of the rules.
        crate::screens::rules::answered(self, &result);
        // The Store panel's list and saves.
        crate::screens::script::store::answered(self, &result);
        let settings_saved = matches!(result, HostResult::SettingsSaved { .. });
        match result {
            HostResult::Loaded(Ok(loaded)) => {
                self.app.status = Some(loaded.status);
                self.app.rules = Some(loaded.rules);
                self.app.settings = Some(loaded.settings);
                self.dirty = true;
            }
            // App.tsx shows "Could not reach the proxy engine"; the frame does (WP5).
            HostResult::Loaded(Err(_)) => {}
            // As in app.ts, a failed refresh leaves the last status on screen.
            HostResult::Status(Ok(status)) | HostResult::SystemProxy(Ok(status)) => {
                self.app.status = Some(status);
                self.dirty = true;
            }
            HostResult::Status(Err(_)) => {}
            // The Connect screen shows why (WP18).
            HostResult::SystemProxy(Err(_)) => {}
            HostResult::Rules(Ok(rules)) => self.dirty |= self.app.set_rules(rules),
            HostResult::Rules(Err(_)) => {}
            HostResult::RulesSavedTagged(_, Ok(status)) => {
                self.app.status = Some(status);
                self.dirty = true;
            }
            // The optimistic rules are wrong now: read back what the host has.
            HostResult::RulesSavedTagged(_, Err(error)) => {
                self.toast(format!("Could not save rules: {error}"));
                self.requests.push(HostRequest::GetRules);
            }
            HostResult::SettingsSaved {
                settings,
                result: Ok(status),
            } => {
                self.app.settings = Some(settings);
                self.app.status = Some(status);
                self.dirty = true;
            }
            HostResult::SettingsSaved {
                result: Err(error), ..
            } => self.toast(format!("Could not save settings: {error}")),
            HostResult::Search {
                query,
                scope,
                result,
            } => {
                self.dirty |= self.deep.answer(&(scope, query), result, &mut self.ui, now);
            }
            HostResult::Devices(list) | HostResult::DeviceRemoved(Ok(list)) => {
                self.dirty |= self.devices.set_list(list);
            }
            HostResult::DeviceRemoved(Err(error)) => {
                self.toast(format!("Could not remove the device: {error}"))
            }
            HostResult::UpdateLoaded {
                prefs: Ok(prefs),
                current_version,
            } => {
                self.dirty |= self.update.loaded(prefs, current_version);
                // App.tsx: once loaded, the automatic checks start.
                self.update.start_automatic_checks(now);
                self.dirty |= self
                    .update
                    .after_load(Ok(()), &mut self.ui, now, &mut self.requests);
            }
            // Updates are a side matter: trouble here is logged (WP2), never shown,
            // except to the `update` command that waited.
            HostResult::UpdateLoaded {
                prefs: Err(error), ..
            } => {
                self.dirty |=
                    self.update
                        .after_load(Err(error), &mut self.ui, now, &mut self.requests);
            }
            HostResult::UpdatePrefsSaved(Ok(saved)) => {
                let before = self.update.prefs.clone();
                self.dirty |= self
                    .update
                    .prefs_saved(before.as_ref(), saved, &mut self.requests);
            }
            // The settings screen (WP18) shows why the address is not usable.
            HostResult::UpdatePrefsSaved(Err(_)) => {}
            HostResult::UpdateCheck {
                endpoint,
                automatic,
                result,
            } => {
                if let Ok(check) = &result {
                    self.dirty |= self.update.take_check(check.clone(), endpoint);
                }
                if !automatic {
                    self.dirty |= self.update.manual_check_answered(result, &mut self.ui, now);
                }
            }
            HostResult::UpdateDownloaded(result) => self.dirty |= self.update.downloaded(result),
            HostResult::McpStatus(Ok(status)) | HostResult::McpPrefsSaved(Ok(status)) => {
                self.app.mcp = Some(status);
                self.dirty = true;
            }
            HostResult::McpStatus(Err(_)) => {}
            // The agents card (WP18) shows the message.
            HostResult::McpPrefsSaved(Err(_)) => {}
            // Diff takes the flows and files it asked for; the inspector (WP8) and the
            // mock editor (WP12) will take theirs.
            HostResult::FlowDetail { id, detail } => {
                // The flow table's menu waits for some (Copy as cURL, the mock).
                crate::views::flow_table::detail_arrived(self, id, detail.as_deref());
                self.diff_flow_answer(id, detail.as_deref());
                crate::views::inspector::detail_arrived(self, id, detail);
            }
            HostResult::TextFile { path, result } => self.diff_file_answer(&path, result),
            HostResult::MockFileWritten(_)
            | HostResult::MockFileWrittenTagged(..)
            | HostResult::RedirectPreview(_)
            | HostResult::ScriptLogs(_)
            | HostResult::CaInfo(_)
            | HostResult::CaRevealed(_)
            | HostResult::AndroidDevices(_)
            | HostResult::AndroidCaInstalled { .. }
            | HostResult::AndroidProxySet { .. }
            | HostResult::CliInstalled(_)
            | HostResult::IosSimulators(_)
            | HostResult::IosCaInstalled(_)
            | HostResult::KvEntries { .. }
            | HostResult::KvSaved { .. }
            | HostResult::KvCleared(_)
            | HostResult::KvChanged
            | HostResult::UpdateRevealed(Ok(())) => {}
            // The update dialog's reveal: trouble is told in a toast, as the app does.
            HostResult::UpdateRevealed(Err(error)) => self.toast(error),
        }
        if settings_saved {
            crate::views::sources::settings_saved(self);
        }
    }

    /// `useUi.showToast`, on the model's clock.
    pub fn toast(&mut self, message: impl Into<String>) {
        self.dirty |= self.ui.show_toast(message, self.ticks);
    }

    /// ui.ts `setTheme`: remembers the choice; `theme/` paints what `theme` says.
    pub fn set_theme(&mut self, choice: ThemeChoice) {
        self.theme = choice;
        self.prefs.save_theme_choice(choice);
        self.dirty = true;
    }

    /// ui.ts `toggleTheme`: plain dark or light, the other base from what is painted.
    /// `painted` is the base of the theme on screen, which for `system` only `theme/`
    /// knows.
    pub fn toggle_theme(&mut self, painted: ThemeBase) {
        self.set_theme(ThemeChoice::Theme(match painted {
            ThemeBase::Dark => ThemeId::Light,
            ThemeBase::Light => ThemeId::Dark,
        }));
    }

    /// `UiEvent::FocusFilterText`: the find row's field on capture, the filter field on
    /// Trace.
    pub fn focus_filter_text(&mut self) {
        self.focus = match self.ui.view {
            View::Trace => Focus::Screen(ScreenPart::TraceFilters),
            _ => Focus::Find,
        };
        self.frame.find.stop = crate::views::find_row::FindStop::Text;
        self.trace.filter_stop = trace::FilterStop::Text;
        self.dirty = true;
    }

    /// The `update` command.
    pub fn check_for_update(&mut self) {
        self.dirty |= self
            .update
            .check_for_update(&mut self.ui, self.ticks, &mut self.requests);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use crate::model::ui::TOAST_TICKS;
    use crossterm::event::{
        KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
    };
    use reroute_core::engine::EngineStatus;
    use reroute_core::flow::FlowEvent;
    use reroute_core::Rules;
    use reroute_host::mcp::Change;
    use reroute_host::ProxyStatus;
    use reroute_logic::filters::TextField;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Msg {
        Msg::Term(Event::Key(KeyEvent::new(code, modifiers)))
    }

    fn drawn(model: &mut Model) -> bool {
        std::mem::take(&mut model.dirty)
    }

    fn status(capturing: bool) -> ProxyStatus {
        ProxyStatus {
            engine: EngineStatus {
                running: true,
                capturing,
                port: 9090,
                addresses: vec![],
                networks: vec![],
                error: None,
                exposed_listeners: vec![],
            },
            system_proxy_enabled: false,
        }
    }

    #[test]
    fn ctrl_q_and_ctrl_c_quit() {
        let mut model = Model::default();
        model.update(key(KeyCode::Char('x'), KeyModifiers::NONE));
        model.update(key(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(!model.quit);
        model.update(key(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(model.quit);
        let mut model = Model::default();
        model.update(key(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(model.quit);
    }

    #[test]
    fn a_key_release_the_mouse_and_a_focus_change_are_ignored() {
        let mut model = Model::default();
        let _ = drawn(&mut model);
        model.update(Msg::Term(Event::Key(KeyEvent {
            code: KeyCode::Char('q'),
            modifiers: KeyModifiers::CONTROL,
            kind: KeyEventKind::Release,
            state: KeyEventState::NONE,
        })));
        assert!(!model.quit && !drawn(&mut model));
        model.update(Msg::Term(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 1,
            row: 1,
            modifiers: KeyModifiers::NONE,
        })));
        model.update(Msg::Term(Event::FocusGained));
        model.update(Msg::Term(Event::Paste("x".into())));
        assert!(!drawn(&mut model));
    }

    #[test]
    fn a_resize_keeps_the_size_and_draws() {
        let mut model = Model::default();
        let _ = drawn(&mut model);
        model.update(Msg::Term(Event::Resize(120, 40)));
        assert_eq!(model.size, (120, 40));
        assert!(drawn(&mut model));
    }

    #[test]
    fn the_tick_counts_and_turns_the_spinner() {
        let mut model = Model::default();
        let _ = drawn(&mut model);
        for _ in 0..4 {
            model.update(Msg::Tick);
        }
        assert_eq!(model.ticks, 4);
        assert!(!drawn(&mut model));
        model.update(Msg::Tick);
        assert!(drawn(&mut model));
    }

    #[test]
    fn the_toast_goes_away_on_the_tick() {
        let mut model = Model::default();
        let _ = drawn(&mut model);
        model.toast("saved");
        assert!(drawn(&mut model));
        for _ in 0..TOAST_TICKS - 1 {
            model.update(Msg::Tick);
        }
        assert!(model.ui.toast.is_some());
        model.update(Msg::Tick);
        assert!(model.ui.toast.is_none());
        assert!(drawn(&mut model));
    }

    #[test]
    fn flow_batches_and_external_changes_land_in_the_model() {
        let mut model = Model::default();
        let _ = drawn(&mut model);
        model.update(Msg::Flows(vec![FlowEvent::Upsert {
            flows: vec![flow(1, "a.test", "http", Some(200))],
        }]));
        assert_eq!(model.flows.order, [1]);
        assert!(drawn(&mut model));
        model.update(Msg::Flows(vec![]));
        assert!(!drawn(&mut model));

        // Capture changed by an agent before the status is known: nothing to show.
        model.update(Msg::External(Change::Capturing(false)));
        assert!(!drawn(&mut model));
        model.update(Msg::External(Change::Rules {
            rules: Rules::default(),
            status: status(true),
        }));
        assert!(drawn(&mut model));
        assert!(model.app.rules.is_some());
        model.update(Msg::External(Change::Capturing(false)));
        assert!(drawn(&mut model));
        assert!(!model.app.status.as_ref().unwrap().engine.capturing);
    }

    #[test]
    fn host_answers_land_where_the_apps_model_kept_them() {
        let mut model = Model::default();
        let _ = drawn(&mut model);
        model.update(Msg::Host(HostResult::Status(Err("gone".into()))));
        assert!(model.app.status.is_none() && !drawn(&mut model));
        model.update(Msg::Host(HostResult::Status(Ok(status(true)))));
        assert!(model.app.status.is_some() && drawn(&mut model));

        model.update(Msg::Host(HostResult::RulesSavedTagged(
            0,
            Err("disk full".into()),
        )));
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Could not save rules: disk full")
        );
        assert!(matches!(
            model.take_requests().as_slice(),
            [HostRequest::GetRules]
        ));
        assert!(model.take_requests().is_empty());
        model.update(Msg::Host(HostResult::Rules(Ok(Rules::default()))));
        assert!(model.app.rules.is_some());

        model.update(Msg::Host(HostResult::SettingsSaved {
            settings: reroute_core::Settings::default(),
            result: Err("no".into()),
        }));
        assert!(model.app.settings.is_none());
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Could not save settings: no")
        );
        model.update(Msg::Host(HostResult::SettingsSaved {
            settings: reroute_core::Settings::default(),
            result: Ok(status(false)),
        }));
        assert!(model.app.settings.is_some());

        model.update(Msg::Host(HostResult::Devices(Default::default())));
        assert!(model.devices.list.is_some());
    }

    #[test]
    fn the_deep_search_is_asked_for_on_the_tick_and_answered_from_the_host() {
        let mut model = Model::default();
        let _ = drawn(&mut model);
        model.update(Msg::Flows(vec![FlowEvent::Upsert {
            flows: vec![flow(1, "a.test", "http", Some(200))],
        }]));
        model.dirty |= model.ui.set_find_open(true);
        model.dirty |= model.ui.set_text_filter(|text| {
            text.field = TextField::Any;
            text.text = "token".into();
        });
        // The effect runs with the next message, whatever it is.
        model.update(Msg::Tick);
        assert!(model.ui.deep_searching);
        assert!(model.take_requests().is_empty());
        for _ in 0..3 {
            model.update(Msg::Tick);
        }
        let asked = model.take_requests();
        assert!(matches!(
            asked.as_slice(),
            [HostRequest::Search { query, scope: reroute_core::flow::SearchScope::Any }] if query == "token"
        ));
        model.update(Msg::Host(HostResult::Search {
            query: "token".into(),
            scope: reroute_core::flow::SearchScope::Any,
            result: Ok(vec![1]),
        }));
        assert!(!model.ui.deep_searching);
        assert_eq!(model.ui.deep_matches.as_ref().map(|m| m.len()), Some(1));
        assert!(drawn(&mut model));
    }

    #[test]
    fn the_theme_choice_is_kept_and_toggled() {
        let mut model = Model::default();
        assert_eq!(model.theme, ThemeChoice::System);
        model.set_theme(ThemeChoice::Theme(ThemeId::Tide));
        assert_eq!(model.theme, ThemeChoice::Theme(ThemeId::Tide));
        model.toggle_theme(ThemeBase::Dark);
        assert_eq!(model.theme, ThemeChoice::Theme(ThemeId::Light));
        model.toggle_theme(ThemeBase::Light);
        assert_eq!(model.theme, ThemeChoice::Theme(ThemeId::Dark));
    }

    #[test]
    fn the_filter_field_is_the_find_row_or_the_trace_filters() {
        let mut model = Model::default();
        model.focus_filter_text();
        assert_eq!(model.focus, Focus::Find);
        model.dirty |= model.ui.set_view(View::Trace);
        model.focus_filter_text();
        assert_eq!(model.focus, Focus::Screen(ScreenPart::TraceFilters));
    }
}
