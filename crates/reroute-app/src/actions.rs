//! The app's actions and their keys: the Keys table of `README.md`, the accelerators of
//! `src-tauri/src/menu.rs`, and the key handling of `src/App.tsx` (`useGlobalShortcuts`),
//! laid out as ARCHITECTURE.md §6 says. The handlers are the frame's (`views::frame`),
//! except the ones that need no window (`main.rs`).
//!
//! Bindings use `secondary-` (⌘ on macOS, Ctrl on Windows) and `alt-` (⌥, Alt), so the
//! README's Windows column comes from the same table. gpui resolves `secondary-` only
//! with the platform at hand (`KeyBinding::load`); `KeyBinding::new` rejects it.

use std::rc::Rc;

use gpui::{actions, Action, App, KeyBinding, KeyBindingContextPredicate, SharedString};

actions!(
    reroute,
    [
        Quit,
        /// ⌘K: open or close the command bar.
        ToggleCommandBar,
        /// ⌘F: the find row on capture, the text filter on Trace. A code view binds the
        /// same key to its own find box first (deeper context wins).
        Find,
        /// ⌘⌫: clear flows and trace lines. Not in a field, where it deletes to the start
        /// of the line.
        ClearFlows,
        /// ⌘,: Connect, at Settings.
        OpenSettings,
        /// Esc: one step back (the Esc chain of App.tsx).
        Back,
        /// ⌘N on a rule screen.
        NewRule,
        /// ⌘S on a rule screen and on Connect.
        Save,
        /// ⌥S, ⌥R, ⌥W, ⌥D: a verb for the focused flow, on capture and Trace.
        MockFlow,
        RedirectFlow,
        ScriptFlow,
        DiffFlow,
        /// The menu's About item: the app's name and version.
        About,
        Hide,
        HideOthers,
        ShowAll,
        CloseWindow,
        Minimize,
        Zoom,
        BringAllToFront,
        OpenWebsite,
        OpenDocs,
    ]
);

/// An item of the menu bar that runs a command (`menuAction` in src/lib/menu.ts), by the
/// id `src-tauri/src/menu.rs` gave it; theme items are `theme:<id>`. One action for all
/// of them, so the menu and `logic::menu` cannot drift apart; the accelerators of
/// menu.rs are bindings of this action with its id.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = reroute, no_json)]
pub struct MenuCommand {
    pub id: SharedString,
}

impl MenuCommand {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self { id: id.into() }
    }
}

/// Where the ⌥ verbs apply: on capture and Trace, not while typing, not in the command
/// bar (App.tsx: "With Option held, a letter typed into a field is a character of its
/// own"). A select counts as typing too (`isTyping`); gpui-component's keeps the focus
/// on its trigger after a choice.
pub const FLOW_VERB_CONTEXT: &str = "(Capture || Trace) && !Input && !Select && !CommandBar";

/// Every binding of the app. The command bar (WP12), the flow table (WP8), the rule
/// screens (WP13) and the code view (WP10) add their own contexts' keys.
pub fn bindings(cx: &App) -> Vec<KeyBinding> {
    let bind = |keys: &str, action: Box<dyn Action>, context: Option<&str>| {
        let predicate = context.map(|context| {
            Rc::new(KeyBindingContextPredicate::parse(context).expect("a valid key context"))
        });
        KeyBinding::load(keys, action, predicate, false, None, cx).expect("a valid keystroke")
    };
    let window = Some("Window");
    let menu = |keys: &str, id: &'static str| bind(keys, Box::new(MenuCommand::new(id)), None);
    let mut bindings = vec![
        KeyBinding::new("cmd-q", Quit, None),
        // README Keys.
        bind("secondary-k", Box::new(ToggleCommandBar), window),
        bind("secondary-f", Box::new(Find), Some("Window && !CodeView")),
        // A select is typing too (App.tsx `isTyping`).
        bind(
            "secondary-backspace",
            Box::new(ClearFlows),
            Some("Window && !Input && !Select"),
        ),
        bind("secondary-,", Box::new(OpenSettings), window),
        bind("secondary-n", Box::new(NewRule), window),
        bind("secondary-s", Box::new(Save), window),
        bind("escape", Box::new(Back), window),
        bind("alt-s", Box::new(MockFlow), Some(FLOW_VERB_CONTEXT)),
        bind("alt-r", Box::new(RedirectFlow), Some(FLOW_VERB_CONTEXT)),
        bind("alt-w", Box::new(ScriptFlow), Some(FLOW_VERB_CONTEXT)),
        bind("alt-d", Box::new(DiffFlow), Some(FLOW_VERB_CONTEXT)),
        // The accelerators of menu.rs that are not in the README's table.
        menu("alt-secondary-s", "sources"),
        menu("secondary-1", "tool-mock"),
        menu("secondary-2", "tool-redirect"),
        menu("secondary-3", "tool-script"),
        menu("secondary-4", "tool-expose"),
        menu("secondary-5", "tool-diff"),
        menu("secondary-6", "tool-trace"),
        menu("secondary-7", "tool-connect"),
        menu("secondary-0", "show-capture"),
        menu("shift-secondary-r", "capturing"),
    ];
    // The predefined items of the macOS menus (Tauri's `PredefinedMenuItem`) and their
    // standard keys.
    if cfg!(target_os = "macos") {
        bindings.extend([
            bind("secondary-h", Box::new(Hide), None),
            bind("alt-secondary-h", Box::new(HideOthers), None),
            bind("secondary-w", Box::new(CloseWindow), None),
            bind("secondary-m", Box::new(Minimize), None),
        ]);
    }
    bindings.extend(crate::views::flow_table::bindings(cx));
    bindings.extend(crate::views::code_view::bindings(cx));
    bindings.extend(crate::screens::script::completion_bindings());
    bindings
}

/// The actions that need no window.
pub fn register_global(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &BringAllToFront, cx| cx.activate(true));
    cx.on_action(|_: &OpenWebsite, cx| cx.open_url(crate::menu::WEBSITE_URL));
    cx.on_action(|_: &OpenDocs, cx| cx.open_url(crate::menu::DOCS_URL));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        div, prelude::*, Context, FocusHandle, Keystroke, Modifiers, TestAppContext, Window,
    };

    /// A window with capture in it, and a field in capture, to press keys at.
    struct Probe {
        root: FocusHandle,
        capture: FocusHandle,
        field: FocusHandle,
        select: FocusHandle,
        fired: Vec<&'static str>,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .track_focus(&self.root)
                .on_action(cx.listener(|this, _: &MockFlow, _, _| this.fired.push("mock")))
                .on_action(cx.listener(|this, _: &ClearFlows, _, _| this.fired.push("clear")))
                .child(
                    div()
                        .key_context("Capture")
                        .track_focus(&self.capture)
                        .child(div().key_context("Input").track_focus(&self.field))
                        .child(div().key_context("Select").track_focus(&self.select)),
                )
        }
    }

    fn option_s() -> Keystroke {
        // What macOS reports for ⌥S on a US layout (gpui-pre-macos `parse_keystroke`):
        // the key is the letter without modifiers, the character typed is "ß". On a
        // non-Latin layout the key is the Command layout's letter, so also "s".
        Keystroke {
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::default()
            },
            key: "s".into(),
            key_char: Some("ß".into()),
        }
    }

    #[gpui::test]
    fn option_s_runs_mock_on_capture_but_types_in_a_field(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let bindings = bindings(cx);
            cx.bind_keys(bindings)
        });
        let os = cx.update(|cx| cx.platform_info().os);
        let window = cx.add_window(|_, cx| Probe {
            root: cx.focus_handle(),
            capture: cx.focus_handle(),
            field: cx.focus_handle(),
            select: cx.focus_handle(),
            fired: Vec::new(),
        });
        let press = |cx: &mut TestAppContext, focus: fn(&Probe) -> &FocusHandle| {
            window
                .update(cx, |probe, window, cx| {
                    probe.fired.clear();
                    let handle = focus(probe).clone();
                    window.focus(&handle, cx);
                })
                .unwrap();
            cx.run_until_parked();
            cx.dispatch_keystroke(window.into(), option_s());
            let clear = Keystroke::parse_with_os("secondary-backspace", os).unwrap();
            cx.dispatch_keystroke(window.into(), clear);
            cx.run_until_parked();
            window
                .read_with(cx, |probe, _| probe.fired.clone())
                .unwrap()
        };
        assert_eq!(press(cx, |p| &p.capture), ["mock", "clear"]);
        // In a field ⌥S is a character and ⌘⌫ deletes to the line start.
        assert!(press(cx, |p| &p.field).is_empty());
        // A select that kept the focus after a choice counts as typing too.
        assert!(press(cx, |p| &p.select).is_empty());
        // Outside capture and Trace the verbs do not apply; ⌘⌫ does.
        assert_eq!(press(cx, |p| &p.root), ["clear"]);
    }
}
