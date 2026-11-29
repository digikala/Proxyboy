//! `LiveRules` of `src/components/LiveRules.tsx`: what Proxyboy is doing to the traffic
//! right now, one chip per tool that has rules switched on, and on the right how many
//! hosts are left encrypted. Shown on capture only.

use gpui::{div, prelude::*, px, App, Entity, MouseButton, Role, SharedString, Window};

use crate::assets;
use crate::model::app::AppModel;
use crate::model::ui::{ConnectPart, RuleToolView, ToolTarget, Ui};
use crate::theme::ActiveTokens as _;
use crate::widgets::caption::caption;
use crate::widgets::focus_ring;
use crate::widgets::live_chip::{live_chip, Tone};
use crate::widgets::reveal::stop;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::tools::{live_rules, LivePort};

#[derive(IntoElement)]
pub struct LiveRules {
    app: Entity<AppModel>,
    ui: Entity<Ui>,
}

pub fn live_rules_strip(app: &Entity<AppModel>, ui: &Entity<Ui>) -> LiveRules {
    LiveRules {
        app: app.clone(),
        ui: ui.clone(),
    }
}

/// `openTool`: a tool's screen, at one of its rules when given.
fn open_tool(ui: &Entity<Ui>, tool: RuleToolView, rule_id: Option<String>, cx: &mut App) {
    ui.update(cx, |ui, cx| {
        ui.open_tool_view(
            tool,
            ToolTarget {
                rule_id,
                ..ToolTarget::default()
            },
            cx,
        )
    });
}

/// A reason the web UI would show: an empty one counts as none (a falsy string).
fn given(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.is_empty())
}

/// Why a port is in trouble: its error, else its warning.
pub fn reason(port: &LivePort) -> Option<&str> {
    given(&port.error).or_else(|| given(&port.warning))
}

/// "HTTPS decrypted · 2 hosts skipped".
pub fn skipped_label(skipped: usize) -> String {
    let hosts = match skipped {
        0 => "no hosts".to_string(),
        1 => "1 host".to_string(),
        n => format!("{n} hosts"),
    };
    format!("HTTPS decrypted · {hosts} skipped")
}

/// The open ports in one chip: ":4000 :8888".
pub fn ports_label(ports: &[&LivePort]) -> String {
    ports
        .iter()
        .map(|port| format!(":{}", port.port))
        .collect::<Vec<_>>()
        .join(" ")
}

impl RenderOnce for LiveRules {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let app = self.app.read(cx);
        let live = live_rules(
            app.rules.as_ref(),
            app.status.as_ref().map(|status| &status.engine),
        );
        let skipped = app
            .settings
            .as_ref()
            .map_or(0, |settings| settings.ssl_exclude.len());
        let open: Vec<&LivePort> = live
            .ports
            .iter()
            .filter(|port| reason(port).is_none())
            .collect();
        let troubled: Vec<&LivePort> = live
            .ports
            .iter()
            .filter(|port| reason(port).is_some())
            .collect();
        let nothing = live.mock + live.redirect + live.script + live.ports.len() == 0;

        let ui = self.ui;
        let count_chip = |verb: &'static str, count: usize, tool: RuleToolView| {
            (count > 0).then(|| {
                let ui = ui.clone();
                live_chip(SharedString::from(format!("live-{verb}")))
                    .verb(verb)
                    .text(format!("{count} on"))
                    .on_click(move |_, _, cx| open_tool(&ui, tool, None, cx))
            })
        };
        let open_chip = (!open.is_empty()).then(|| {
            let ui = ui.clone();
            live_chip("live-expose")
                .verb("expose")
                .text(ports_label(&open))
                .on_click(move |_, _, cx| open_tool(&ui, RuleToolView::Expose, None, cx))
        });
        let troubled_chips = troubled.into_iter().map(|port| {
            let ui = ui.clone();
            let rule_id = port.rule_id.clone();
            let chip = live_chip(SharedString::from(format!("live-port-{}", port.rule_id)))
                .verb("expose")
                .tone(if given(&port.error).is_some() {
                    Tone::Err
                } else {
                    Tone::Warn
                })
                .text(format!(":{}", port.port))
                .on_click(move |_, _, cx| {
                    open_tool(&ui, RuleToolView::Expose, Some(rule_id.clone()), cx)
                });
            match reason(port) {
                Some(reason) => chip.title(reason.to_string()),
                None => chip,
            }
        });

        let skip_ui = ui.clone();
        // `flex shrink-0 flex-wrap items-center gap-2 border-b border-line px-3.5 py-1.5
        // font-mono text-[11px]`
        div()
            .debug_selector(|| "live-rules".into())
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(t.line)
            .px(px(14.))
            .py(px(6.))
            .font_family(assets::MONO)
            .text_size(px(11.))
            .child(caption("LIVE RULES"))
            .children(count_chip("mock", live.mock, RuleToolView::Mock))
            .children(count_chip(
                "redirect",
                live.redirect,
                RuleToolView::Redirect,
            ))
            .children(count_chip("script", live.script, RuleToolView::Script))
            .children(open_chip)
            .children(troubled_chips)
            .when(nothing, |this| {
                this.child(div().text_color(t.faint).child("no rules on"))
            })
            .child(
                // `ml-auto text-faint hover:text-fg`
                stop(
                    div()
                        .id("live-skipped")
                        .role(Role::Button)
                        .ml_auto()
                        .text_color(t.faint)
                        .hover(|s| s.text_color(t.fg))
                        .focus_visible(|s| s.shadow(focus_ring(&t)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, _, cx| {
                            skip_ui
                                .update(cx, |ui, cx| ui.open_connect(Some(ConnectPart::Skip), cx))
                        })
                        .tooltip(tooltip("Hosts that are left encrypted"))
                        .child(skipped_label(skipped)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skipped_hosts_are_counted_in_words() {
        assert_eq!(skipped_label(0), "HTTPS decrypted · no hosts skipped");
        assert_eq!(skipped_label(1), "HTTPS decrypted · 1 host skipped");
        assert_eq!(skipped_label(3), "HTTPS decrypted · 3 hosts skipped");
    }

    #[test]
    fn open_ports_share_one_chip() {
        let port = |port| LivePort {
            port,
            rule_id: format!("r{port}"),
            error: None,
            warning: None,
        };
        let (a, b) = (port(4000), port(8888));
        assert_eq!(ports_label(&[&a, &b]), ":4000 :8888");
    }

    #[test]
    fn an_empty_reason_is_no_reason() {
        let port = |error: Option<&str>, warning: Option<&str>| LivePort {
            port: 4000,
            rule_id: "r".into(),
            error: error.map(Into::into),
            warning: warning.map(Into::into),
        };
        assert_eq!(reason(&port(Some(""), Some(""))), None);
        assert_eq!(reason(&port(Some(""), Some("slow"))), Some("slow"));
        assert_eq!(reason(&port(Some("in use"), Some("slow"))), Some("in use"));
    }
}
