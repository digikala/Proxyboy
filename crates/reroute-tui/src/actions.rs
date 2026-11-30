//! The actions and their keys, ported from `crates/reroute-app/src/actions.rs` (the Keys
//! table of `README.md`, the accelerators of the menu bar, App.tsx's
//! `useGlobalShortcuts`). One table: the frame's key handler looks keys up in it and the
//! status bar writes its hints from it (PLAN.md section 4, "one source of keys").
//!
//! ⌘ is Ctrl and ⌥ is Alt (ARCHITECTURE.md D5). A binding's `hint` is written the Mac
//! way where the app writes one (`⌘K`) and `widgets::kbd` spells it for the terminal
//! (`Ctrl+K`); `does` is the word the app's status bar puts after the key, or, for an
//! action the status bar never shows, the menu item's label or the README's "Does".
//!
//! The app's gpui key contexts become `Context`, checked against the model. The menu
//! bar's predefined items (Hide, Minimize, Zoom, About, the links) have no terminal
//! counterpart; neither has a menu bar (CONVENTIONS.md, Keys and menus): its items with
//! accelerators are bindings here.
//!
//! Terminals without the kitty keyboard protocol cannot send some of these: Ctrl+, and
//! Ctrl+digit arrive as the plain key, Ctrl+Shift+R as Ctrl+R, and Ctrl+Backspace as
//! Ctrl+H, which is bound beside it for that reason.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::model::ui::View;
use crate::model::{Focus, Model};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Quit,
    /// ⌘K: open or close the command bar.
    ToggleCommandBar,
    /// ⌘F: the find row on capture, the text filter on Trace.
    Find,
    /// ⌘⌫: clear flows and trace lines. Not in a field.
    ClearFlows,
    /// ⌘,: Connect, at Settings.
    OpenSettings,
    /// Esc: one step back (the Esc chain).
    Back,
    /// ⌘N and ⌘S on a rule screen; ⌘S on Connect.
    NewRule,
    Save,
    /// ⌥S, ⌥R, ⌥W, ⌥D: a verb for the focused flow, on capture and Trace.
    MockFlow,
    RedirectFlow,
    ScriptFlow,
    DiffFlow,
    /// The menu bar's items with accelerators: the sources column, the tools, capture.
    ToggleSources,
    ToolMock,
    ToolRedirect,
    ToolScript,
    ToolExpose,
    ToolDiff,
    ToolTrace,
    ToolConnect,
    ShowCapture,
    ToggleCapturing,
    /// Tab and Shift+Tab (gpui-component's `Root` binds them in the app).
    FocusNext,
    FocusPrevious,
    /// The flow table's Space and Delete (README Keys); the table's other keys are its
    /// own (WP6).
    TogglePause,
    RemoveSelected,
    /// Diff's ↓ and ↑, shown in its status bar.
    NextDifference,
    PreviousDifference,
    /// The Store panel of Scripting (0.1.1): edit the value of the key the keyboard is
    /// on, delete it, clear them all after a question. The panel takes the keys itself;
    /// these are for its hints in the status bar.
    StoreEdit,
    StoreDelete,
    StoreClear,
}

/// Where a binding applies: the app's key contexts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    /// Wherever the focus is, even in a field (`cmd-q`).
    Always,
    /// The window (`Window`).
    Window,
    /// Not while typing (`Window && !Input && !Select`).
    NotTyping,
    /// `FLOW_VERB_CONTEXT`: on capture and Trace, not while typing, not in the command
    /// bar (the command bar takes every key while it is open).
    FlowVerb,
    /// The flow table has the focus.
    FlowTable,
    /// The Diff screen, not while typing.
    Diff,
    /// The Store panel's list has the focus.
    Store,
}

impl Context {
    pub fn holds(self, model: &Model) -> bool {
        let typing = crate::views::tab_order::typing(model);
        match self {
            Context::Always | Context::Window => true,
            Context::NotTyping => !typing,
            Context::FlowVerb => matches!(model.ui.view, View::Capture | View::Trace) && !typing,
            Context::FlowTable => model.ui.view == View::Capture && model.focus == Focus::Flows,
            Context::Diff => model.ui.view == View::Diff && !typing,
            Context::Store => {
                crate::screens::script::store::hints(model).is_some() && model.store.edit.is_none()
            }
        }
    }

    /// Whether both can hold at once, so two bindings of one key would be ambiguous.
    #[cfg(test)]
    pub fn overlaps(self, other: Context) -> bool {
        use Context::*;
        let disjoint = |a: Context, b: Context| {
            matches!(
                (a, b),
                (Diff, FlowTable)
                    | (Diff, FlowVerb)
                    | (FlowTable, Diff)
                    | (Store, FlowTable)
                    | (Store, FlowVerb)
                    | (Store, Diff)
            )
        };
        !(disjoint(self, other) || disjoint(other, self))
    }
}

/// A key as the table writes it: the code and the modifiers that must be held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const ALT: KeyModifiers = KeyModifiers::ALT;
const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

const fn k(code: KeyCode, mods: KeyModifiers) -> Key {
    Key { code, mods }
}

const fn ch(c: char, mods: KeyModifiers) -> Key {
    k(KeyCode::Char(c), mods)
}

impl Key {
    /// The key of an event the way the table writes keys: an upper-case letter is the
    /// letter with Shift (terminals report it either way), Shift+Tab is Tab with Shift,
    /// and only Ctrl, Alt, Shift and Super count.
    pub fn of(event: &KeyEvent) -> Key {
        let mut mods = event.modifiers
            & (KeyModifiers::CONTROL
                | KeyModifiers::ALT
                | KeyModifiers::SHIFT
                | KeyModifiers::SUPER);
        let code = match event.code {
            KeyCode::BackTab => {
                mods |= SHIFT;
                KeyCode::Tab
            }
            KeyCode::Char(c) if c.is_ascii_uppercase() => {
                mods |= SHIFT;
                KeyCode::Char(c.to_ascii_lowercase())
            }
            code => code,
        };
        Key { code, mods }
    }
}

pub struct Binding {
    pub action: Action,
    pub keys: &'static [Key],
    pub context: Context,
    /// The key as the hint shows it, through `widgets::kbd::kbd`.
    pub hint: &'static str,
    /// What it does, as the status bar or the menu says it.
    pub does: &'static str,
}

const fn bind(
    action: Action,
    keys: &'static [Key],
    context: Context,
    hint: &'static str,
    does: &'static str,
) -> Binding {
    Binding {
        action,
        keys,
        context,
        hint,
        does,
    }
}

/// Every binding of the frame. The flow table (WP6), the code view (WP8), the command
/// bar (WP10) and the screens (WP11 on) add their own keys in their own handlers, which
/// see a key before this table does.
pub const BINDINGS: &[Binding] = &[
    // `cmd-q`, and Ctrl+C, which a terminal user expects to end a program in raw mode.
    bind(
        Action::Quit,
        &[ch('q', CTRL), ch('c', CTRL)],
        Context::Always,
        "⌘Q",
        "quit",
    ),
    // README Keys.
    bind(
        Action::ToggleCommandBar,
        &[ch('k', CTRL)],
        Context::Window,
        "⌘K",
        "command",
    ),
    bind(
        Action::Find,
        &[ch('f', CTRL)],
        Context::Window,
        "⌘F",
        "find",
    ),
    bind(
        Action::ClearFlows,
        &[k(KeyCode::Backspace, CTRL), ch('h', CTRL)],
        Context::NotTyping,
        "⌘⌫",
        "clear",
    ),
    bind(
        Action::OpenSettings,
        &[ch(',', CTRL)],
        Context::Window,
        "⌘,",
        "settings",
    ),
    bind(
        Action::NewRule,
        &[ch('n', CTRL)],
        Context::Window,
        "⌘N",
        "new",
    ),
    bind(
        Action::Save,
        &[ch('s', CTRL)],
        Context::Window,
        "⌘S",
        "save",
    ),
    bind(
        Action::Back,
        &[k(KeyCode::Esc, NONE)],
        Context::Window,
        "esc",
        "capture",
    ),
    bind(
        Action::MockFlow,
        &[ch('s', ALT)],
        Context::FlowVerb,
        "⌥S",
        "mock",
    ),
    bind(
        Action::RedirectFlow,
        &[ch('r', ALT)],
        Context::FlowVerb,
        "⌥R",
        "redirect",
    ),
    bind(
        Action::ScriptFlow,
        &[ch('w', ALT)],
        Context::FlowVerb,
        "⌥W",
        "script",
    ),
    bind(
        Action::DiffFlow,
        &[ch('d', ALT)],
        Context::FlowVerb,
        "⌥D",
        "diff",
    ),
    // The accelerators of the menu bar that are not in the README's table, with the
    // menu items' labels (`reroute_logic::menu::MENU_ITEMS`).
    bind(
        Action::ToggleSources,
        &[k(KeyCode::Char('s'), CTRL.union(ALT))],
        Context::Window,
        "⌥⌘S",
        "Sources Column",
    ),
    bind(
        Action::ToolMock,
        &[ch('1', CTRL)],
        Context::Window,
        "⌘1",
        "Mock",
    ),
    bind(
        Action::ToolRedirect,
        &[ch('2', CTRL)],
        Context::Window,
        "⌘2",
        "Redirect",
    ),
    bind(
        Action::ToolScript,
        &[ch('3', CTRL)],
        Context::Window,
        "⌘3",
        "Scripting",
    ),
    bind(
        Action::ToolExpose,
        &[ch('4', CTRL)],
        Context::Window,
        "⌘4",
        "Expose",
    ),
    bind(
        Action::ToolDiff,
        &[ch('5', CTRL)],
        Context::Window,
        "⌘5",
        "Diff",
    ),
    bind(
        Action::ToolTrace,
        &[ch('6', CTRL)],
        Context::Window,
        "⌘6",
        "Trace",
    ),
    bind(
        Action::ToolConnect,
        &[ch('7', CTRL)],
        Context::Window,
        "⌘7",
        "Connect",
    ),
    bind(
        Action::ShowCapture,
        &[ch('0', CTRL)],
        Context::Window,
        "⌘0",
        "Show Capture",
    ),
    bind(
        Action::ToggleCapturing,
        &[k(KeyCode::Char('r'), CTRL.union(SHIFT))],
        Context::Window,
        "Ctrl+Shift+R",
        "Pause Capture",
    ),
    bind(
        Action::FocusNext,
        &[k(KeyCode::Tab, NONE)],
        Context::Window,
        "Tab",
        "next",
    ),
    bind(
        Action::FocusPrevious,
        &[k(KeyCode::Tab, SHIFT)],
        Context::Window,
        "Shift+Tab",
        "previous",
    ),
    // flow_table.rs: Space unless ⌘, Ctrl or ⌥ is held; Backspace and Delete unless ⌘
    // or Ctrl is.
    bind(
        Action::TogglePause,
        &[k(KeyCode::Char(' '), NONE), k(KeyCode::Char(' '), SHIFT)],
        Context::FlowTable,
        "space",
        "pause",
    ),
    bind(
        Action::RemoveSelected,
        &[
            k(KeyCode::Backspace, NONE),
            k(KeyCode::Delete, NONE),
            k(KeyCode::Backspace, SHIFT),
            k(KeyCode::Delete, SHIFT),
            k(KeyCode::Backspace, ALT),
            k(KeyCode::Delete, ALT),
            k(KeyCode::Backspace, SHIFT.union(ALT)),
            k(KeyCode::Delete, SHIFT.union(ALT)),
        ],
        Context::FlowTable,
        "Delete",
        "remove the selected flows",
    ),
    // The app writes these `↓` and `↑`, outside D7's glyphs.
    bind(
        Action::NextDifference,
        &[k(KeyCode::Down, NONE), ch('j', NONE)],
        Context::Diff,
        "Down",
        "next difference",
    ),
    bind(
        Action::PreviousDifference,
        &[k(KeyCode::Up, NONE), ch('k', NONE)],
        Context::Diff,
        "Up",
        "previous",
    ),
    bind(
        Action::StoreEdit,
        &[k(KeyCode::Enter, NONE)],
        Context::Store,
        "Enter",
        "edit",
    ),
    bind(
        Action::StoreDelete,
        &[ch('d', NONE), k(KeyCode::Delete, NONE)],
        Context::Store,
        "d",
        "delete",
    ),
    bind(
        Action::StoreClear,
        &[ch('c', SHIFT)],
        Context::Store,
        "C",
        "clear all",
    ),
];

pub fn binding(action: Action) -> &'static Binding {
    BINDINGS
        .iter()
        .find(|b| b.action == action)
        .expect("every action has a binding")
}

/// The action of a key, where its binding's context holds now.
pub fn lookup(model: &Model, event: &KeyEvent) -> Option<Action> {
    let key = Key::of(event);
    BINDINGS
        .iter()
        .find(|b| b.keys.contains(&key) && b.context.holds(model))
        .map(|b| b.action)
}

/// Whether the key is one of the action's.
pub fn is(action: Action, event: &KeyEvent) -> bool {
    binding(action).keys.contains(&Key::of(event))
}

/// The keys of a view's status bar, in the app's order (`capture_hints` of frame.rs and
/// the `hints` of each screen). Space is shown only once the proxy's state is known.
pub fn view_hints(view: View) -> &'static [Action] {
    match view {
        View::Capture => &[
            Action::ToggleCommandBar,
            Action::Find,
            Action::TogglePause,
            Action::ClearFlows,
        ],
        View::Trace => &[Action::ToggleCommandBar, Action::Find, Action::Back],
        View::Diff => &[
            Action::ToggleCommandBar,
            Action::NextDifference,
            Action::PreviousDifference,
            Action::Back,
        ],
        View::Rule(_) => &[
            Action::ToggleCommandBar,
            Action::NewRule,
            Action::Save,
            Action::Back,
        ],
        View::Connect => &[Action::ToggleCommandBar, Action::OpenSettings, Action::Back],
    }
}

#[cfg(test)]
pub(crate) const ALL: &[Action] = &[
    Action::Quit,
    Action::ToggleCommandBar,
    Action::Find,
    Action::ClearFlows,
    Action::OpenSettings,
    Action::Back,
    Action::NewRule,
    Action::Save,
    Action::MockFlow,
    Action::RedirectFlow,
    Action::ScriptFlow,
    Action::DiffFlow,
    Action::ToggleSources,
    Action::ToolMock,
    Action::ToolRedirect,
    Action::ToolScript,
    Action::ToolExpose,
    Action::ToolDiff,
    Action::ToolTrace,
    Action::ToolConnect,
    Action::ShowCapture,
    Action::ToggleCapturing,
    Action::FocusNext,
    Action::FocusPrevious,
    Action::TogglePause,
    Action::RemoveSelected,
    Action::NextDifference,
    Action::PreviousDifference,
    Action::StoreEdit,
    Action::StoreDelete,
    Action::StoreClear,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ui::RuleToolView;
    use crate::widgets::kbd::kbd;
    use crate::widgets::test::allowed;

    #[test]
    fn every_action_has_one_binding_a_key_and_a_hint() {
        for action in ALL {
            let found: Vec<&Binding> = BINDINGS.iter().filter(|b| b.action == *action).collect();
            assert_eq!(found.len(), 1, "{action:?}");
            let b = found[0];
            assert!(!b.keys.is_empty(), "{action:?} has no key");
            assert!(!b.hint.is_empty() && !b.does.is_empty(), "{action:?}");
            // What the hint bar writes is inside D7.
            let shown = kbd(b.hint);
            assert!(shown.chars().all(allowed), "{action:?}: {shown}");
        }
        assert_eq!(BINDINGS.len(), ALL.len());
    }

    #[test]
    fn no_two_bindings_share_a_key_where_both_apply() {
        for (i, a) in BINDINGS.iter().enumerate() {
            for b in &BINDINGS[i + 1..] {
                if !a.context.overlaps(b.context) {
                    continue;
                }
                for key in a.keys {
                    assert!(
                        !b.keys.contains(key),
                        "{:?} and {:?} both take {key:?}",
                        a.action,
                        b.action
                    );
                }
            }
        }
    }

    #[test]
    fn the_readme_keys_are_spelled_with_ctrl_and_alt() {
        let shown = |action| kbd(binding(action).hint);
        assert_eq!(shown(Action::ToggleCommandBar), "Ctrl+K");
        assert_eq!(shown(Action::Find), "Ctrl+F");
        assert_eq!(shown(Action::ClearFlows), "Ctrl+Backspace");
        assert_eq!(shown(Action::OpenSettings), "Ctrl+,");
        assert_eq!(shown(Action::MockFlow), "Alt+S");
        assert_eq!(shown(Action::ToggleSources), "Ctrl+Alt+S");
        assert_eq!(shown(Action::Back), "esc");
    }

    #[test]
    fn keys_are_read_the_way_terminals_send_them() {
        let event = |code, mods| KeyEvent::new(code, mods);
        assert_eq!(
            Key::of(&event(KeyCode::BackTab, SHIFT)),
            k(KeyCode::Tab, SHIFT)
        );
        assert_eq!(
            Key::of(&event(KeyCode::Char('R'), CTRL)),
            ch('r', CTRL.union(SHIFT))
        );
        assert_eq!(
            Key::of(&event(KeyCode::Char('R'), CTRL.union(SHIFT))),
            ch('r', CTRL.union(SHIFT))
        );
        assert!(is(Action::ClearFlows, &event(KeyCode::Char('h'), CTRL)));
        assert!(is(Action::Quit, &event(KeyCode::Char('q'), CTRL)));
        assert!(!is(Action::Quit, &event(KeyCode::Char('q'), NONE)));
    }

    #[test]
    fn every_view_has_its_hints_and_each_is_in_the_table() {
        for view in [
            View::Capture,
            View::Trace,
            View::Diff,
            View::Connect,
            View::Rule(RuleToolView::Mock),
        ] {
            let hints = view_hints(view);
            assert_eq!(hints[0], Action::ToggleCommandBar);
            for action in hints {
                let _ = binding(*action);
            }
        }
    }
}
