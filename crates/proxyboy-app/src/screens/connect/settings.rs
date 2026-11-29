//! `src/features/connect/SettingsGroups.tsx`: the settings under the cards, in three
//! groups (Engine; Skip: hosts left encrypted; Updates and look), with the heading row
//! of ConnectScreen.tsx above them (unsaved, the error, Discard and Save).

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, Focusable as _, FontWeight, SharedString, Window,
};
use proxyboy_host::update::UpdateCheck;

use super::parts::{bounds_probe, error_line, rich, BoundsCell};
use super::{columns, ConnectScreen};
use crate::assets;
use crate::model::ui::Dialog;
use crate::theme::Tokens;
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field::field;
use crate::widgets::kbd::kbd;
use crate::widgets::reveal::reveal;
use crate::widgets::select::select;
use crate::widgets::text_input::text_input;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::platform::THIS_MACHINE;

/// The answer of "Check now".
#[derive(Clone, Debug, Default)]
pub enum CheckState {
    #[default]
    Idle,
    Checking,
    Done(UpdateCheck),
    Failed(String),
}

/// A fieldset: `m-0 flex min-w-0 flex-col rounded-lg border border-line bg-panel p-4`,
/// its legend `mb-3` in the caption style, then the rows `gap`px apart.
fn group(t: &Tokens, legend: &'static str, gap: f32, probe: Option<&BoundsCell>) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .rounded(px(8.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .p(px(16.))
        .gap(px(gap))
        .children(probe.map(bounds_probe))
        // `float-left … mb-3`: a floated legend is an ordinary flex item, so its margin
        // comes on top of the group's gap.
        .child(caption(legend).mb(px(12.)))
}

impl ConnectScreen {
    /// The heading row and the groups, children of the screen's column.
    pub(super) fn settings_groups(
        &self,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let dirty = self.changes(cx).dirty();
        let header =
            div()
                .relative()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .pt(px(4.))
                .child(bounds_probe(&self.bounds.settings))
                .child(
                    div()
                        .track_focus(&self.headings.settings)
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Settings"),
                )
                .when(dirty, |this| {
                    this.child(
                        div()
                            .font_family(assets::MONO)
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child("unsaved"),
                    )
                })
                .when_some(self.draft_error.clone(), |this, error| {
                    this.child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex_basis(px(240.))
                            .child(error_line(t, error)),
                    )
                })
                .when(dirty, |this| {
                    this.child(
                        div()
                            .ml_auto()
                            .flex()
                            .gap(px(8.))
                            .child(
                                button("settings-discard")
                                    .variant(ButtonVariant::Ghost)
                                    .disabled(self.saving)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.discard(window, cx)),
                                    )
                                    .child("Discard"),
                            )
                            .child(
                                button("settings-save")
                                    .disabled(self.saving)
                                    .gap(px(7.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save(window, cx).detach()
                                    }))
                                    .child(if self.saving { "Saving…" } else { "Save" })
                                    .child(kbd("⌘S").bare()),
                            ),
                    )
                });

        let Some(form) = self.form(cx) else {
            return vec![
                header.into_any_element(),
                div()
                    .text_color(t.faint)
                    .child("Loading the settings…")
                    .into_any_element(),
            ];
        };
        let restarts = self.changes(cx).restarts;
        let cols = columns(window.viewport_size().width - px(48.), 3);

        let option = |id: &'static str,
                      checked: bool,
                      label: &'static str,
                      title: SharedString,
                      set: fn(&mut super::SettingsForm, bool),
                      cx: &mut Context<Self>| {
            // Checkbox at the body size the design gives these rows; its own is 12px.
            checkbox(id, checked)
                .label(label)
                .title(title)
                .text_size(px(13.))
                .on_change(cx.listener(move |this, checked: &bool, window, cx| {
                    let checked = *checked;
                    this.edit(|form| set(form, checked), window, cx)
                }))
        };

        let engine = group(t, "Engine", 12., None)
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(
                        field("settings-port", "Proxy port")
                            .focus(self.inputs.port.read(cx).focus_handle(cx))
                            .w(px(96.))
                            .flex_none()
                            .child(text_input(&self.inputs.port, false, false, cx).w_full()),
                    )
                    .child(
                        field("settings-max-flows", "Keep at most")
                            .focus(self.inputs.max_flows.read(cx).focus_handle(cx))
                            .flex_1()
                            .child(
                                div()
                                    .id("settings-max-flows-box")
                                    .relative()
                                    .flex()
                                    .tooltip(tooltip(
                                        "Older flows are dropped when the limit is reached",
                                    ))
                                    .child(
                                        text_input(&self.inputs.max_flows, false, false, cx)
                                            .w_full()
                                            .pr(px(56.)),
                                    )
                                    .child(
                                        // The unit after the number, as if typed with it.
                                        div()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .left(px(10.))
                                            .flex()
                                            .items_center()
                                            .font_family(assets::MONO)
                                            .text_size(px(12.))
                                            .whitespace_nowrap()
                                            .child(
                                                div()
                                                    .invisible()
                                                    .child(super::draft::shown(form.max_flows)),
                                            )
                                            .child(
                                                div().text_color(t.fg).child("\u{a0}flows"),
                                            ),
                                    ),
                            ),
                    ),
            )
            .child(option(
                "settings-allow-lan",
                form.allow_lan,
                "Allow phones and other devices on the network",
                format!(
                    "When off, only {THIS_MACHINE} can connect (emulators and simulators still can)"
                )
                .into(),
                |form, on| form.allow_lan = on,
                cx,
            ))
            .child(option(
                "settings-ignore-cert-errors",
                form.ignore_upstream_cert_errors,
                "Ignore certificate errors of servers",
                "For staging servers with self-signed certificates. Leave it off otherwise.".into(),
                |form, on| form.ignore_upstream_cert_errors = on,
                cx,
            ))
            .child(option(
                "settings-trace-lines",
                form.accept_trace_lines,
                "Accept trace lines from apps",
                format!(
                    "An app sends a trace line as one request to http://127.0.0.1:{}/trace, or through the proxy. Anyone who can use the proxy can send them.",
                    if form.port == 0 { 9090 } else { form.port }
                )
                .into(),
                |form, on| form.accept_trace_lines = on,
                cx,
            ))
            .when(restarts, |this| {
                this.child(
                    div()
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child("Saving restarts the proxy: the port or network access changed."),
                )
            });

        let skip = group(
            t,
            "Skip: hosts left encrypted",
            10.,
            Some(&self.bounds.skip),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .text_size(px(11.))
                .text_color(t.muted)
                .child({
                    // The `<label>` around the field: a click on it reaches the field.
                    let field = self.inputs.skip.read(cx).focus_handle(cx);
                    div()
                        .id("settings-skip-label")
                        .on_click(move |_, window, cx| window.focus(&field, cx))
                        .child("One host per line, * allowed")
                })
                .child(
                    // `resize-y`: the grip at the corner drags the field taller.
                    div()
                        .relative()
                        .child(bounds_probe(&self.skip_box))
                        .child(reveal(
                            &self.inputs.skip.focus_handle(cx),
                            gpui_component::input::Textarea::new(&self.inputs.skip)
                                .when_some(self.skip_height, |this, height| this.h(height))
                                .w_full()
                                .rounded(px(5.))
                                .border_color(t.strong)
                                .bg(t.field)
                                // `px-2.5 py-2` are the editor's own paddings at this size.
                                .font_family(assets::MONO)
                                .text_size(px(12.))
                                .line_height(gpui::relative(1.6))
                                .text_color(t.fg),
                        ))
                        .child(super::parts::resize_grip(t)),
                ),
        )
        .child(div().text_size(px(12.)).text_color(t.muted).child(
            "These pass through untouched, which keeps apps with certificate pinning working.",
        ));

        let endpoint = form.endpoint.trim().to_string();
        let checking = matches!(self.check, CheckState::Checking);
        let current_version = self
            .update
            .as_ref()
            .map(|update| update.read(cx).current_version.clone())
            .filter(|version| !version.is_empty())
            .unwrap_or_else(|| "…".to_string());
        let updates = group(t, "Updates and look", 12., None)
            .child(
                field("settings-endpoint", "Update server")
                    .focus(self.inputs.endpoint.read(cx).focus_handle(cx))
                    .child(text_input(&self.inputs.endpoint, false, false, cx).w_full()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(10.))
                            .child(div().flex_1().flex_basis(px(180.)).child(option(
                                "settings-auto-check",
                                form.auto_check,
                                "Check automatically",
                                "Shortly after launch and every 6 hours. A new version is announced in the status bar, never in a pop-up.".into(),
                                |form, on| form.auto_check = on,
                                cx,
                            )))
                            .child(
                                button("settings-check-now")
                                    .disabled(endpoint.is_empty() || checking)
                                    .on_click(cx.listener(|this, _, _, cx| this.check_now(cx)))
                                    .child(if checking { "Checking…" } else { "Check now" }),
                            ),
                    )
                    .child(
                        div().text_size(px(11.)).text_color(t.faint).child(
                            rich("settings-installed")
                                .text("Installed: ")
                                .mono(&format!("Proxyboy {current_version}"), t.faint),
                        ),
                    )
                    .children(self.check_result(t, !endpoint.is_empty())),
            )
            .child(
                // A menu, not a segmented row: seven choices would not fit the group's width.
                field("settings-theme", "Theme")
                    .self_start()
                    .child(select(&self.inputs.theme, false, false, cx).w(px(200.))),
            );

        vec![
            header.into_any_element(),
            div()
                .grid()
                .grid_cols(cols)
                .gap(px(16.))
                .child(engine)
                .child(skip)
                .child(updates)
                .into_any_element(),
        ]
    }

    fn check_result(&self, t: &Tokens, configured: bool) -> Option<AnyElement> {
        let small = || div().text_size(px(11.));
        if !configured {
            return Some(
                small()
                    .text_color(t.faint)
                    .child("No address: saving goes back to the built-in one.")
                    .into_any_element(),
            );
        }
        match &self.check {
            CheckState::Failed(error) => Some(
                small()
                    .text_color(t.err)
                    .child(error.clone())
                    .into_any_element(),
            ),
            CheckState::Done(check) if check.update_available => {
                let ui = self.ui.clone();
                Some(
                    small()
                        .child(
                            rich("settings-update-available")
                                .text(&format!(
                                    "Version {} is available. ",
                                    check.latest_version.clone().unwrap_or_default()
                                ))
                                .link("Show details…", t.wire, false, move |_, cx| {
                                    ui.update(cx, |ui, cx| ui.open_dialog(Some(Dialog::Update), cx))
                                }),
                        )
                        .into_any_element(),
                )
            }
            CheckState::Done(check) => Some(
                small()
                    .text_color(t.signal_fg)
                    .child(if check.latest_version.is_none() {
                        format!(
                            "Proxyboy {} is up to date: the server has no release yet.",
                            check.current_version
                        )
                    } else {
                        format!("Proxyboy {} is up to date.", check.current_version)
                    })
                    .into_any_element(),
            ),
            CheckState::Idle | CheckState::Checking => None,
        }
    }

    /// Checks the address as typed, saved or not, as the old settings did.
    fn check_now(&mut self, cx: &mut Context<Self>) {
        let Some(update) = self.update.clone() else {
            return;
        };
        let endpoint = self
            .form(cx)
            .map(|form| form.endpoint.trim().to_string())
            .unwrap_or_default();
        self.check = CheckState::Checking;
        cx.notify();
        let checked = update.update(cx, |update, cx| update.check_now(endpoint.clone(), cx));
        cx.spawn(async move |this, cx| {
            let result = match checked.await {
                Ok(check) => CheckState::Done(check),
                Err(error) => CheckState::Failed(error),
            };
            let _ = this.update(cx, |this, cx| {
                // Edited while the check ran: the answer is about an address no longer in
                // the field.
                let typed = this
                    .form(cx)
                    .map(|form| form.endpoint.trim().to_string())
                    .unwrap_or_default();
                if typed == endpoint {
                    this.check = result;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
