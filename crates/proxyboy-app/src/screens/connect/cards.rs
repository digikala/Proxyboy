//! The four cards of `src/features/connect/cards.tsx`: This Mac, Android, iOS and AI
//! agents. Each acts at once; only the agents' port waits for Save with the settings.

use gpui::{div, prelude::*, px, AnyElement, Context, Focusable as _, SharedString};
use proxyboy_host::cli;
use proxyboy_host::mcp::McpPrefs;
use proxyboy_host::system::adb::AndroidDevice;

use super::devices;
use super::draft::DEFAULT_MCP_PORT;
use super::parts::{
    card_button, card_note, connect_card, copy_text, error_line, rich, CardVariant,
};
use super::{ConnectScreen, RowState};
use crate::assets;
use crate::bridge;
use crate::commands;
use crate::model::app::claude_code_command;
use crate::theme::Tokens;
use crate::widgets::button::{button, ButtonSize};
use crate::widgets::switch::switch;
use crate::widgets::text_input::text_input;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::platform::{IS_WINDOWS, OS, THIS_MACHINE, THIS_MACHINE_TITLE};

/// The page the engine serves the root certificate on, for a phone whose traffic goes
/// through the proxy.
pub const CERTIFICATE_PAGE: &str = "http://proxyboy.gate/cert";

const NETWORK_SECURITY_CONFIG: &str = r#"<!-- res/xml/network_security_config.xml -->
<network-security-config>
  <debug-overrides>
    <trust-anchors>
      <certificates src="user" />
      <certificates src="system" />
    </trust-anchors>
  </debug-overrides>
</network-security-config>

<!-- AndroidManifest.xml -->
<application android:networkSecurityConfig="@xml/network_security_config" ...>"#;

/// The command a failed `install cli` says to run in a terminal, if it names one.
fn terminal_command(error: &str) -> Option<&str> {
    error
        .split_once("Run this in a terminal: ")
        .map(|(_, command)| command.trim())
        .filter(|command| !command.is_empty())
}

/// `text-[12px] text-faint`: what a card says while it has nothing to list.
fn quiet(t: &Tokens, text: &'static str) -> AnyElement {
    div()
        .text_size(px(12.))
        .text_color(t.faint)
        .child(text)
        .into_any_element()
}

impl ConnectScreen {
    // ------------------------------------------------------------ This Mac

    pub(super) fn mac_card(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let system_proxy = self
            .app
            .read(cx)
            .status
            .as_ref()
            .is_some_and(|status| status.system_proxy_enabled);
        let ca = self.ca.as_ref();
        let dot = match ca {
            None => t.faint,
            Some(ca) if ca.trusted_on_mac => t.signal_dot,
            Some(_) => t.warn,
        };
        let state = match ca {
            None if self.ca_error.is_some() => "Could not read the root certificate",
            None => "Checking the root certificate…",
            Some(ca) if ca.trusted_on_mac => "Root certificate is trusted",
            Some(_) => "Root certificate is not trusted yet",
        };
        let untrusted = ca.is_some_and(|ca| !ca.trusted_on_mac);

        connect_card(
            t,
            THIS_MACHINE_TITLE,
            None,
            None,
            &self.headings.mac,
            &self.bounds.mac,
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().size(px(8.)).flex_none().rounded_full().bg(dot))
                        .child(div().min_w_0().flex_1().child(state))
                        .when(untrusted, |this| {
                            this.child(
                                button("connect-trust")
                                    .size(ButtonSize::Sm)
                                    .disabled(self.trusting)
                                    .on_click(cx.listener(|this, _, _, cx| this.trust(cx)))
                                    .child(if self.trusting {
                                        "Trusting…"
                                    } else {
                                        "Trust it"
                                    }),
                            )
                        })
                        .child(
                            card_button(
                                "connect-reveal",
                                CardVariant::Ghost,
                                ca.is_none(),
                                t,
                                cx.listener(|this, _, _, cx| this.reveal(cx)),
                            )
                            .child("Show file"),
                        ),
                )
                .when_some(ca, |this, ca| {
                    this.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .pl(px(18.))
                            .font_family(assets::MONO)
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child(format!("{} · valid until {}", ca.common_name, ca.not_after))
                            // `break-all`: the fingerprint starts on the label's line and breaks anywhere.
                            .child(format!("SHA-256\u{a0}{}", ca.fingerprint)),
                    )
                })
                .when(untrusted, |this| {
                    this.child(
                        div()
                            .pl(px(18.))
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child(if IS_WINDOWS {
                                "Windows asks you to confirm before it adds a root certificate."
                            } else {
                                "macOS asks for your password to change trust settings."
                            }),
                    )
                })
                .when_some(self.ca_error.clone(), |this, error| {
                    this.child(error_line(t, error))
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(switch(
                            "connect-system-proxy",
                            system_proxy,
                            format!("Use Proxyboy as the {OS} proxy"),
                            self.switching,
                            cx.listener(|this, enabled: &bool, _, cx| {
                                this.set_system_proxy(*enabled, cx)
                            }),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .child(format!("{OS} sends HTTP and HTTPS through Proxyboy")),
                        ),
                )
                .child(
                    div()
                        .pl(px(38.))
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child(
                            "The proxy settings it had come back when you switch this off or quit.",
                        ),
                ),
        )
        .when_some(self.mac_error.clone(), |this, error| {
            this.child(error_line(t, error))
        })
        // The `proxyboy` command is the terminal UI the bundle carries; it is built for
        // macOS and Linux.
        .when(!IS_WINDOWS, |this| this.child(self.cli_part(t, cx)))
        .child(card_note(t).child(format!(
            "The certificate and its key are made on first launch and never leave {THIS_MACHINE}."
        )))
        .into_any_element()
    }

    /// "Install the proxyboy command", as `install cli` in the command bar: links
    /// `CLI_LINK` to the terminal UI in the bundle. A failure stays on the card, with a
    /// link that copies the command to run in a terminal when it names one.
    fn cli_part(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.ui.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div().flex().child(
                    card_button(
                        "connect-install-cli",
                        CardVariant::Ghost,
                        self.installing_cli,
                        t,
                        cx.listener(|this, _, _, cx| this.install_cli(cx)),
                    )
                    .child(if self.installing_cli {
                        "Installing…"
                    } else {
                        commands::INSTALL_CLI_LABEL
                    }),
                ),
            )
            .child(
                div().text_size(px(11.)).text_color(t.faint).child(
                    rich("connect-cli-hint")
                        .text("Links ")
                        .mono(cli::CLI_LINK, t.fg)
                        .text(" to the terminal UI in this app, so ")
                        .mono("proxyboy", t.fg)
                        .text(" runs in any terminal."),
                ),
            )
            .when_some(self.cli_error.clone(), |this, error| {
                let command = terminal_command(&error).map(str::to_string);
                this.child(error_line(t, format!("Could not install: {error}")))
                    .when_some(command, |this, command| {
                        this.child(div().text_size(px(11.)).text_color(t.faint).child(
                            rich("connect-cli-copy").link(
                                "Copy the command",
                                t.fg,
                                true,
                                move |_, cx| {
                                    copy_text(
                                        &ui,
                                        command.clone(),
                                        "Command copied: paste it in a terminal",
                                        cx,
                                    )
                                },
                            ),
                        ))
                    })
            })
            .into_any_element()
    }

    fn install_cli(&mut self, cx: &mut Context<Self>) {
        if self.installing_cli {
            return;
        }
        self.installing_cli = true;
        self.cli_error = None;
        cx.notify();
        let installed = bridge::host(cx).install_cli();
        cx.spawn(async move |this, cx| {
            let installed = installed.await;
            let _ = this.update(cx, |this, cx| {
                this.installing_cli = false;
                this.toast(commands::cli_installed_message(&installed), cx);
                this.cli_error = installed.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn trust(&mut self, cx: &mut Context<Self>) {
        self.trusting = true;
        self.mac_error = None;
        cx.notify();
        let installed = bridge::host(cx).install_ca_on_mac();
        cx.spawn(async move |this, cx| {
            let installed = installed.await;
            let _ = this.update(cx, |this, cx| {
                this.trusting = false;
                match installed {
                    Ok(ca) => {
                        this.ca = Some(ca);
                        this.toast("Certificate installed and trusted", cx);
                    }
                    Err(error) => this.mac_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reveal(&mut self, cx: &mut Context<Self>) {
        let revealed = bridge::host(cx).reveal_ca();
        cx.spawn(async move |this, cx| {
            if let Err(error) = revealed.await {
                let _ = this.update(cx, |this, cx| {
                    this.mac_error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn set_system_proxy(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.switching = true;
        self.mac_error = None;
        cx.notify();
        let switched = bridge::host(cx).set_system_proxy(enabled);
        let app = self.app.clone();
        cx.spawn(async move |this, cx| {
            let switched = switched.await;
            let _ = this.update(cx, |this, cx| {
                this.switching = false;
                match switched {
                    Ok(status) => app.update(cx, |app, cx| {
                        app.status = Some(status);
                        cx.notify();
                    }),
                    Err(error) => this.mac_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ Android

    pub(super) fn android_card(
        &self,
        t: &Tokens,
        address: &str,
        port: u16,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let refresh = card_button(
            "connect-android-refresh",
            CardVariant::Ghost,
            self.android.busy,
            t,
            cx.listener(|this, _, _, cx| this.refresh_android(cx)),
        )
        .child("Refresh")
        .into_any_element();
        let content: Vec<AnyElement> = if let Some(error) = &self.android.error {
            vec![error_line(t, error.clone()).into_any_element()]
        } else {
            match &self.android.list {
                None => vec![quiet(t, "Looking for devices…")],
                Some(list) if list.is_empty() => vec![quiet(
                    t,
                    "No device found. Start an emulator or connect a device with USB debugging on.",
                )],
                Some(list) => list
                    .iter()
                    .map(|device| self.android_row(t, device, address, cx))
                    .collect(),
            }
        };
        let ui = self.ui.clone();
        connect_card(
            t,
            "Android",
            Some("over adb"),
            Some(refresh),
            &self.headings.android,
            &self.bounds.android,
        )
        .children(content)
        .child(
            div().text_size(px(11.)).text_color(t.faint).child(
                rich("android-by-hand")
                    .text("By hand: Wi-Fi proxy ")
                    .mono(address, t.fg)
                    .text(" on a device, or ")
                    .mono("10.0.2.2", t.fg)
                    .text(" port ")
                    .mono(&port.to_string(), t.fg)
                    .text(" on an emulator."),
            ),
        )
        .child(
            card_note(t).child(
                rich("android-snippet")
                    .text("Apps trust it only if they opt in, usually in debug builds. ")
                    .link(
                        "Copy the network_security_config snippet",
                        t.fg,
                        true,
                        move |_, cx| {
                            copy_text(
                                &ui,
                                NETWORK_SECURITY_CONFIG.to_string(),
                                "Snippet copied: add it to your debug build",
                                cx,
                            )
                        },
                    ),
            ),
        )
        .into_any_element()
    }

    fn android_row(
        &self,
        t: &Tokens,
        device: &AndroidDevice,
        address: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let serial = device.serial.clone();
        let row = self.android_rows.get(&serial).cloned().unwrap_or_default();
        let pushed = devices::pushed(cx, &serial);
        let ready = device.state == "device";
        let name = (!device.model.is_empty() && device.model != device.serial)
            .then(|| device.model.clone());
        let has_proxy = !device.proxy.is_empty();

        let toggle = {
            let (serial, enable) = (serial.clone(), !has_proxy);
            cx.listener(move |this, _, _, cx| this.set_android_proxy(serial.clone(), enable, cx))
        };
        let push = {
            let serial = serial.clone();
            cx.listener(move |this, _, _, cx| this.push_certificate(serial.clone(), cx))
        };
        let pointed = self.proxy_hover.as_deref() == Some(serial.as_str());

        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.line)
            .p(px(10.))
            .child(
                div().font_family(assets::MONO).text_size(px(12.)).child(match &name {
                    Some(name) => rich(SharedString::from(format!("android-name-{}", serial)))
                        .text(name)
                        .colored(&format!(" · {serial}"), t.muted),
                    None => rich(SharedString::from(format!("android-name-{}", serial))).text(&serial),
                }),
            )
            .map(|this| {
                if !ready {
                    return this.child(
                        div().text_size(px(11.)).text_color(t.warn).child(format!(
                            "Not ready: {}. Unlock the device and allow USB debugging, then refresh.",
                            device.state
                        )),
                    );
                }
                let proxy_button = if has_proxy {
                    // Done, so it wears the signal outline; pointing at it offers the undo.
                    card_button(
                        SharedString::from(format!("android-proxy-{}", serial)),
                        CardVariant::Signal,
                        row.busy,
                        t,
                        toggle,
                    )
                    .flex_1()
                    .aria_label(format!("Proxy set to {}. Clear it", device.proxy))
                    .tooltip(tooltip(format!(
                        "Proxy {}. Click to clear it.",
                        device.proxy
                    )))
                    // The label follows the pointer through the screen's state: a hover
                    // style that hides one label and shows the other changes the layout
                    // while painting, which gpui does not allow.
                    .on_hover({
                        let serial = serial.clone();
                        cx.listener(move |this, hovered: &bool, _, cx| {
                            this.set_proxy_hover(&serial, *hovered, cx)
                        })
                    })
                    .child(if pointed { "Clear proxy" } else { "Proxy set" })
                } else {
                    card_button(
                        SharedString::from(format!("android-proxy-{}", serial)),
                        CardVariant::Ghost,
                        row.busy,
                        t,
                        toggle,
                    )
                    .flex_1()
                    .tooltip(tooltip(format!("Points the device at {address}")))
                    .child("Set proxy")
                };
                let push_button = card_button(
                    SharedString::from(format!("android-push-{}", serial)),
                    if pushed.is_some() {
                        CardVariant::Signal
                    } else {
                        CardVariant::Ghost
                    },
                    row.busy,
                    t,
                    push,
                )
                .flex_1()
                .when(pushed.is_some(), |this| {
                    this.tooltip(tooltip("Push it again"))
                })
                .child(if pushed.is_some() {
                    "Certificate pushed"
                } else {
                    "Push certificate"
                });
                this.child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(proxy_button)
                        .child(push_button),
                )
            })
            .when_some(pushed.filter(|_| ready), |this, pushed| {
                this.child(
                    div().text_size(px(11.)).text_color(t.faint).child(
                        rich(SharedString::from(format!("android-pushed-{}", serial)))
                            .text("Copied to ")
                            .mono(&pushed, t.fg)
                            .text(". On the device, choose Install a certificate → CA certificate and pick it."),
                    ),
                )
            })
            .when_some(row.error, |this, error| this.child(error_line(t, error)))
            .into_any_element()
    }

    fn set_proxy_hover(&mut self, serial: &str, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.proxy_hover = Some(serial.to_string());
        } else if self.proxy_hover.as_deref() == Some(serial) {
            self.proxy_hover = None;
        }
        cx.notify();
    }

    fn set_row(&mut self, serial: &str, row: RowState, cx: &mut Context<Self>) {
        self.android_rows.insert(serial.to_string(), row);
        cx.notify();
    }

    fn set_android_proxy(&mut self, serial: String, enable: bool, cx: &mut Context<Self>) {
        self.set_row(
            &serial,
            RowState {
                busy: true,
                error: None,
            },
            cx,
        );
        let set = bridge::host(cx).set_android_proxy(serial.clone(), enable);
        cx.spawn(async move |this, cx| {
            let set = set.await;
            let _ = this.update(cx, |this, cx| match set {
                Ok(list) => {
                    this.set_android(devices::Listed::answered(Ok(list)));
                    this.set_row(&serial, RowState::default(), cx);
                }
                Err(error) => this.set_row(
                    &serial,
                    RowState {
                        busy: false,
                        error: Some(error),
                    },
                    cx,
                ),
            });
        })
        .detach();
    }

    fn push_certificate(&mut self, serial: String, cx: &mut Context<Self>) {
        self.set_row(
            &serial,
            RowState {
                busy: true,
                error: None,
            },
            cx,
        );
        let pushed = bridge::host(cx).install_ca_on_android(serial.clone());
        cx.spawn(async move |this, cx| {
            let pushed = pushed.await;
            let _ = this.update(cx, |this, cx| match pushed {
                Ok(path) => {
                    devices::remember_pushed(cx, serial.clone(), path);
                    this.set_row(&serial, RowState::default(), cx);
                }
                Err(error) => this.set_row(
                    &serial,
                    RowState {
                        busy: false,
                        error: Some(error),
                    },
                    cx,
                ),
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ iOS

    pub(super) fn ios_card(
        &self,
        t: &Tokens,
        ip: &str,
        port: u16,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let refresh = card_button(
            "connect-ios-refresh",
            CardVariant::Ghost,
            self.ios.busy,
            t,
            cx.listener(|this, _, _, cx| this.refresh_ios(cx)),
        )
        .child("Refresh")
        .into_any_element();
        let common_name = self
            .ca
            .as_ref()
            .map_or("the Proxyboy CA".to_string(), |ca| ca.common_name.clone());

        let content: Vec<AnyElement> = if let Some(error) = &self.ios.error {
            vec![error_line(t, error.clone()).into_any_element()]
        } else if IS_WINDOWS {
            vec![quiet(
                t,
                "iOS simulators run only on a Mac. A real iPhone or iPad connects the same way from here.",
            )]
        } else {
            match &self.ios.list {
                None => vec![quiet(t, "Looking for booted simulators…")],
                Some(list) if list.is_empty() => {
                    vec![quiet(t, "No booted simulator. Start one from Xcode and refresh.")]
                }
                Some(list) => list
                    .iter()
                    .map(|sim| {
                        let installed = devices::installed(cx, &sim.udid);
                        let install = {
                            let (udid, name) = (sim.udid.clone(), sim.name.clone());
                            cx.listener(move |this, _, _, cx| {
                                this.install_on_simulator(udid.clone(), name.clone(), cx)
                            })
                        };
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(t.line)
                            .p(px(10.))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .font_family(assets::MONO)
                                    .text_size(px(12.))
                                    .child(
                                        rich(SharedString::from(format!("ios-name-{}", sim.udid)))
                                            .text(&format!("{} ", sim.name))
                                            .colored(&format!("· {}", sim.runtime), t.muted),
                                    ),
                            )
                            .child(
                                card_button(
                                    SharedString::from(format!("ios-install-{}", sim.udid)),
                                    if installed {
                                        CardVariant::Signal
                                    } else {
                                        CardVariant::Ghost
                                    },
                                    self.ios_busy.as_deref() == Some(sim.udid.as_str()),
                                    t,
                                    install,
                                )
                                .when(installed, |this| this.tooltip(tooltip("Install it again")))
                                .child(if installed {
                                    "Certificate installed"
                                } else {
                                    "Install certificate"
                                }),
                            )
                            .into_any_element()
                    })
                    .chain([div()
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child("Simulators use this Mac's network: switch on the system proxy under This Mac.")
                        .into_any_element()])
                    .collect(),
            }
        };

        let steps: [AnyElement; 5] = [
            rich("ios-step-1")
                .text(&format!("Join the same Wi-Fi network as {THIS_MACHINE}."))
                .into_any_element(),
            rich("ios-step-2")
                .text("Settings → Wi-Fi → (i) → Configure Proxy → Manual: server ")
                .mono(ip, t.fg)
                .text(", port ")
                .mono(&port.to_string(), t.fg)
                .text(".")
                .into_any_element(),
            rich("ios-step-3")
                .text("Open ")
                .mono(CERTIFICATE_PAGE, t.fg)
                .text(" in Safari and allow the profile download.")
                .into_any_element(),
            rich("ios-step-4")
                .text(&format!(
                    "Settings → General → VPN & Device Management: install the {common_name} profile."
                ))
                .into_any_element(),
            rich("ios-step-5")
                .text(&format!(
                    "Settings → General → About → Certificate Trust Settings: switch on full trust for {common_name}."
                ))
                .into_any_element(),
        ];

        connect_card(
            t,
            "iOS",
            Some("simulators"),
            Some(refresh),
            &self.headings.ios,
            &self.bounds.ios,
        )
        .children(content)
        .when_some(self.ios_error.clone(), |this, error| {
            this.child(error_line(t, error))
        })
        .child(
            div()
                .mt_auto()
                .flex()
                .flex_col()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(t.muted)
                .child("A real iPhone or iPad:")
                .child(
                    // `list-decimal pl-[18px]`, markers `font-mono text-[11px] text-faint`.
                    div().flex().flex_col().gap(px(4.)).children(
                        steps.into_iter().enumerate().map(|(ix, step)| {
                            div()
                                .relative()
                                .pl(px(18.))
                                .child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top(px(1.))
                                        .font_family(assets::MONO)
                                        .text_size(px(11.))
                                        .text_color(t.faint)
                                        .child(format!("{}.", ix + 1)),
                                )
                                .child(step)
                        }),
                    ),
                ),
        )
        .into_any_element()
    }

    fn install_on_simulator(&mut self, udid: String, name: String, cx: &mut Context<Self>) {
        self.ios_busy = Some(udid.clone());
        self.ios_error = None;
        cx.notify();
        let installed = bridge::host(cx).install_ca_on_ios_simulator(udid.clone());
        cx.spawn(async move |this, cx| {
            let installed = installed.await;
            let _ = this.update(cx, |this, cx| {
                this.ios_busy = None;
                match installed {
                    Ok(()) => {
                        devices::remember_installed(cx, udid);
                        this.toast(format!("Certificate installed on {name}"), cx);
                    }
                    Err(error) => this.ios_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ AI agents

    pub(super) fn agents_card(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mcp = self.app.read(cx).mcp.clone();
        let port = mcp.as_ref().map_or(DEFAULT_MCP_PORT, |mcp| mcp.port);
        let url = mcp.as_ref().map_or_else(
            || format!("http://127.0.0.1:{port}/mcp"),
            |mcp| mcp.url.clone(),
        );
        let typed_port = self.form(cx).map_or(u64::from(port), |form| form.mcp_port);
        let moved_to = if typed_port == 0 {
            u64::from(DEFAULT_MCP_PORT)
        } else {
            typed_port
        };
        let port_edited = moved_to != u64::from(port);
        let enabled = mcp.as_ref().is_some_and(|mcp| mcp.enabled);
        let command = claude_code_command(&url);
        let label = format!("Let AI agents on {THIS_MACHINE} connect");

        connect_card(
            t,
            "AI agents",
            Some("delegate · MCP"),
            None,
            &self.headings.agents,
            &self.bounds.agents,
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(switch(
                    "connect-agents",
                    enabled,
                    label.clone(),
                    self.agents_busy || mcp.is_none(),
                    // The switch applies at once, as `delegate on` does; the port waits
                    // for Save with the other settings, because a port is typed a digit
                    // at a time.
                    cx.listener(move |this, enabled: &bool, _, cx| {
                        this.apply_agents(*enabled, port, cx)
                    }),
                ))
                .child(div().min_w_0().flex_1().child(label)),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(10.))
                .gap_y(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(11.))
                        .text_color(t.muted)
                        .child({
                            // The `<label>` around the field: a click on it reaches the field.
                            let field = self.inputs.mcp_port.read(cx).focus_handle(cx);
                            div()
                                .id("connect-agents-port-label")
                                .on_click(move |_, window, cx| window.focus(&field, cx))
                                .child("Port")
                        })
                        .child(text_input(&self.inputs.mcp_port, true, false, cx).w(px(64.))),
                )
                .when(port_edited, |this| {
                    this.child(div().text_size(px(11.)).text_color(t.faint).child(format!(
                        "Moves to port {moved_to} when you save the settings."
                    )))
                }),
        )
        .when_some(
            mcp.as_ref()
                .filter(|mcp| mcp.enabled)
                .and_then(|mcp| mcp.error.clone()),
            |this, error| {
                this.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(error_line(t, format!("Not running: {error}")))
                        .child(
                            card_button(
                                "connect-agents-retry",
                                CardVariant::Ghost,
                                self.agents_busy,
                                t,
                                cx.listener(move |this, _, _, cx| this.apply_agents(true, port, cx)),
                            )
                            .ml_auto()
                            .child("Try again"),
                        ),
                )
            },
        )
        .when_some(self.agents_error.clone(), |this, error| {
            this.child(error_line(t, error))
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .font_family(assets::MONO)
                        .text_size(px(12.))
                        .child(url.clone()),
                )
                .child(
                    card_button("connect-copy-url", CardVariant::Ghost, false, t, {
                        let (ui, url) = (self.ui.clone(), url.clone());
                        move |_, _, cx| copy_text(&ui, url.clone(), "Address copied", cx)
                    })
                    .aria_label("Copy the address")
                    .child("Copy"),
                ),
        )
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .font_family(assets::MONO)
                        .text_size(px(11.))
                        .text_color(t.muted)
                        .child(command.clone()),
                )
                .child(
                    card_button("connect-copy-command", CardVariant::Ghost, false, t, {
                        let ui = self.ui.clone();
                        move |_, _, cx| {
                            copy_text(&ui, command.clone(), "Command copied: run it in a terminal", cx)
                        }
                    })
                    .aria_label("Copy the Claude Code command")
                    .child("Copy"),
                ),
        )
        .child(card_note(t).child(
            "Agents can read captured traffic and manage rules. There is no password: while this is on, any program running as you can use it.",
        ))
        .into_any_element()
    }

    fn apply_agents(&mut self, enabled: bool, port: u16, cx: &mut Context<Self>) {
        self.agents_busy = true;
        self.agents_error = None;
        cx.notify();
        let saved = self.app.update(cx, |app, cx| {
            app.save_mcp_prefs(McpPrefs { enabled, port }, cx)
        });
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let _ = this.update(cx, |this, cx| {
                this.agents_busy = false;
                if let Err(error) = saved {
                    this.agents_error = Some(error);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_install_offers_the_command_it_names() {
        assert_eq!(
            terminal_command(
                "/usr/local/bin is not writable. Run this in a terminal: sudo ln -sf /Applications/Proxyboy.app/Contents/MacOS/proxyboy-tui /usr/local/bin/proxyboy"
            ),
            Some(
                "sudo ln -sf /Applications/Proxyboy.app/Contents/MacOS/proxyboy-tui /usr/local/bin/proxyboy"
            )
        );
        assert_eq!(
            terminal_command("/usr/local/bin/proxyboy exists and is not a link"),
            None
        );
    }
}
