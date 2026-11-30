//! Connect: ported from `src/features/connect/ConnectScreen.tsx`, with the effects of
//! `useDevices.ts` and `useSettingsDraft.ts` (the save itself) and `useLeaveGuard.ts` of
//! the rules feature. How to point this Mac, phones, simulators and AI agents at
//! Proxyboy, and the settings. The cards act at once; the settings apply on Save.
//!
//! The screen is built when Connect is shown and dropped when it is left
//! (`screen`), as React mounts it. The cards are in `cards.rs`, the settings groups in
//! `settings.rs`.

mod cards;
mod devices;
mod draft;
mod parts;
mod settings;

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    div, point, prelude::*, px, AnyWindowHandle, App, Context, DragMoveEvent, Entity, EntityId,
    FocusHandle, Focusable as _, FontWeight, Global, Pixels, ScrollHandle, Subscription, Task,
    Window,
};
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui_component::select::{SelectEvent, SelectState};
use proxyboy_host::mcp::McpPrefs;
use proxyboy_host::system::{adb::AndroidDevice, simctl::IosSimulator};
use proxyboy_host::update::UpdatePrefs;
use proxyboy_host::CaInfo;

use crate::actions::Save;
use crate::bridge;
use crate::model::app::AppModel;
use crate::model::ui::{ConnectPart, LeaveGuard, Proceed, Ui, View};
use crate::model::update::UpdateModel;
use crate::theme::{choice::parse_theme_choice, ActiveTokens as _, AppTheme, THEMES};
use crate::views::status_bar::{hint, status_bar};
use crate::widgets::reveal::reveal_scope;
use crate::widgets::select::{select_state, Options, SelectOption};
use crate::widgets::text_input::input_state;
use proxyboy_logic::platform::OS;

use crate::screens::rules::unsaved_bar::{unsaved_bar, Choice};
use devices::Listed;
use draft::{agents_port, changes, digits, engine_of, saved_form, shown, Changes, SettingsForm};
use parts::{BoundsCell, SkipResize};
use settings::CheckState;

/// The screen for `View::Connect`: kept while Connect is painted frame after frame, made
/// anew when it is shown again (React mounts `ConnectScreen` with the view).
pub fn screen(
    app: &Entity<AppModel>,
    ui: &Entity<Ui>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ConnectScreen> {
    window.use_keyed_state("connect-screen", cx, |window, cx| {
        ConnectScreen::new(app.clone(), ui.clone(), window, cx)
    })
}

/// The Connect screen on screen: what the frame hands ⌘S and the menu's Save to when
/// the focus is outside the screen's element (ConnectScreen.tsx listens on the window;
/// menu.ts plays the menu item back as the key).
#[derive(Default)]
struct ShownConnect(Option<(EntityId, SaveHandler)>);

type SaveHandler = Rc<dyn Fn(&mut Window, &mut App)>;

impl Global for ShownConnect {}

/// The frame's `Save` on Connect: the settings are saved, as ⌘S on the screen saves them.
pub fn save_from_window(window: &mut Window, cx: &mut App) {
    let handler = cx
        .try_global::<ShownConnect>()
        .and_then(|shown| shown.0.as_ref().map(|(_, handler)| handler.clone()));
    if let Some(handler) = handler {
        handler(window, cx);
    }
}

/// What a row of the Android card is doing.
#[derive(Clone, Debug, Default)]
struct RowState {
    busy: bool,
    error: Option<String>,
}

pub struct ConnectScreen {
    app: Entity<AppModel>,
    ui: Entity<Ui>,
    update: Option<Entity<UpdateModel>>,
    window: AnyWindowHandle,
    /// The screen's own focus, where the focus rests when no field or heading has it, so
    /// ⌘S reaches the screen from anywhere on it (React listens on the window).
    focus: FocusHandle,
    scroll: ScrollHandle,
    headings: Headings,
    bounds: PartBounds,
    /// The `connect_focus` last acted on, and whether the settings were loaded then: the
    /// effect of ConnectScreen.tsx runs again once Settings and Skip exist.
    focused: Option<(u64, bool)>,

    ca: Option<CaInfo>,
    ca_error: Option<String>,
    trusting: bool,
    switching: bool,
    mac_error: Option<String>,
    /// "Install the proxyboy command" is linking.
    installing_cli: bool,
    /// Why the last install failed: kept on the card, with the command to run instead.
    cli_error: Option<String>,

    android: Listed<AndroidDevice>,
    android_rows: HashMap<String, RowState>,
    /// The device whose "Proxy set" button the pointer is on: it offers "Clear proxy".
    proxy_hover: Option<String>,
    ios: Listed<IosSimulator>,
    /// The simulator a certificate is being installed on.
    ios_busy: Option<String>,
    ios_error: Option<String>,

    agents_busy: bool,
    agents_error: Option<String>,

    /// None while nothing is edited, so what is saved elsewhere (a `skip` command, an
    /// agent) shows up at once instead of being hidden behind an old copy.
    draft: Option<SettingsForm>,
    saving: bool,
    /// Why the last save did not go through, or what failed after it.
    draft_error: Option<String>,
    /// Whether this screen holds the leave guard (while the draft is dirty).
    guarded: bool,
    /// What would leave the screen, waiting for the unsaved settings to be settled.
    pending: Option<Proceed>,
    save_focus: FocusHandle,

    inputs: Inputs,
    check: CheckState,
    /// Where the skip list's field is, and the height it was dragged to (`resize-y`).
    skip_box: BoundsCell,
    skip_height: Option<Pixels>,
    _subscriptions: Vec<Subscription>,
}

struct Headings {
    mac: FocusHandle,
    android: FocusHandle,
    ios: FocusHandle,
    agents: FocusHandle,
    settings: FocusHandle,
}

#[derive(Default)]
struct PartBounds {
    mac: BoundsCell,
    android: BoundsCell,
    ios: BoundsCell,
    agents: BoundsCell,
    settings: BoundsCell,
    skip: BoundsCell,
}

struct Inputs {
    port: Entity<InputState>,
    max_flows: Entity<InputState>,
    mcp_port: Entity<InputState>,
    endpoint: Entity<InputState>,
    skip: Entity<TextareaState>,
    theme: Entity<SelectState<Options>>,
}

/// The theme picker's options: the themes, then the system's.
fn theme_options() -> Options {
    THEMES
        .iter()
        .map(|theme| SelectOption::new(theme.key, theme.label))
        .chain([SelectOption::new("system", format!("Match {OS}"))])
        .collect()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl ConnectScreen {
    fn new(
        app: Entity<AppModel>,
        ui: Entity<Ui>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let update = UpdateModel::global(cx);
        let choice = cx.global::<AppTheme>().choice;
        let inputs = Inputs {
            port: cx.new(|cx| input_state("", window, cx)),
            max_flows: cx.new(|cx| input_state("", window, cx)),
            mcp_port: cx.new(|cx| input_state(draft::DEFAULT_MCP_PORT.to_string(), window, cx)),
            endpoint: cx.new(|cx| input_state("built-in address", window, cx)),
            skip: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(4)
                    .placeholder("*.apple.com")
            }),
            theme: cx.new(|cx| select_state(theme_options(), choice.key(), window, cx)),
        };
        let focus = cx.focus_handle();

        let mut subscriptions = vec![
            cx.observe_in(&app, window, |this, _, window, cx| this.refresh(window, cx)),
            cx.observe_in(&ui, window, |_, _, _, cx| cx.notify()),
            cx.observe_global_in::<AppTheme>(window, |this, window, cx| {
                let choice = cx.global::<AppTheme>().choice;
                this.inputs.theme.update(cx, |select, cx| {
                    select.set_selected_value(&choice.key().into(), window, cx)
                });
            }),
            cx.subscribe_in(
                &inputs.theme,
                window,
                |_, _, event: &SelectEvent<Options>, _, cx| {
                    let SelectEvent::Confirm(Some(value)) = event else {
                        return;
                    };
                    if let Some(choice) = parse_theme_choice(Some(value.as_ref())) {
                        crate::model::ui::set_theme(choice, cx);
                    }
                },
            ),
            number_field(&inputs.port, window, cx, |form, n| form.port = n),
            number_field(&inputs.max_flows, window, cx, |form, n| form.max_flows = n),
            number_field(&inputs.mcp_port, window, cx, |form, n| form.mcp_port = n),
            cx.subscribe_in(
                &inputs.endpoint,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        this.edit(|form| form.endpoint = value, window, cx);
                        // The answer shown belongs to the address that was checked.
                        this.check = CheckState::Idle;
                    }
                },
            ),
            cx.subscribe_in(
                &inputs.skip,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let value = input.read(cx).value().to_string();
                        this.edit(|form| form.skip = value, window, cx);
                    }
                },
            ),
            // Out of a field with Esc the focus goes to the window; it comes back to the
            // screen, as it would rest on the page in the web UI.
            cx.on_focus_out(&focus, window, |this, _, window, cx| {
                if crate::views::frame::focus_rests_on_frame(window, cx) {
                    window.focus(&this.focus, cx);
                }
            }),
            // Gone while holding the guard (left by other means than the guard): let go.
            cx.on_release(|this, cx| {
                if this.guarded {
                    this.ui.update(cx, |ui, cx| ui.set_leave_guard(None, cx));
                }
            }),
        ];
        if let Some(update) = &update {
            subscriptions.push(cx.observe_in(update, window, |this, _, window, cx| {
                this.refresh(window, cx)
            }));
        }
        // ⌘S and the menu's Save with the focus outside the screen's element come here
        // through the frame.
        let shown = cx.entity_id();
        let weak = cx.weak_entity();
        cx.set_global(ShownConnect(Some((
            shown,
            Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |this, cx| this.save_action(&Save, window, cx));
            }),
        ))));
        subscriptions.push(cx.on_release(move |_, cx| {
            if cx
                .try_global::<ShownConnect>()
                .is_some_and(|connect| connect.0.as_ref().is_some_and(|(id, _)| *id == shown))
            {
                cx.set_global(ShownConnect(None));
            }
        }));

        let mut this = Self {
            app,
            ui,
            update,
            window: window.window_handle(),
            focus,
            scroll: ScrollHandle::new(),
            headings: Headings {
                mac: cx.focus_handle(),
                android: cx.focus_handle(),
                ios: cx.focus_handle(),
                agents: cx.focus_handle(),
                settings: cx.focus_handle(),
            },
            bounds: PartBounds::default(),
            focused: None,
            ca: None,
            ca_error: None,
            trusting: false,
            switching: false,
            mac_error: None,
            installing_cli: false,
            cli_error: None,
            android: Listed::asking(),
            android_rows: HashMap::new(),
            proxy_hover: None,
            ios: Listed::asking(),
            ios_busy: None,
            ios_error: None,
            agents_busy: false,
            agents_error: None,
            draft: None,
            saving: false,
            draft_error: None,
            guarded: false,
            pending: None,
            save_focus: cx.focus_handle(),
            inputs,
            check: CheckState::Idle,
            skip_box: BoundsCell::default(),
            skip_height: None,
            _subscriptions: subscriptions,
        };
        this.load_ca(cx);
        this.refresh_android(cx);
        this.refresh_ios(cx);
        this.refresh(window, cx);
        this
    }

    // ------------------------------------------------------------ the settings draft

    fn update_prefs(&self, cx: &App) -> Option<UpdatePrefs> {
        self.update
            .as_ref()
            .and_then(|update| update.read(cx).prefs.clone())
    }

    fn saved(&self, cx: &App) -> Option<SettingsForm> {
        let app = self.app.read(cx);
        saved_form(
            app.settings.as_ref(),
            self.update_prefs(cx).as_ref(),
            app.mcp.as_ref(),
        )
    }

    /// The draft while there is one, else what is saved. None until the settings are
    /// loaded.
    fn form(&self, cx: &App) -> Option<SettingsForm> {
        self.draft.clone().or_else(|| self.saved(cx))
    }

    fn changes(&self, cx: &App) -> Changes {
        let app = self.app.read(cx);
        changes(
            self.draft.as_ref(),
            app.settings.as_ref(),
            self.update_prefs(cx).as_ref(),
            app.mcp.as_ref(),
        )
    }

    fn edit(
        &mut self,
        patch: impl FnOnce(&mut SettingsForm),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.draft_error = None;
        self.draft = self.form(cx).map(|mut form| {
            patch(&mut form);
            form
        });
        self.refresh(window, cx);
    }

    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = None;
        self.draft_error = None;
        self.refresh(window, cx);
    }

    /// Resolves to whether everything was saved and the screen may be left.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let (Some(draft), Some(settings)) =
            (self.draft.clone(), self.app.read(cx).settings.clone())
        else {
            return Task::ready(true);
        };
        let changed = self.changes(cx);
        let mcp = self.app.read(cx).mcp.clone();
        let (app, update) = (self.app.clone(), self.update.clone());
        self.saving = true;
        self.draft_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // The error, and whether the draft is done with even so.
            let saved: Result<(), (String, bool)> = async {
                // Update preferences have their own file; saving them leaves the proxy alone.
                if changed.update {
                    if let Some(update) = &update {
                        let prefs = UpdatePrefs {
                            endpoint: draft.endpoint.trim().to_string(),
                            auto_check: draft.auto_check,
                        };
                        let saved = update.update(cx, |update, cx| update.save_prefs(prefs, cx));
                        saved.await.map_err(|error| (error, false))?;
                    }
                }
                if changed.engine {
                    let next = engine_of(&draft, &settings);
                    let saved = app.update(cx, |app, cx| app.save_settings(next.clone(), cx));
                    saved.await;
                    // save_settings reports its own failure in a toast and keeps the
                    // settings it had.
                    if app.read_with(cx, |app, _| app.settings.as_ref() != Some(&next)) {
                        return Err(("The engine settings were not saved.".to_string(), false));
                    }
                }
                // After the proxy, so a port the proxy just gave up is free for the agents'
                // endpoint. An endpoint that failed to start is tried again, as the old
                // settings did on Save.
                if changed.mcp || mcp.as_ref().is_some_and(|mcp| mcp.error.is_some()) {
                    let prefs = McpPrefs {
                        enabled: mcp.as_ref().is_some_and(|mcp| mcp.enabled),
                        port: agents_port(draft.mcp_port),
                    };
                    let saved = app.update(cx, |app, cx| app.save_mcp_prefs(prefs, cx));
                    let status = saved.await.map_err(|error| (error, false))?;
                    if let Some(error) = status.error {
                        // Saved, but agents cannot connect: stay, so that is seen.
                        return Err((format!("AI agents: {error}"), true));
                    }
                }
                Ok(())
            }
            .await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                let ok = match saved {
                    Ok(()) => {
                        this.draft = None;
                        true
                    }
                    Err((error, done)) => {
                        if done {
                            this.draft = None;
                        }
                        this.draft_error = Some(error);
                        false
                    }
                };
                this.refresh(window, cx);
                ok
            })
            .unwrap_or(false)
        })
    }

    /// ⌘S saves the settings from anywhere on the screen.
    fn save_action(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        let ui = self.ui.read(cx);
        if ui.dialog.is_some() || ui.command_open {
            return;
        }
        if self.changes(cx).dirty() {
            self.save(window, cx).detach();
        }
    }

    /// After anything the form depends on changed: the fields show the form, and the
    /// leave guard is held exactly while the draft is dirty.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_inputs(window, cx);
        let dirty = self.changes(cx).dirty();
        if dirty != self.guarded {
            self.guarded = dirty;
            let guard: Option<LeaveGuard> = dirty.then(|| {
                let this = cx.weak_entity();
                Rc::new(move |proceed: Proceed, cx: &mut App| {
                    let Ok((window, save)) = this.update(cx, |this, cx| {
                        this.pending = Some(proceed);
                        cx.notify();
                        (this.window, this.save_focus.clone())
                    }) else {
                        return;
                    };
                    let _ = window.update(cx, |_, window, cx| window.focus(&save, cx));
                }) as LeaveGuard
            });
            self.ui.update(cx, |ui, cx| ui.set_leave_guard(guard, cx));
        }
        cx.notify();
    }

    /// The fields are controlled, as in React: each shows the form's value.
    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = self.form(cx);
        let mcp_port = form.as_ref().map_or_else(
            || {
                self.app
                    .read(cx)
                    .mcp
                    .as_ref()
                    .map_or(draft::DEFAULT_MCP_PORT, |mcp| mcp.port)
                    .into()
            },
            |form| form.mcp_port,
        );
        set_if_changed(&self.inputs.mcp_port, shown(mcp_port), window, cx);
        let Some(form) = form else { return };
        set_if_changed(&self.inputs.port, shown(form.port), window, cx);
        set_if_changed(&self.inputs.max_flows, shown(form.max_flows), window, cx);
        set_if_changed(&self.inputs.endpoint, form.endpoint, window, cx);
        if self.inputs.skip.read(cx).value() != form.skip {
            self.inputs
                .skip
                .update(cx, |input, cx| input.set_value(form.skip, window, cx));
        }
    }

    /// `useLeaveGuard`'s `settle`: goes on with what was waiting, or stays.
    fn settle(&mut self, leave: bool, cx: &mut Context<Self>) {
        let act = self.pending.take();
        cx.notify();
        if leave {
            if let Some(act) = act {
                act(cx);
            }
        }
    }

    fn on_choice(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::Stay => self.settle(false, cx),
            Choice::Discard => {
                self.discard(window, cx);
                self.settle(true, cx);
            }
            Choice::Save => {
                let saved = self.save(window, cx);
                cx.spawn(async move |this, cx| {
                    let ok = saved.await;
                    let _ = this.update(cx, |this, cx| this.settle(ok, cx));
                })
                .detach();
            }
        }
    }

    // ------------------------------------------------------------ focus on a part

    /// Brings the part asked for into view and focus, when asked and on arrival.
    fn take_focus_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.ui.read(cx).connect_focus;
        let loaded = self.form(cx).is_some();
        if self.focused == Some((focus.seq, loaded)) {
            return;
        }
        self.focused = Some((focus.seq, loaded));
        let Some(part) = focus.part else {
            if !self.focus.contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
            return;
        };
        // After this frame is painted, when the part's place is known.
        cx.on_next_frame(window, move |this, window, cx| {
            this.bring_into_view(part, window, cx)
        });
    }

    fn bring_into_view(&mut self, part: ConnectPart, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = self.form(cx).is_some();
        let (bounds, focus) = match part {
            ConnectPart::Mac => (&self.bounds.mac, Some(self.headings.mac.clone())),
            ConnectPart::Android => (&self.bounds.android, Some(self.headings.android.clone())),
            ConnectPart::Ios => (&self.bounds.ios, Some(self.headings.ios.clone())),
            ConnectPart::Agents => (&self.bounds.agents, Some(self.headings.agents.clone())),
            ConnectPart::Settings => (&self.bounds.settings, Some(self.headings.settings.clone())),
            // Settings and Skip exist once the settings are loaded.
            ConnectPart::Skip if loaded => (
                &self.bounds.skip,
                Some(self.inputs.skip.read(cx).focus_handle(cx)),
            ),
            ConnectPart::Skip => return,
        };
        let target = bounds.get();
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset();
        let max = self.scroll.max_offset();
        // `scroll-mt-5`: the part's top 20px below the top of the screen.
        let top: Pixels = target.origin.y - viewport.origin.y - offset.y - px(20.);
        let top = top.clamp(px(0.), max.y.max(px(0.)));
        self.scroll.set_offset(point(offset.x, -top));
        if let Some(focus) = focus {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------ the host

    fn load_ca(&mut self, cx: &mut Context<Self>) {
        let info = bridge::host(cx).get_ca_info();
        cx.spawn(async move |this, cx| {
            let info = info.await;
            let _ = this.update(cx, |this, cx| {
                match info {
                    Ok(ca) => this.ca = Some(ca),
                    Err(error) => this.ca_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_android(&mut self, cx: &mut Context<Self>) {
        self.android.busy = true;
        cx.notify();
        let list = bridge::host(cx).list_android_devices();
        cx.spawn(async move |this, cx| {
            let list = list.await;
            let _ = this.update(cx, |this, cx| {
                this.set_android(Listed::answered(list));
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_ios(&mut self, cx: &mut Context<Self>) {
        self.ios.busy = true;
        cx.notify();
        let list = bridge::host(cx).list_ios_simulators();
        cx.spawn(async move |this, cx| {
            let list = list.await;
            let _ = this.update(cx, |this, cx| {
                this.ios = Listed::answered(list);
                cx.notify();
            });
        })
        .detach();
    }

    /// A new list of devices. A row's state goes with its device, as each `AndroidRow` had
    /// its own.
    fn set_android(&mut self, android: Listed<AndroidDevice>) {
        let listed = android.list.as_deref().unwrap_or_default();
        self.android_rows
            .retain(|serial, _| listed.iter().any(|device| &device.serial == serial));
        self.android = android;
    }

    fn toast(&self, message: impl Into<gpui::SharedString>, cx: &mut App) {
        let message = message.into();
        self.ui.update(cx, |ui, cx| ui.show_toast(message, cx));
    }

    /// Where the status bar's sentence comes from.
    fn summary(&self, cx: &App) -> String {
        let set_up = self.android.list.as_ref().map_or(0, |list| {
            list.iter()
                .filter(|device| device.state == "device" && !device.proxy.is_empty())
                .count()
        }) + self.ios.list.as_ref().map_or(0, |list| {
            list.iter()
                .filter(|sim| devices::installed(cx, &sim.udid))
                .count()
        });
        let system_proxy = self
            .app
            .read(cx)
            .status
            .as_ref()
            .is_some_and(|status| status.system_proxy_enabled);
        let set_up = format!("{} set up", plural(set_up, "device", "devices"));
        [
            self.ca.as_ref().map(|ca| {
                if ca.trusted_on_mac {
                    "certificate trusted"
                } else {
                    "certificate not trusted"
                }
                .to_string()
            }),
            // When it is on, the status bar says so itself, in signal.
            (!system_proxy).then(|| "system proxy off".to_string()),
            Some(set_up),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }

    /// The proxy's address as a device would type it, and its port.
    fn address(&self, cx: &App) -> (String, u16) {
        let status = self
            .app
            .read(cx)
            .status
            .as_ref()
            .map(|status| &status.engine);
        let port = status.map_or(9090, |status| status.port);
        let ip = status
            .and_then(|status| status.addresses.first().cloned())
            .unwrap_or_else(|| "127.0.0.1".to_string());
        (ip, port)
    }
}

/// A number field of the form: the digits typed, shown back as React's controlled
/// `value={n || ''}` shows them.
fn number_field(
    input: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<ConnectScreen>,
    set: fn(&mut SettingsForm, u64),
) -> Subscription {
    cx.subscribe_in(
        input,
        window,
        move |this, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let n = digits(&input.read(cx).value());
                this.edit(|form| set(form, n), window, cx);
            }
        },
    )
}

fn set_if_changed(
    input: &Entity<InputState>,
    value: String,
    window: &mut Window,
    cx: &mut Context<ConnectScreen>,
) {
    if input.read(cx).value() != value {
        input.update(cx, |input, cx| input.set_value(value, window, cx));
    }
}

/// How many columns `grid-cols-[repeat(auto-fit,minmax(min(300px,100%),1fr))] gap-4`
/// makes of `width` for `items`.
fn columns(width: Pixels, items: usize) -> u16 {
    let width = f32::from(width).max(0.);
    let fit = ((width + 16.) / (300f32.min(width.max(1.)) + 16.)).floor() as usize;
    fit.clamp(1, items.max(1)) as u16
}

impl Render for ConnectScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.take_focus_request(window, cx);
        let t = cx.tokens().clone();
        let (ip, port) = self.address(cx);
        let address = format!("{ip}:{port}");
        // The screen spans the window; `px-6` on both sides.
        let cols = columns(window.viewport_size().width - px(48.), 4);
        let summary = self.summary(cx);
        let ui = self.ui.clone();

        let cards = div()
            .grid()
            .grid_cols(cols)
            .gap(px(16.))
            .child(self.mac_card(&t, cx))
            .child(self.android_card(&t, &address, port, cx))
            .child(self.ios_card(&t, &ip, port, cx))
            .child(self.agents_card(&t, cx));

        let main = div()
            .id("connect-main")
            .debug_selector(|| "connect-main".into())
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(20.))
            .px(px(24.))
            .py(px(20.))
            .child(
                // `flex flex-wrap items-baseline gap-3`
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Connect"),
                    )
                    .child(div().text_color(t.muted).child(format!(
                        "Point something at {address} and let it trust the certificate."
                    ))),
            )
            .child(cards)
            .children(self.settings_groups(&t, window, cx));

        div()
            .key_context("Connect")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::save_action))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<SkipResize>, _, cx| {
                    // `resize-y` keeps at least the field's frame.
                    let top = this.skip_box.get().origin.y;
                    this.skip_height = Some((event.event.position.y - top).max(px(40.)));
                    cx.notify();
                }),
            )
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .when(self.pending.is_some(), |this| {
                let screen = cx.weak_entity();
                this.child(div().flex_none().px(px(24.)).pt(px(20.)).child(unsaved_bar(
                    "screen",
                    &self.save_focus,
                    &t,
                    move |choice, window, cx| {
                        let _ = screen.update(cx, |this, cx| this.on_choice(choice, window, cx));
                    },
                )))
            })
            .child(reveal_scope("connect-main-reveal", &self.scroll, main))
            .child(
                status_bar(&self.ui, &self.app)
                    .hints(vec![
                        hint("⌘K", "command", {
                            let ui = ui.clone();
                            move |_, cx| ui.update(cx, |ui, cx| ui.set_command_open(true, cx))
                        }),
                        hint("⌘,", "settings", {
                            let ui = ui.clone();
                            move |_, cx| {
                                ui.update(cx, |ui, cx| {
                                    ui.open_connect(Some(ConnectPart::Settings), cx)
                                })
                            }
                        }),
                        hint("esc", "capture", move |_, cx| {
                            ui.update(cx, |ui, cx| ui.set_view(View::Capture, cx))
                        }),
                    ])
                    .child(summary),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cards_fill_columns_of_at_least_300px() {
        assert_eq!(columns(px(1392.), 4), 4);
        assert_eq!(columns(px(952.), 4), 3);
        assert_eq!(columns(px(852.), 4), 2);
        assert_eq!(columns(px(500.), 4), 1);
        assert_eq!(columns(px(200.), 4), 1);
        // auto-fit: no empty tracks.
        assert_eq!(columns(px(1392.), 3), 3);
    }

    #[test]
    fn the_theme_picker_ends_with_the_system() {
        let options = theme_options();
        assert_eq!(options.len(), 7);
        assert_eq!(options[0].label.as_ref(), "Dark");
        assert_eq!(options[6].value.as_ref(), "system");
        assert_eq!(options[6].label.as_ref(), format!("Match {OS}"));
    }

    // ------------------------------------------------------------ Save from the window

    use gpui::TestAppContext;
    use std::cell::Cell;

    /// The frame's part (views/frame.rs): the `Window` context, where ⌘S is bound and
    /// `Save` is handed on, and a top bar to have the focus.
    struct Frame {
        top_bar: FocusHandle,
    }

    impl Render for Frame {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .on_action(|_: &Save, window, cx| save_from_window(window, cx))
                .size_full()
                .child(div().id("top-bar").track_focus(&self.top_bar).h(px(20.)))
        }
    }

    #[gpui::test]
    fn the_menus_save_reaches_connect_with_the_focus_outside_it(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let saves = Rc::new(Cell::new(0));
        let (frame, cx) = cx.add_window_view(|_, cx| Frame {
            top_bar: cx.focus_handle(),
        });
        // As ConnectScreen::new registers itself.
        let counted = saves.clone();
        cx.update(|_, cx| {
            cx.set_global(ShownConnect(Some((
                frame.entity_id(),
                Rc::new(move |_: &mut Window, _: &mut App| counted.set(counted.get() + 1)),
            ))))
        });
        frame.update_in(cx, |frame, window, cx| window.focus(&frame.top_bar, cx));
        cx.run_until_parked();

        // File ▸ Save: the menu sends `Save` to the focused element.
        cx.update(|window, cx| window.dispatch_action(Box::new(Save), cx));
        cx.run_until_parked();
        assert_eq!(saves.get(), 1);

        // ⌘S there: once, not once per path.
        cx.simulate_keystrokes("cmd-s");
        cx.run_until_parked();
        assert_eq!(saves.get(), 2);

        // Connect gone: nothing to save.
        cx.update(|_, cx| cx.set_global(ShownConnect(None)));
        cx.update(|window, cx| window.dispatch_action(Box::new(Save), cx));
        cx.run_until_parked();
        assert_eq!(saves.get(), 2);
    }
}
