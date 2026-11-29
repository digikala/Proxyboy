//! The state the screen is drawn from, ported from `crates/proxyboy-app/src/model/`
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
pub mod derived;
pub mod devices;
pub mod flows;
pub mod ui;
pub mod update;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use proxyboy_logic::theme::{ThemeBase, ThemeChoice, ThemeId};

use crate::msg::{HostRequest, HostResult, Msg};
use crate::prefs::Prefs;
use app::AppModel;
use derived::{DeepSearch, VisibleFlows};
use devices::Devices;
use flows::Flows;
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
    Diff,
    Connect(ConnectPart),
}

/// Where the keys go (ARCHITECTURE.md D5), in place of gpui's focus handles. Tab and
/// Shift+Tab walk the app's order: top bar, live rules, find row, sources, flows,
/// inspector, status bar; on a tool's view its parts stand between the bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    Sources,
    #[default]
    Flows,
    Inspector(InspectorTab),
    CommandBar,
    Find,
    /// The live rules strip between the top bar and the find row.
    LiveRules,
    /// The status bar's buttons (follow, the update notice).
    StatusBar,
    Screen(ScreenPart),
    /// A context menu, the network list, a dialog: drawn last, owning the keys.
    Popup,
}

/// The whole state the screen is drawn from.
pub struct Model {
    pub app: AppModel,
    pub flows: Flows,
    pub ui: Ui,
    pub devices: Devices,
    pub update: UpdateModel,
    /// `ui-prefs.json`, shared with the app.
    pub prefs: Prefs,
    /// What the user chose (`theme <name>`); `theme/` paints it.
    pub theme: ThemeChoice,
    /// `useVisibleFlows`: the flow table's memo.
    pub visible: VisibleFlows,
    /// `useDeepSearch`.
    pub deep: DeepSearch,
    /// Host calls asked for while applying messages; the loop drains them after each
    /// `update` (`take_requests`).
    pub requests: Vec<HostRequest>,
    pub focus: Focus,
    /// Draw before the next wait.
    pub dirty: bool,
    pub quit: bool,
    /// Ticks since the start, 10 a second: the clock of every timer here.
    pub ticks: u64,
    /// The terminal's columns and rows, from the last resize.
    pub size: (u16, u16),
    /// The spike's status bar shows the last key; WP5 drops it.
    pub last_key: Option<String>,
}

impl Default for Model {
    fn default() -> Self {
        Model::new(Prefs::unavailable())
    }
}

impl Model {
    pub fn new(prefs: Prefs) -> Self {
        let theme = prefs.theme_choice();
        Model {
            app: AppModel::default(),
            flows: Flows::default(),
            ui: Ui::new(&prefs),
            devices: Devices::default(),
            update: UpdateModel::default(),
            prefs,
            theme,
            visible: VisibleFlows::default(),
            deep: DeepSearch::default(),
            requests: Vec::new(),
            focus: Focus::default(),
            dirty: true,
            quit: false,
            ticks: 0,
            size: (0, 0),
            last_key: None,
        }
    }

    /// The entry point of the loop: applies one message. Synchronous, never awaits.
    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Term(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                self.last_key = Some(describe(key));
                if is_quit(key) {
                    self.quit = true;
                }
                self.dirty = true;
            }
            Msg::Term(Event::Resize(columns, rows)) => {
                self.size = (columns, rows);
                self.dirty = true;
            }
            // Key releases, the mouse, pastes and focus changes: WP5 onwards.
            Msg::Term(_) => {}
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
        self.dirty |= self.deep.refresh(&mut self.ui, &self.flows, self.ticks);
        if let Some((scope, query)) = self.deep.due(self.ticks) {
            self.requests.push(HostRequest::Search { query, scope });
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
            HostResult::SystemProxy(Err(error)) => self.toast(error),
            HostResult::Rules(Ok(rules)) => self.dirty |= self.app.set_rules(rules),
            HostResult::Rules(Err(_)) => {}
            HostResult::RulesSaved(Ok(status)) => {
                self.app.status = Some(status);
                self.dirty = true;
            }
            // The optimistic rules are wrong now: read back what the host has.
            HostResult::RulesSaved(Err(error)) => {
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
            HostResult::DeviceRemoved(Err(error)) => self.toast(error),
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
            HostResult::FlowDetail { .. }
            | HostResult::TextFile { .. }
            | HostResult::MockFileWritten(_)
            | HostResult::RedirectPreview(_)
            | HostResult::ScriptLogs(_)
            | HostResult::CaInfo(_)
            | HostResult::CaRevealed(_)
            | HostResult::AndroidDevices(_)
            | HostResult::AndroidCaInstalled(_)
            | HostResult::IosSimulators(_)
            | HostResult::IosCaInstalled(_)
            | HostResult::UpdateRevealed(_) => {}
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
        self.dirty = true;
    }

    /// The `update` command.
    pub fn check_for_update(&mut self) {
        self.dirty |= self
            .update
            .check_for_update(&mut self.ui, self.ticks, &mut self.requests);
    }
}

/// Ctrl+Q or Ctrl+C ends the spike. The app's `quit` command takes over in WP5.
fn is_quit(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
}

fn describe(key: KeyEvent) -> String {
    let mut parts = Vec::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        parts.push("ctrl".to_string());
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        parts.push("alt".to_string());
    }
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        parts.push("shift".to_string());
    }
    parts.push(format!("{:?}", key.code).to_lowercase());
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use crate::model::ui::TOAST_TICKS;
    use crossterm::event::{KeyEventState, MouseButton, MouseEvent, MouseEventKind};
    use proxyboy_core::engine::EngineStatus;
    use proxyboy_core::flow::FlowEvent;
    use proxyboy_core::Rules;
    use proxyboy_host::mcp::Change;
    use proxyboy_host::ProxyStatus;
    use proxyboy_logic::filters::TextField;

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
    fn ctrl_q_and_ctrl_c_quit_and_a_key_is_drawn() {
        let mut model = Model::default();
        assert!(drawn(&mut model));
        model.update(key(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(drawn(&mut model) && !model.quit);
        assert_eq!(model.last_key.as_deref(), Some("char('x')"));
        model.update(key(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(!model.quit);
        model.update(key(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(model.quit);
        assert_eq!(model.last_key.as_deref(), Some("ctrl+char('q')"));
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

        model.update(Msg::Host(HostResult::RulesSaved(Err("disk full".into()))));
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
            settings: proxyboy_core::Settings::default(),
            result: Err("no".into()),
        }));
        assert!(model.app.settings.is_none());
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Could not save settings: no")
        );
        model.update(Msg::Host(HostResult::SettingsSaved {
            settings: proxyboy_core::Settings::default(),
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
            [HostRequest::Search { query, scope: proxyboy_core::flow::SearchScope::Any }] if query == "token"
        ));
        model.update(Msg::Host(HostResult::Search {
            query: "token".into(),
            scope: proxyboy_core::flow::SearchScope::Any,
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
