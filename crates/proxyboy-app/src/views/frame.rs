//! The window frame of `src/App.tsx`: the top bar, the view, the status bar, the dialogs
//! and the toast, and `useGlobalShortcuts` (the window's keys and the Esc chain).
//!
//! The rule tools show the scaffold of `screens::rules` until each tool's package brings
//! its own screen. The two splitters of capture (sources, inspector) are the real ones.

use gpui::{
    div, prelude::*, px, Context, Entity, FocusHandle, FontWeight, KeyContext, Keystroke, Pixels,
    PromptLevel, Subscription, Window,
};

use crate::actions::{
    About, Back, ClearFlows, CloseWindow, DiffFlow, Find, MenuCommand, Minimize, MockFlow, NewRule,
    OpenSettings, RedirectFlow, Save, ScriptFlow, ToggleCommandBar, Zoom,
};
use crate::assets;
use crate::bridge;
use crate::commands::{run_flow_verb, FlowVerb, Stores};
use crate::menu::{self, MenuBar};
use crate::model::app::{AppEvent, AppModel};
use crate::model::devices::Devices;
use crate::model::flows::Flows;
use crate::model::ui::{ConnectPart, DetailLayout, RuleToolView, Ui, View};
use crate::screens::rules;
use crate::theme::{self, ActiveTokens};
use crate::views::command_bar::CommandBar;
use crate::views::find_row::FindRow;
use crate::views::flow_table::FlowTable;
use crate::views::inspector::Inspector;
use crate::views::live_rules::live_rules_strip;
use crate::views::sources::Sources;
use crate::views::status_bar::{hint, status_bar, Hint};
use crate::views::top_bar::TopBar;
use crate::widgets::splitter::{splitter, Direction, Fixed, SplitterOptions, SplitterState};
use crate::widgets::toast::toast;

/// The traffic lights' top edge. The Tauri app's tauri.conf.json said (18, 24), but tao
/// and gpui read y differently: tao grows the title bar to the button height plus y and
/// leaves the buttons where AppKit put them in it, which centres them in the 49px bar;
/// gpui puts the buttons' top edge at y. This is the y that centres the 14px buttons in the bar.
pub const TRAFFIC_LIGHT_Y: Pixels = px(17.5);

pub struct Frame {
    /// The window's own focus, where Esc leaves a field to (`blur()`).
    focus: FocusHandle,
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    ui: Entity<Ui>,
    top_bar: Entity<TopBar>,
    flow_table: Entity<FlowTable>,
    sources_view: Entity<Sources>,
    find_row: Entity<FindRow>,
    devices: Entity<Devices>,
    /// App.tsx's splitters: the sources column, and the inspector beside or below the
    /// table (one per layout, as the TSX keys the Splitter by the layout).
    sources: Entity<SplitterState>,
    inspector_right: Entity<SplitterState>,
    inspector_bottom: Entity<SplitterState>,
    /// While `Ui.command_open`: made when it opens, dropped when it closes, so it starts
    /// empty each time.
    command_bar: Option<Entity<CommandBar>>,
    /// The view last shown, to notice when it changes (see `refocus_when_gone`).
    shown_view: View,
    _menu_bar: Entity<MenuBar>,
    _subscriptions: Vec<Subscription>,
}

impl Frame {
    pub fn new(
        app: Entity<AppModel>,
        flows: Entity<Flows>,
        ui: Entity<Ui>,
        devices: Entity<Devices>,
        menu_bar: Entity<MenuBar>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let _subscriptions = vec![
            cx.observe_window_appearance(window, |_, window, cx| {
                theme::system_appearance_changed(window.appearance(), cx);
            }),
            // This Mac's networks change while the app runs (Wi-Fi, a VPN): look again
            // when the window comes back.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() && this.app.read(cx).status.is_some() {
                    this.app
                        .update(cx, |app, cx| app.refresh_status(cx))
                        .detach();
                }
            }),
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.observe(&flows, |_, _, cx| cx.notify()),
            cx.observe(&ui, |_, _, cx| cx.notify()),
            cx.observe_in(&ui, window, |this, _, window, cx| {
                this.sync_command_bar(window, cx)
            }),
            // A view that goes takes what had the focus in it with it (a Trace row opened
            // with Enter): the window keeps the keyboard, as a page's body does.
            cx.observe_in(&ui, window, |this, ui, window, cx| {
                let view = ui.read(cx).view;
                if view != this.shown_view {
                    this.shown_view = view;
                    refocus_when_gone(this.focus.clone(), window);
                }
            }),
            // What the stores report goes to the one toast (`useUi.showToast`).
            cx.subscribe(&app, |this, _, event: &AppEvent, cx| match event {
                AppEvent::Toast(message) => {
                    let message = message.clone();
                    this.ui.update(cx, |ui, cx| ui.show_toast(message, cx));
                }
            }),
        ];
        let split = |options: SplitterOptions, cx: &mut Context<Self>| {
            cx.new(|cx| SplitterState::new(options, cx))
        };
        let sources = split(
            SplitterOptions::new(Direction::Row, Fixed::First, 228., "sources")
                .min(160.)
                .max(420.)
                .min_other(640.),
            cx,
        );
        // In a small window the table keeps `min_other`, and the inspector gives way.
        let inspector_right = split(
            SplitterOptions::new(Direction::Row, Fixed::Second, 416., "inspector-right")
                .min(300.)
                .min_other(380.),
            cx,
        );
        let inspector_bottom = split(
            SplitterOptions::new(Direction::Column, Fixed::Second, 380., "inspector-bottom")
                .min(160.)
                .min_other(120.),
            cx,
        );
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let find_row = {
            let (ui, flows, focus) = (ui.clone(), flows.clone(), focus.clone());
            cx.new(|cx| FindRow::new(ui, flows, focus, window, cx))
        };
        Self {
            find_row,
            focus,
            top_bar: cx.new(|cx| TopBar::new(ui.clone(), app.clone(), cx)),
            flow_table: cx.new(|cx| FlowTable::new(app.clone(), flows.clone(), ui.clone(), cx)),
            sources_view: cx.new(|cx| {
                Sources::new(
                    app.clone(),
                    flows.clone(),
                    ui.clone(),
                    devices.clone(),
                    window,
                    cx,
                )
            }),
            devices,
            app,
            flows,
            ui,
            sources,
            inspector_right,
            inspector_bottom,
            command_bar: None,
            shown_view: View::Capture,
            _menu_bar: menu_bar,
            _subscriptions,
        }
    }

    fn stores(&self) -> Stores {
        Stores::new(&self.ui, &self.app, &self.flows)
    }

    /// Makes the command bar when it opens and drops it when it closes. The focus goes
    /// back to where it was, unless what the bar ran put it somewhere else (the find
    /// row's field).
    fn sync_command_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.ui.read(cx).command_open;
        match (open, self.command_bar.is_some()) {
            (true, false) => {
                let (stores, devices) = (self.stores(), self.devices.clone());
                self.command_bar = Some(cx.new(|cx| CommandBar::new(&stores, devices, window, cx)));
            }
            (false, true) => {
                let Some(bar) = self.command_bar.take() else {
                    return;
                };
                let (field, before) = {
                    let bar = bar.read(cx);
                    (bar.field_focus(cx), bar.before.clone())
                };
                if field.is_focused(window) {
                    window.focus(before.as_ref().unwrap_or(&self.focus), cx);
                    // What the bar ran may have taken that element off the screen (a jump
                    // closes the find row): then the window keeps the keyboard, as a
                    // web page's body does when the focused input goes.
                    refocus_when_gone(self.focus.clone(), window);
                }
            }
            _ => {}
        }
    }

    /// ⌥S, ⌥R, ⌥W, ⌥D: a verb for the focused flow. Only where flows are listed (the
    /// binding's context); flows and trace lines share one id sequence, and only a flow
    /// has these verbs.
    fn flow_verb(&mut self, verb: FlowVerb, cx: &mut Context<Self>) {
        let ui = self.ui.read(cx);
        if ui.dialog.is_some() || ui.command_open {
            return;
        }
        let Some(flow) = ui
            .focused_id
            .and_then(|id| self.flows.read(cx).by_id.get(&id).cloned())
        else {
            return;
        };
        run_flow_verb(verb, &flow, &self.ui, cx);
    }

    /// ⌘K.
    fn toggle_command_bar(&mut self, _: &ToggleCommandBar, _: &mut Window, cx: &mut Context<Self>) {
        self.ui.update(cx, |ui, cx| {
            if ui.dialog.is_none() {
                ui.set_command_open(!ui.command_open, cx);
            }
        });
    }

    /// ⌘F: the trace's filter field is always there; the find row has to be shown first.
    ///
    /// ⌘F itself never reaches here from inside a code view: its binding there is the
    /// view's own (`Window && !CodeView` here). So `Find` arriving with the focus in a
    /// code view is Edit ▸ Find…, which menu.ts plays back as ⌘F to the focused element:
    /// it is played back here too, and the code view's binding takes it.
    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if replay_in_code_view(window, cx) {
            return;
        }
        self.ui.update(cx, |ui, cx| {
            if ui.command_open {
                return;
            }
            if ui.view == View::Capture {
                ui.set_find_open(true, cx);
            }
            ui.focus_filter_text(cx);
        });
    }

    /// ⌘⌫, outside a field (the binding's `!Input`).
    fn clear_flows(&mut self, _: &ClearFlows, _: &mut Window, cx: &mut Context<Self>) {
        if !self.ui.read(cx).command_open {
            bridge::host(cx).clear_flows(None);
        }
    }

    fn open_settings(&mut self, _: &OpenSettings, _: &mut Window, cx: &mut Context<Self>) {
        self.ui.update(cx, |ui, cx| {
            if !ui.command_open && ui.dialog.is_none() {
                ui.open_connect(Some(ConnectPart::Settings), cx);
            }
        });
    }

    /// Esc, one step back at a time (ARCHITECTURE.md §6). What is deeper has had its
    /// turn: an open menu closed itself, the command bar and the find row consume it, a
    /// code editor stops it. What reaches the window is a field that had nothing of its
    /// own to close, or no field at all.
    fn back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        let (dialog, command_open, view) = {
            let ui = self.ui.read(cx);
            (ui.dialog, ui.command_open, ui.view)
        };
        // The dialog handles its own Escape.
        if dialog.is_some() {
            return;
        }
        // The command bar has the keyboard and steps back itself; Escape gets here only
        // when the focus is somewhere else.
        if command_open {
            return;
        }
        // A select counts as typing too (App.tsx `isTyping`): gpui-component's keeps the
        // focus on its trigger after a choice, and a closed one passes Escape on.
        let typing = window
            .context_stack()
            .iter()
            .any(|context| context.contains("Input") || context.contains("Select"));
        if typing {
            // First out of the field; the next Escape leaves the view.
            window.focus(&self.focus, cx);
        } else if view != View::Capture {
            self.ui.update(cx, |ui, cx| ui.set_view(View::Capture, cx));
        }
    }

    fn menu_command(&mut self, action: &MenuCommand, _: &mut Window, cx: &mut Context<Self>) {
        menu::choose(&action.id, &self.stores(), cx);
    }

    /// The About item: Tauri's standard panel showed the name and the version.
    fn about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        let version = format!("Version {}", bridge::host(cx).get_app_version());
        // The answer does not matter: OK only closes it.
        drop(window.prompt(PromptLevel::Info, "Proxyboy", Some(&version), &["OK"], cx));
    }

    /// `useListHints` and the keys of Capture.
    fn capture_hints(&self, cx: &Context<Self>) -> Vec<Hint> {
        let ui = self.ui.clone();
        let mut hints = vec![
            hint("⌘K", "command", {
                let ui = ui.clone();
                move |_, cx| ui.update(cx, |ui, cx| ui.set_command_open(true, cx))
            }),
            hint("⌘F", "find", move |_, cx| {
                ui.update(cx, |ui, cx| {
                    if ui.view == View::Capture {
                        ui.set_find_open(true, cx);
                    }
                    ui.focus_filter_text(cx);
                })
            }),
        ];
        let capturing = self
            .app
            .read(cx)
            .status
            .as_ref()
            .map(|status| status.engine.capturing);
        if let Some(capturing) = capturing {
            let app = self.app.clone();
            hints.push(hint(
                "space",
                if capturing { "pause" } else { "resume" },
                move |_, cx| app.update(cx, |app, cx| app.set_capturing(!capturing, cx)),
            ));
        }
        hints.push(hint("⌘⌫", "clear", |_, cx| {
            bridge::host(cx).clear_flows(None)
        }));
        hints
    }

    /// `Capture` of App.tsx: what is live, the sources, the flows and the one selected.
    fn capture(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inspector = {
            let ui = self.ui.read(cx);
            (ui.detail_layout != DetailLayout::Hidden && !ui.detail_closed)
                .then_some(ui.detail_layout)
        }
        .map(|layout| {
            Inspector::view(
                &self.app,
                &self.flows,
                &self.ui,
                &self.devices,
                &self.focus,
                layout,
                window,
                cx,
            )
        });
        let ui = self.ui.read(cx);
        let flows = self.flows.read(cx);
        let total = flows.order.len();
        // The flows the filters leave, as the table counts them.
        let shown = self.flow_table.read(cx).visible_len();
        let lines = flows.trace_lines.len();
        let selected = ui.selected().len();
        let counts = format!(
            "{}{} · {} · kept in memory until you quit",
            if selected > 1 {
                format!("{selected} selected · ")
            } else {
                String::new()
            },
            if shown == total {
                plural(total, "flow")
            } else {
                format!("{shown} of {}", plural(total, "flow"))
            },
            plural(lines, "trace line"),
        );

        let table = self.flow_table.clone();
        let work = match ui.detail_layout {
            DetailLayout::Hidden => table.into_any_element(),
            layout => {
                let state = if layout == DetailLayout::Right {
                    &self.inspector_right
                } else {
                    &self.inspector_bottom
                };
                // Closed, the table stays where it is in the tree: it keeps its scroll
                // position and sort.
                splitter(state)
                    .first(Some(table))
                    .second(inspector)
                    .into_any_element()
            }
        };
        let sources = ui.sources_visible.then(|| self.sources_view.clone());

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(live_rules_strip(&self.app, &self.ui))
            .child(self.find_row.clone())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(splitter(&self.sources).first(sources).second(Some(work))),
            )
            .child(
                status_bar(&self.ui, &self.app)
                    .hints(self.capture_hints(cx))
                    .follow()
                    .child(counts),
            )
    }
}

/// Once the next frame is drawn, gives the focus to `fallback` if what had it is no longer
/// on screen (or was dropped). A key goes to the focused element's place in the tree;
/// with none, gpui dispatches from the root, above the frame's `Window` context, and
/// ⌘K, ⌘F and Esc would find no binding.
pub(crate) fn refocus_when_gone(fallback: FocusHandle, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        window.on_next_frame(move |window, cx| {
            let gone = window
                .focused(cx)
                .is_none_or(|focused| !focused.is_rendered(window));
            if gone {
                window.focus(&fallback, cx);
            }
        });
    });
}

/// Whether the focus rests on the window itself (where Esc leaves a field to) or on
/// nothing: not on a control of the frame such as the top bar's, which are tab stops.
/// A screen that keeps the keyboard takes it back then, as focus rests on the page in
/// the web UI.
pub(crate) fn focus_rests_on_frame(window: &Window, cx: &gpui::App) -> bool {
    let Some(focused) = window.focused(cx) else {
        return true;
    };
    let on_frame = window
        .context_stack()
        .last()
        .is_some_and(|context| context.contains("Window"));
    on_frame && !focused.tab_stop
}

/// Plays ⌘F back to the focused element when it is in a code view; false elsewhere.
fn replay_in_code_view(window: &mut Window, cx: &mut gpui::App) -> bool {
    let in_code_view = window
        .context_stack()
        .iter()
        .any(|context| context.contains("CodeView"));
    if in_code_view {
        let os = cx.platform_info().os;
        window.defer(cx, move |window, cx| {
            if let Ok(keystroke) = Keystroke::parse_with_os("secondary-f", os) {
                window.dispatch_keystroke(keystroke, cx);
            }
        });
    }
    in_code_view
}

const fn plural_s(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

fn plural(count: usize, one: &str) -> String {
    format!("{count} {one}{}", plural_s(count))
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let ui = self.ui.read(cx);
        let view = ui.view;
        let toast_message = ui.toast.clone();
        let dialog = ui.dialog;
        // The view is part of the window's context, so the keys that belong to capture
        // and Trace (the ⌥ verbs) apply wherever the focus is on them.
        let context = match view {
            View::Capture => "Window Capture",
            View::Trace => "Window Trace",
            _ => "Window",
        };

        div()
            .id("frame")
            .key_context(KeyContext::parse(context).expect("a valid key context"))
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_command_bar))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::clear_flows))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::back))
            .on_action(cx.listener(Self::menu_command))
            .on_action(cx.listener(Self::about))
            .on_action(cx.listener(|this, _: &MockFlow, _, cx| this.flow_verb(FlowVerb::Mock, cx)))
            .on_action(
                cx.listener(|this, _: &RedirectFlow, _, cx| this.flow_verb(FlowVerb::Redirect, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ScriptFlow, _, cx| this.flow_verb(FlowVerb::Script, cx)),
            )
            .on_action(cx.listener(|this, _: &DiffFlow, _, cx| this.flow_verb(FlowVerb::Diff, cx)))
            // ⌘N and ⌘S belong to the rule screens and Connect, which take them while the
            // focus is in them. From elsewhere (the top bar, the menu) they reach a rule
            // screen or Connect here; on other views they do nothing, and their menu items stay
            // enabled as in the Tauri app.
            .on_action(move |_: &NewRule, _, cx| {
                if matches!(view, View::Rule(_)) {
                    rules::screen::new_rule_from_window(cx)
                }
            })
            .on_action(move |_: &Save, window, cx| match view {
                View::Rule(_) => rules::screen::save_from_window(cx),
                View::Connect => crate::screens::connect::save_from_window(window, cx),
                _ => {}
            })
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.fg)
            .font_family(assets::SANS)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(13.))
            .line_height(gpui::relative(1.35))
            .child(self.top_bar.clone())
            .map(|this| match view {
                View::Capture => this.child(self.capture(window, cx)),
                View::Diff => this.child(crate::screens::diff::DiffScreen::view(
                    &self.ui,
                    &self.app,
                    &self.flows,
                    window,
                    cx,
                )),
                View::Connect => this.child(crate::screens::connect::screen(
                    &self.app, &self.ui, window, cx,
                )),
                View::Trace => this.child(crate::screens::trace::screen(
                    &self.app,
                    &self.flows,
                    &self.ui,
                    &self.devices,
                    window,
                    cx,
                )),
                // The rule tools: each line is replaced by the tool's own screen (WP14
                // Mocks, WP15 Redirects, WP16 Scripting, WP17 Exposed ports).
                View::Rule(RuleToolView::Mock) => {
                    this.child(crate::screens::mock::screen(&self.stores(), window, cx))
                }
                View::Rule(RuleToolView::Redirect) => {
                    this.child(crate::screens::redirect::screen(&self.stores(), window, cx))
                }
                View::Rule(RuleToolView::Script) => {
                    this.child(crate::screens::script::screen(&self.stores(), window, cx))
                }
                View::Rule(RuleToolView::Expose) => this.child(crate::screens::expose::screen(
                    &self.stores(),
                    &self.devices,
                    window,
                    cx,
                )),
            })
            .children(self.command_bar.clone())
            // App.tsx `Dialogs`.
            .children(crate::screens::update_dialog::dialogs(dialog, &self.ui, cx))
            .children(toast_message.map(toast))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{actions, KeyBinding, TestAppContext};

    actions!(test, [FindInPane]);

    /// The frame's `Find` and a code view that binds ⌘F to its own find box.
    struct Probe {
        root: FocusHandle,
        code: FocusHandle,
        fired: Vec<&'static str>,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .track_focus(&self.root)
                .on_action(cx.listener(|this, _: &Find, window, cx| {
                    if !replay_in_code_view(window, cx) {
                        this.fired.push("find row");
                    }
                }))
                .child(
                    div()
                        .key_context("CodeView")
                        .track_focus(&self.code)
                        .on_action(cx.listener(|this, _: &FindInPane, _, _| {
                            this.fired.push("find in pane")
                        })),
                )
        }
    }

    /// A window whose `Window` context sits below the root, as the frame does under
    /// gpui-component's `Root`, with a screen that can go away under the focus.
    struct Screens {
        root: FocusHandle,
        screen: FocusHandle,
        screen_shown: bool,
        toggles: usize,
    }

    impl Render for Screens {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .key_context("Window")
                    .track_focus(&self.root)
                    .on_action(cx.listener(|this, _: &ToggleCommandBar, _, _| this.toggles += 1))
                    .size_full()
                    .when(self.screen_shown, |this| {
                        this.child(div().track_focus(&self.screen).size(px(10.)))
                    }),
            )
        }
    }

    #[gpui::test]
    fn keys_still_work_after_the_focused_screen_goes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings)
        });
        let (view, cx) = cx.add_window_view(|_, cx| Screens {
            root: cx.focus_handle(),
            screen: cx.focus_handle(),
            screen_shown: true,
            toggles: 0,
        });
        let leave = |cx: &mut gpui::VisualTestContext, refocus: bool| {
            view.update_in(cx, |this, window, cx| {
                this.screen_shown = true;
                window.focus(&this.screen, cx);
                cx.notify();
            });
            cx.run_until_parked();
            // Enter on a Trace row: the view goes, and the row's list with it.
            view.update_in(cx, |this, window, cx| {
                this.screen_shown = false;
                this.toggles = 0;
                if refocus {
                    refocus_when_gone(this.root.clone(), window);
                }
                cx.notify();
            });
            cx.run_until_parked();
            // Tests have no frame loop: the two frames the restore waits for.
            for _ in 0..2 {
                view.update_in(cx, |_, window, cx| window.simulate_next_frame(cx));
                cx.run_until_parked();
            }
            cx.simulate_keystrokes("cmd-k");
            view.read_with(cx, |this, _| this.toggles)
        };
        // The bug: with the focus on nothing on screen, ⌘K finds no binding.
        assert_eq!(leave(cx, false), 0);
        assert_eq!(leave(cx, true), 1);
    }

    #[gpui::test]
    fn edit_find_is_the_code_views_own_find_inside_one(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut bindings = crate::actions::bindings(cx);
            bindings.push(KeyBinding::new("cmd-f", FindInPane, Some("CodeView")));
            bindings.push(KeyBinding::new("ctrl-f", FindInPane, Some("CodeView")));
            cx.bind_keys(bindings)
        });
        let window = cx.add_window(|_, cx| Probe {
            root: cx.focus_handle(),
            code: cx.focus_handle(),
            fired: Vec::new(),
        });
        // What the menu item does: `Find`, dispatched to where the focus is.
        let choose = |cx: &mut TestAppContext, focus: fn(&Probe) -> &FocusHandle| {
            window
                .update(cx, |probe, window, cx| {
                    probe.fired.clear();
                    let handle = focus(probe).clone();
                    window.focus(&handle, cx);
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(Find), cx)
                })
                .unwrap();
            cx.run_until_parked();
            window
                .read_with(cx, |probe, _| probe.fired.clone())
                .unwrap()
        };
        assert_eq!(choose(cx, |p| &p.code), ["find in pane"]);
        assert_eq!(choose(cx, |p| &p.root), ["find row"]);
    }
}
