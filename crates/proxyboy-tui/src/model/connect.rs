//! What the Connect screen keeps, ported from `crates/proxyboy-app/src/screens/connect/`:
//! the screen's fields of `mod.rs` (`ConnectScreen`), the lists of `devices.rs`
//! (`Listed`, `Done`) and the settings draft of `draft.rs` (`SettingsForm`, `changes`,
//! `engine_of` …, with the app's tests).
//!
//! The app builds the screen when Connect is shown and drops it when it is left; here
//! `mounted` says whether it is built, and `screens::connect::refresh` makes and drops
//! it. What survives a visit is `done`, as the app's `Done` global does. The save of the
//! app was one async block awaiting three host calls; here it is `SaveRun`, a step the
//! host's answers move on.

use std::collections::HashMap;

use proxyboy_core::Settings;
use proxyboy_host::mcp::McpStatus;
use proxyboy_host::system::{adb::AndroidDevice, simctl::IosSimulator};
use proxyboy_host::update::{UpdateCheck, UpdatePrefs};
use proxyboy_host::CaInfo;

use super::ui::ConnectPart;
use super::Focus;
use crate::widgets::editor::Editor;
use crate::widgets::field::{field, Field};
use crate::widgets::select::{select, Select, SelectOption};

pub use proxyboy_host::mcp::DEFAULT_PORT as DEFAULT_MCP_PORT;

/// A control of the screen that takes the keyboard or a click, in the order of the page.
/// Device rows are named by their place in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConnectStop {
    /// The unsaved bar's buttons.
    UnsavedSave,
    UnsavedDiscard,
    UnsavedStay,
    // This Mac
    Trust,
    ShowFile,
    SystemProxy,
    /// PLAN.md decision 1: links the command into `/usr/local/bin`.
    InstallCli,
    // Android
    AndroidRefresh,
    AndroidProxy(usize),
    AndroidPush(usize),
    AndroidSnippet,
    // iOS
    IosRefresh,
    IosInstall(usize),
    // AI agents
    Agents,
    AgentsPort,
    AgentsRetry,
    CopyUrl,
    CopyCommand,
    // The settings' heading row
    Discard,
    Save,
    // Engine
    Port,
    MaxFlows,
    AllowLan,
    IgnoreCertErrors,
    TraceLines,
    // Skip: hosts left encrypted
    /// The skip list's text area, one host per line.
    SkipField,
    // Updates and look
    Endpoint,
    AutoCheck,
    CheckNow,
    ShowDetails,
    Theme,
}

impl ConnectStop {
    /// The single-line fields: where letters are typed and Esc first leaves.
    pub fn is_field(self) -> bool {
        matches!(
            self,
            ConnectStop::AgentsPort
                | ConnectStop::Port
                | ConnectStop::MaxFlows
                | ConnectStop::SkipField
                | ConnectStop::Endpoint
        )
    }

    /// The part of the page the control is in; None for the unsaved bar above it.
    pub fn part(self) -> Option<ConnectPart> {
        use ConnectStop::*;
        Some(match self {
            UnsavedSave | UnsavedDiscard | UnsavedStay => return None,
            Trust | ShowFile | SystemProxy | InstallCli => ConnectPart::Mac,
            AndroidRefresh | AndroidProxy(_) | AndroidPush(_) | AndroidSnippet => {
                ConnectPart::Android
            }
            IosRefresh | IosInstall(_) => ConnectPart::Ios,
            Agents | AgentsPort | AgentsRetry | CopyUrl | CopyCommand => ConnectPart::Agents,
            Discard | Save | Port | MaxFlows | AllowLan | IgnoreCertErrors | TraceLines => {
                ConnectPart::Settings
            }
            SkipField => ConnectPart::Skip,
            Endpoint | AutoCheck | CheckNow | ShowDetails | Theme => ConnectPart::Settings,
        })
    }
}

/// A list from the host: None while it is asked for, with the reason when asking failed
/// (adb or Xcode missing).
#[derive(Clone, Debug)]
pub struct Listed<T> {
    pub list: Option<Vec<T>>,
    pub error: Option<String>,
    pub busy: bool,
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Self::asking()
    }
}

impl<T> Listed<T> {
    /// What the screen starts with: asking.
    pub fn asking() -> Self {
        Self {
            list: None,
            error: None,
            busy: true,
        }
    }

    pub fn answered(answer: Result<Vec<T>, String>) -> Self {
        match answer {
            Ok(list) => Self {
                list: Some(list),
                error: None,
                busy: false,
            },
            Err(error) => Self {
                list: None,
                error: Some(error),
                busy: false,
            },
        }
    }
}

/// `useDone`: certificates pushed to Android (serial → path on the device) and installed
/// on simulators (udid). Kept across visits to the screen, for as long as the command
/// runs.
#[derive(Clone, Debug, Default)]
pub struct Done {
    pub pushed: HashMap<String, String>,
    pub installed: std::collections::HashSet<String>,
}

/// What a row of the Android card is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowState {
    pub busy: bool,
    pub error: Option<String>,
}

/// The answer of "Check now".
#[derive(Clone, Debug, Default)]
pub enum CheckState {
    #[default]
    Idle,
    /// The address asked.
    Checking(String),
    Done(UpdateCheck),
    Failed(String),
}

// ---------------------------------------------------------------- the settings draft

/// What the fields show. Numbers are 0 while their field is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsForm {
    pub port: u64,
    pub max_flows: u64,
    pub allow_lan: bool,
    pub ignore_upstream_cert_errors: bool,
    pub accept_trace_lines: bool,
    /// The skip list as typed: one host per line.
    pub skip: String,
    pub endpoint: String,
    pub auto_check: bool,
    pub mcp_port: u64,
}

/// `Number(value.replace(/\D/g, '')) || 0`: the digits typed, as a number.
pub fn digits(value: &str) -> u64 {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        0
    } else {
        // More digits than a number holds: as large as it gets, clamped later anyway.
        digits.parse().unwrap_or(u64::MAX)
    }
}

/// `value={n || ''}`: what a number field shows.
pub fn shown(number: u64) -> String {
    if number == 0 {
        String::new()
    } else {
        number.to_string()
    }
}

/// The hosts of the skip list, as saving takes them: trimmed, blank lines dropped.
pub fn skip_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

// The old settings dialog's rules: a port in range, at least 100 flows, an agents' port
// that falls back to the default when empty.
pub fn clamp_port(port: u64) -> u16 {
    port.clamp(1, 65535) as u16
}

pub fn agents_port(port: u64) -> u16 {
    clamp_port(if port == 0 {
        DEFAULT_MCP_PORT as u64
    } else {
        port
    })
}

pub fn engine_of(form: &SettingsForm, saved: &Settings) -> Settings {
    // What the form does not hold stays as saved.
    let mut next = saved.clone();
    next.port = clamp_port(form.port);
    next.max_flows = usize::try_from(form.max_flows.max(100)).unwrap_or(usize::MAX);
    next.allow_lan = form.allow_lan;
    next.ignore_upstream_cert_errors = form.ignore_upstream_cert_errors;
    next.accept_trace_lines = form.accept_trace_lines;
    next.ssl_exclude = skip_lines(&form.skip);
    next
}

fn same_engine(a: &Settings, b: &Settings) -> bool {
    a.port == b.port
        && a.max_flows == b.max_flows
        && a.allow_lan == b.allow_lan
        && a.ignore_upstream_cert_errors == b.ignore_upstream_cert_errors
        && a.accept_trace_lines == b.accept_trace_lines
        && a.ssl_exclude.join("\n") == b.ssl_exclude.join("\n")
}

/// What is saved, as the fields show it. None until the settings are loaded.
pub fn saved_form(
    settings: Option<&Settings>,
    update_prefs: Option<&UpdatePrefs>,
    mcp: Option<&McpStatus>,
) -> Option<SettingsForm> {
    let settings = settings?;
    Some(SettingsForm {
        port: settings.port.into(),
        max_flows: settings.max_flows as u64,
        allow_lan: settings.allow_lan,
        ignore_upstream_cert_errors: settings.ignore_upstream_cert_errors,
        accept_trace_lines: settings.accept_trace_lines,
        skip: settings.ssl_exclude.join("\n"),
        endpoint: update_prefs
            .map(|prefs| prefs.endpoint.clone())
            .unwrap_or_default(),
        auto_check: update_prefs.is_none_or(|prefs| prefs.auto_check),
        mcp_port: mcp.map_or(DEFAULT_MCP_PORT, |mcp| mcp.port).into(),
    })
}

/// Which files the draft would change, and whether saving restarts the proxy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub engine: bool,
    pub update: bool,
    pub mcp: bool,
    /// A new port or network access.
    pub restarts: bool,
}

impl Changes {
    pub fn dirty(self) -> bool {
        self.engine || self.update || self.mcp
    }
}

pub fn changes(
    draft: Option<&SettingsForm>,
    settings: Option<&Settings>,
    update_prefs: Option<&UpdatePrefs>,
    mcp: Option<&McpStatus>,
) -> Changes {
    let Some(draft) = draft else {
        return Changes::default();
    };
    let engine =
        settings.is_some_and(|settings| !same_engine(&engine_of(draft, settings), settings));
    let update = update_prefs.is_none_or(|prefs| {
        draft.endpoint.trim() != prefs.endpoint || draft.auto_check != prefs.auto_check
    });
    let mcp = agents_port(draft.mcp_port) != mcp.map_or(DEFAULT_MCP_PORT, |mcp| mcp.port);
    let restarts = settings.is_some_and(|settings| {
        clamp_port(draft.port) != settings.port || draft.allow_lan != settings.allow_lan
    });
    Changes {
        engine,
        update,
        mcp,
        restarts,
    }
}

/// Where a save is: the app's save awaited the update preferences, then the engine
/// settings, then the agents' port; each step here waits for its host answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveStep {
    Update,
    Engine,
    Mcp,
}

/// A save on its way, with what it was started from.
#[derive(Clone, Debug)]
pub struct SaveRun {
    pub step: SaveStep,
    pub draft: SettingsForm,
    pub settings: Settings,
    pub changed: Changes,
    pub mcp: Option<McpStatus>,
    /// Started by the unsaved bar's Save: what waits goes on once it is saved.
    pub then_settle: bool,
}

// ---------------------------------------------------------------- the screen

/// `theme_options` of the app: the themes, then the system's.
pub fn theme_options() -> Vec<SelectOption> {
    proxyboy_logic::theme::THEMES
        .iter()
        .map(|theme| SelectOption::new(theme.key, theme.label))
        .chain([SelectOption::new(
            "system",
            format!("Match {}", proxyboy_logic::platform::OS),
        )])
        .collect()
}

/// The screen's fields of `ConnectScreen`, and its scroll.
#[derive(Debug)]
pub struct ConnectState {
    /// Built while Connect is shown.
    pub mounted: bool,
    /// The `connect_focus` last acted on, and whether the settings were loaded then: the
    /// request is acted on again once Settings and Skip exist.
    pub focused: Option<(u64, bool)>,
    /// The first row of the page on screen, the rows the viewport had at the last draw,
    /// and the page's height then.
    pub scroll: u16,
    pub viewport: u16,
    pub content: u16,
    /// Where the page was drawn, for the wheel.
    pub area: ratatui::layout::Rect,
    /// The focus the page was last scrolled to show, so it scrolls only when the focus
    /// moves (`reveal`).
    pub revealed: Option<Focus>,
    /// The part brought into view, kept at the top while the answers that arrive after
    /// it (the certificate, the devices) grow the cards above it, until the page is
    /// scrolled or the focus moves.
    pub anchor: Option<ConnectPart>,
    /// The unsaved bar's Save took the focus when the bar appeared.
    pub bar_shown: bool,

    pub ca: Option<CaInfo>,
    pub ca_error: Option<String>,
    pub trusting: bool,
    pub switching: bool,
    pub mac_error: Option<String>,
    /// The `install cli` button (PLAN.md decision 1).
    pub installing_cli: bool,
    pub cli_error: Option<String>,

    pub android: Listed<AndroidDevice>,
    pub android_rows: HashMap<String, RowState>,
    pub ios: Listed<IosSimulator>,
    /// The simulator a certificate is being installed on.
    pub ios_busy: Option<String>,
    pub ios_error: Option<String>,

    pub agents_busy: bool,
    pub agents_error: Option<String>,

    /// None while nothing is edited, so what is saved elsewhere (a `skip` command, an
    /// agent) shows up at once instead of being hidden behind an old copy.
    pub draft: Option<SettingsForm>,
    pub saving: Option<SaveRun>,
    /// Why the last save did not go through, or what failed after it.
    pub draft_error: Option<String>,
    /// Whether this screen holds the leave guard (while the draft is dirty).
    pub guarded: bool,
    pub check: CheckState,

    pub port: Field,
    pub max_flows: Field,
    pub mcp_port: Field,
    pub endpoint: Field,
    /// The skip list's text area (`Textarea` of the app, four rows).
    pub skip: Editor,
    pub theme: Select,

    /// Kept across visits.
    pub done: Done,
}

impl Default for ConnectState {
    fn default() -> Self {
        Self {
            mounted: false,
            focused: None,
            scroll: 0,
            viewport: 0,
            content: 0,
            area: ratatui::layout::Rect::default(),
            revealed: None,
            anchor: None,
            bar_shown: false,
            ca: None,
            ca_error: None,
            trusting: false,
            switching: false,
            mac_error: None,
            installing_cli: false,
            cli_error: None,
            android: Listed::asking(),
            android_rows: HashMap::new(),
            ios: Listed::asking(),
            ios_busy: None,
            ios_error: None,
            agents_busy: false,
            agents_error: None,
            draft: None,
            saving: None,
            draft_error: None,
            guarded: false,
            check: CheckState::Idle,
            port: field(""),
            max_flows: field(""),
            mcp_port: field(""),
            endpoint: field("").placeholder("built-in address"),
            skip: Editor::new("").placeholder("*.apple.com"),
            theme: select(theme_options(), "system").label("Theme"),
            done: Done::default(),
        }
    }
}

impl ConnectState {
    /// The screen made anew, as React mounts it; what was done to devices stays.
    pub fn remount(&mut self) {
        let done = std::mem::take(&mut self.done);
        *self = ConnectState {
            done,
            ..ConnectState::default()
        };
    }

    /// A new list of devices. A row's state goes with its device, as each `AndroidRow`
    /// had its own.
    pub fn set_android(&mut self, android: Listed<AndroidDevice>) {
        let listed = android.list.as_deref().unwrap_or_default();
        self.android_rows
            .retain(|serial, _| listed.iter().any(|device| &device.serial == serial));
        self.android = android;
    }

    pub fn field_mut(&mut self, stop: ConnectStop) -> Option<&mut Field> {
        Some(match stop {
            ConnectStop::Port => &mut self.port,
            ConnectStop::MaxFlows => &mut self.max_flows,
            ConnectStop::AgentsPort => &mut self.mcp_port,
            ConnectStop::Endpoint => &mut self.endpoint,
            _ => return None,
        })
    }

    pub fn field(&self, stop: ConnectStop) -> Option<&Field> {
        Some(match stop {
            ConnectStop::Port => &self.port,
            ConnectStop::MaxFlows => &self.max_flows,
            ConnectStop::AgentsPort => &self.mcp_port,
            ConnectStop::Endpoint => &self.endpoint,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs() -> UpdatePrefs {
        UpdatePrefs {
            endpoint: "https://updates.test/latest".into(),
            auto_check: true,
        }
    }

    fn mcp(port: u16) -> McpStatus {
        McpStatus {
            enabled: false,
            port,
            running: false,
            url: format!("http://127.0.0.1:{port}/mcp"),
            error: None,
        }
    }

    fn form(settings: &Settings) -> SettingsForm {
        saved_form(Some(settings), Some(&prefs()), Some(&mcp(9191))).unwrap()
    }

    #[test]
    fn numbers_are_the_digits_typed() {
        assert_eq!(digits("90a9-0"), 9090);
        assert_eq!(digits(""), 0);
        assert_eq!(digits("x"), 0);
        assert_eq!(digits("007"), 7);
        assert_eq!(shown(0), "");
        assert_eq!(shown(7), "7");
    }

    #[test]
    fn ports_stay_in_range_and_the_agents_port_falls_back() {
        assert_eq!(clamp_port(0), 1);
        assert_eq!(clamp_port(70000), 65535);
        assert_eq!(agents_port(0), 9191);
        assert_eq!(agents_port(4000), 4000);
    }

    #[test]
    fn the_engine_settings_take_the_form_with_the_old_rules() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.port = 0;
        typed.max_flows = 5;
        typed.skip = " a.test \n\n*.b.test\n".into();
        let next = engine_of(&typed, &saved);
        assert_eq!(next.port, 1);
        assert_eq!(next.max_flows, 100);
        assert_eq!(next.ssl_exclude, ["a.test", "*.b.test"]);
    }

    #[test]
    fn nothing_is_dirty_without_a_draft_or_with_the_saved_values() {
        let saved = Settings::default();
        let none = changes(None, Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert!(!none.dirty());
        let same = form(&saved);
        let unchanged = changes(Some(&same), Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert_eq!(unchanged, Changes::default());
    }

    #[test]
    fn blank_lines_and_spaces_in_the_skip_list_are_no_change() {
        let saved = Settings {
            ssl_exclude: vec!["a.test".into()],
            ..Settings::default()
        };
        let mut typed = form(&saved);
        typed.skip = "  a.test\n\n".into();
        assert!(!changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).dirty());
        typed.skip = "a.test\nb.test".into();
        let changed = changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert!(changed.engine && !changed.restarts);
    }

    #[test]
    fn a_new_port_or_network_access_restarts_the_proxy() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.allow_lan = !saved.allow_lan;
        assert!(changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).restarts);
        let mut typed = form(&saved);
        typed.max_flows = 500;
        let changed = changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert!(changed.engine && !changed.restarts);
    }

    #[test]
    fn the_update_address_is_compared_trimmed() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.endpoint = "  https://updates.test/latest ".into();
        assert!(!changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).update);
        typed.auto_check = false;
        assert!(changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).update);
        // Not loaded: anything in the draft is a change.
        let typed = form(&saved);
        assert!(changes(Some(&typed), Some(&saved), None, Some(&mcp(9191))).update);
    }

    #[test]
    fn an_empty_agents_port_is_the_default() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.mcp_port = 0;
        assert!(!changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).mcp);
        typed.mcp_port = 9192;
        assert!(changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).mcp);
    }

    #[test]
    fn the_saved_form_waits_for_the_settings() {
        assert_eq!(saved_form(None, Some(&prefs()), None), None);
        let form = saved_form(Some(&Settings::default()), None, None).unwrap();
        assert_eq!(form.endpoint, "");
        assert!(form.auto_check);
        assert_eq!(form.mcp_port, 9191);
    }

    #[test]
    fn the_theme_picker_ends_with_the_system() {
        let options = theme_options();
        assert_eq!(options.len(), 7);
        assert_eq!(options[0].label, "Dark");
        assert_eq!(options[6].value, "system");
        assert_eq!(
            options[6].label,
            format!("Match {}", proxyboy_logic::platform::OS)
        );
    }

    #[test]
    fn a_remount_keeps_what_was_done_to_devices() {
        let mut state = ConnectState::default();
        state.done.installed.insert("sim".into());
        state.draft_error = Some("x".into());
        state.mounted = true;
        state.remount();
        assert!(state.done.installed.contains("sim"));
        assert!(state.draft_error.is_none() && !state.mounted);
    }
}
