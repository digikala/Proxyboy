//! `TopBar` of `crates/proxyboy-app/src/views/top_bar.rs` (TopBar.tsx): the name, the
//! sources toggle, the command field in the middle, and on the right the listening chip
//! (`Address`) with, on capture, pair, pause/resume and clear, or on any other view the
//! `capture` link back.
//!
//! One row. The app's icon buttons are words here (`[pair]`, `[pause]`, `[clear]`,
//! `[sources]`); the copy buttons' tooltips show in the status bar while they have the
//! focus (`hint`), the others are gone with the hover. The window-move and double-click
//! zoom of the bar have no terminal counterpart. Short of room the chip drops its state
//! word, then the `mock data` mark, then the field its key hint, so the field keeps room.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::Frame;

use proxyboy_core::TraceLevel;
use proxyboy_logic::networks::network_name;
use proxyboy_logic::platform::{IS_WINDOWS, THIS_MACHINE};
use proxyboy_logic::tools::{rule_of, rule_summary, RuleTool};

use super::{bracketed, focused, place, row_width, Piece};
use crate::model::frame::{MenuCommand, MenuEntry, MenuItem, MenuOwner, Target};
use crate::model::ui::{RuleToolView, Ui, View};
use crate::model::{Focus, Model, TopStop};
use crate::theme::Theme;
use crate::widgets::kbd::kbd;
use crate::widgets::tag::tag;
use crate::widgets::{truncate, width};

/// The field's `max-w-[680px]`, in columns.
const FIELD_MAX: u16 = 90;
/// Below this the chip and the field's hint give way.
const FIELD_MIN: u16 = 22;
/// The error's `max-w-[320px]`.
const ERROR_MAX: usize = 44;
/// `gap-3.5` between the three groups, `gap-2` inside the right one.
const GROUP_GAP: u16 = 2;
const GAP: u16 = 1;

/// What is open, in a line, for the command field of a view other than capture
/// (`useSummary`). Diff's sides are WP16's store; until it has one, `diff_sources` is
/// empty and the line says what an empty Diff compares.
pub fn summary(view: View, ui: &Ui, model: &Model, diff_sources: (&str, &str)) -> String {
    match view {
        View::Rule(tool) => {
            let rules = model.app.rules.as_ref();
            let selected = ui.tool_selection.get(&tool).map(String::as_str);
            if let Some(found) = rule_of(rules, rule_tool(tool), selected) {
                return rule_summary(found);
            }
            let count = rules.map_or(0, |rules| match tool {
                RuleToolView::Mock => rules.mocks.len(),
                RuleToolView::Redirect => rules.redirects.len(),
                RuleToolView::Script => rules.scripts.len(),
                RuleToolView::Expose => rules.exposed_ports.len(),
            });
            let noun = match tool {
                RuleToolView::Expose => "exposed port",
                other => other.name(),
            };
            match count {
                0 => format!("no {noun} yet"),
                1 => format!("1 {noun}"),
                n => format!("{n} {noun}s"),
            }
        }
        View::Diff => diff_summary(diff_sources.0, diff_sources.1),
        View::Connect => if IS_WINDOWS {
            "pc · android · ios · agents"
        } else {
            "mac · android · ios · agents"
        }
        .to_string(),
        View::Capture | View::Trace => {
            let filter = &ui.trace_filter;
            let text = filter.text.trim();
            let mut parts: Vec<String> = Vec::new();
            if !text.is_empty() {
                parts.push(format!("\"{text}\""));
            }
            parts.push(if filter.tags.is_empty() {
                "all tags".to_string()
            } else {
                filter.tags.join(" ")
            });
            if !filter.levels.is_empty() {
                let levels: Vec<&str> = filter.levels.iter().map(|l| level_name(*l)).collect();
                parts.push(levels.join(" "));
            }
            parts.push(
                if filter.show_requests {
                    "lines and flows"
                } else {
                    "lines only"
                }
                .to_string(),
            );
            parts.join(" · ")
        }
    }
}

/// `summary` of the app's `screens/diff/model.rs`: the flows the sides came from, or
/// "two JSON bodies".
fn diff_summary(left: &str, right: &str) -> String {
    let ids: Vec<&str> = [left, right]
        .into_iter()
        .filter_map(first_flow_id)
        .collect();
    if ids.is_empty() {
        "two JSON bodies".to_string()
    } else {
        ids.join(" ")
    }
}

/// `/#\d+/.exec(source)?.[0]`.
fn first_flow_id(source: &str) -> Option<&str> {
    let bytes = source.as_bytes();
    (0..bytes.len()).find_map(|at| {
        if bytes[at] != b'#' {
            return None;
        }
        let digits = bytes[at + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        (digits > 0).then(|| &source[at..at + 1 + digits])
    })
}

fn level_name(level: TraceLevel) -> &'static str {
    match level {
        TraceLevel::Debug => "debug",
        TraceLevel::Info => "info",
        TraceLevel::Warn => "warn",
        TraceLevel::Error => "error",
    }
}

fn rule_tool(tool: RuleToolView) -> RuleTool {
    match tool {
        RuleToolView::Mock => RuleTool::Mock,
        RuleToolView::Redirect => RuleTool::Redirect,
        RuleToolView::Script => RuleTool::Script,
        RuleToolView::Expose => RuleTool::Expose,
    }
}

/// What `Address` reads from the status.
struct Chip {
    running: bool,
    capturing: bool,
    error: Option<String>,
    ip: String,
    port: u16,
    networks: usize,
}

fn chip(model: &Model) -> Chip {
    let status = model.app.status.as_ref().map(|s| &s.engine);
    Chip {
        running: status.is_some_and(|s| s.running),
        capturing: status.is_some_and(|s| s.capturing),
        error: status.and_then(|s| s.error.clone()),
        ip: status
            .and_then(|s| s.addresses.first().cloned())
            .unwrap_or_else(|| "127.0.0.1".to_string()),
        port: status.map_or(0, |s| s.port),
        networks: status.map_or(0, |s| s.networks.len()),
    }
}

/// The IP the chip shows and the address the port copies.
pub fn addresses(model: &Model) -> (String, String) {
    let chip = chip(model);
    let address = format!("{}:{}", chip.ip, chip.port);
    (chip.ip, address)
}

/// The copy buttons' titles (TopBar.tsx): which network the IP is on, and the address
/// the port copies.
pub fn hint(model: &Model) -> Option<String> {
    let (ip, address) = addresses(model);
    match model.focus {
        Focus::TopBar(TopStop::Ip) => {
            let shown = model
                .app
                .status
                .as_ref()
                .and_then(|s| s.engine.networks.iter().find(|n| n.ip == ip));
            Some(match shown {
                Some(network) => format!(
                    "Copy {ip} ({}, {})",
                    network_name(network),
                    network.interface
                ),
                None => format!("Copy {ip}"),
            })
        }
        Focus::TopBar(TopStop::Port) => Some(format!("Copy {address}")),
        _ => None,
    }
}

/// The bar laid out at `width`: every piece with its column, in drawing (and Tab) order.
pub fn layout(model: &Model, width: u16, theme: &Theme) -> Vec<Piece<TopStop>> {
    let view = model.ui.view;
    let has = |stop| model.focus == Focus::TopBar(stop);
    let mut left = vec![Piece::text(
        " proxyboy",
        theme.text().add_modifier(Modifier::BOLD),
        None,
    )];
    // Only capture has the sources column; under the narrow breakpoint it is hidden
    // whatever the toggle says, so the toggle goes too.
    if view == View::Capture && super::frame::breakpoint(width) != super::frame::Breakpoint::Narrow
    {
        let style = if model.ui.sources_visible {
            theme.text()
        } else {
            theme.muted_text()
        };
        left.push(Piece::new(
            bracketed("sources", style, has(TopStop::Sources), theme),
            Some(TopStop::Sources),
        ));
    }

    // From the fullest bar to the most compact; the first that leaves the field its room.
    let compact = [(false, false), (true, false), (true, true)];
    let mut right = Vec::new();
    for (drop_state, drop_mock) in compact {
        right = right_group(model, theme, drop_state, drop_mock);
        let used = row_width(&left, GAP) + row_width(&right, GAP) + 2 * GROUP_GAP + 1;
        if width.saturating_sub(used) >= FIELD_MIN {
            break;
        }
    }
    let left_end = place(&mut left, 0, GAP);
    let right_width = row_width(&right, GAP);
    let right_x = width.saturating_sub(right_width + 1);
    place(&mut right, right_x, GAP);

    // The field fills the middle up to its maximum, centred in it.
    let middle_x = left_end + GROUP_GAP;
    let middle = right_x.saturating_sub(GROUP_GAP).saturating_sub(middle_x);
    let field_width = middle.min(FIELD_MAX);
    let mut field = field(model, field_width, has(TopStop::Command), theme);
    field.x = middle_x + (middle - field_width) / 2;

    let mut pieces = left;
    if field.width > 0 {
        pieces.push(field);
    }
    pieces.extend(right);
    pieces
}

/// The tab stops of the bar, in order.
pub fn stops(model: &Model) -> Vec<TopStop> {
    let theme = Theme::dark();
    layout(model, model.size.0, &theme)
        .iter()
        .filter_map(|p| p.stop)
        .collect()
}

/// The command field: `>` (the app's `›` is outside D7), what capture can do or the open verb and its summary, `⌘K`.
fn field(model: &Model, room: u16, has_focus: bool, theme: &Theme) -> Piece<TopStop> {
    let bg = theme.bg;
    let room = room as usize;
    if room < 4 {
        return Piece::new(Vec::new(), Some(TopStop::Command));
    }
    let hint = kbd("⌘K");
    // ` > ` and a trailing space.
    let mut inner = room - 4;
    let show_hint = inner >= width(&hint) + 1 + 12;
    if show_hint {
        inner -= width(&hint) + 1;
    }
    let mark = if has_focus {
        focused(theme.signal_text().bg(bg), theme)
    } else {
        theme.signal_text().bg(bg).add_modifier(Modifier::BOLD)
    };
    let text_style = |style: Style| {
        let style = style.bg(bg);
        if has_focus {
            style.add_modifier(Modifier::UNDERLINED)
        } else {
            style
        }
    };
    let mut spans = vec![
        Span::styled(" ", Style::new().bg(bg)),
        Span::styled(">", mark),
    ];
    spans.push(Span::styled(" ", Style::new().bg(bg)));
    let view = model.ui.view;
    let used = if view == View::Capture {
        let text = truncate("mock, redirect, script, expose, diff, trace, find…", inner);
        let w = width(&text);
        spans.push(Span::styled(text, text_style(theme.dim_text())));
        w
    } else {
        let name = view.name();
        let tag_w = width(name) + 2;
        if inner > tag_w {
            spans.push(tag(name, theme));
            spans.push(Span::styled(" ", Style::new().bg(bg)));
            let text = truncate(
                &summary(
                    view,
                    &model.ui,
                    model,
                    (&model.compare.left.source, &model.compare.right.source),
                ),
                inner - tag_w - 1,
            );
            let w = width(&text);
            spans.push(Span::styled(text, text_style(theme.text())));
            tag_w + 1 + w
        } else {
            0
        }
    };
    spans.push(Span::styled(
        " ".repeat(inner.saturating_sub(used)),
        Style::new().bg(bg),
    ));
    if show_hint {
        spans.push(Span::styled(" ", Style::new().bg(bg)));
        spans.push(Span::styled(hint, theme.dim_text().bg(bg)));
    }
    spans.push(Span::styled(" ", Style::new().bg(bg)));
    Piece::new(spans, Some(TopStop::Command))
}

/// The right-hand group: on capture pair, the chip, pause/resume and clear; elsewhere the
/// `capture` link and the chip without its state word.
fn right_group(
    model: &Model,
    theme: &Theme,
    drop_state: bool,
    drop_mock: bool,
) -> Vec<Piece<TopStop>> {
    let has = |stop| model.focus == Focus::TopBar(stop);
    let capture = model.ui.view == View::Capture;
    let mut pieces = Vec::new();
    if capture {
        pieces.push(Piece::new(
            bracketed("pair", theme.muted_text(), has(TopStop::Pair), theme),
            Some(TopStop::Pair),
        ));
    } else {
        let mut spans = bracketed("capture", theme.muted_text(), has(TopStop::Capture), theme);
        let close = spans.pop().expect("a closing bracket");
        spans.push(Span::raw(" "));
        spans.push(Span::styled("esc", theme.dim_text()));
        spans.push(close);
        pieces.push(Piece::new(spans, Some(TopStop::Capture)));
    }
    pieces.extend(address(model, capture, drop_state, drop_mock, theme));
    if capture {
        let capturing = chip(model).capturing;
        pieces.push(Piece::new(
            bracketed(
                if capturing { "pause" } else { "resume" },
                theme.muted_text(),
                has(TopStop::Capturing),
                theme,
            ),
            Some(TopStop::Capturing),
        ));
        pieces.push(Piece::new(
            bracketed("clear", theme.muted_text(), has(TopStop::Clear), theme),
            Some(TopStop::Clear),
        ));
    }
    pieces
}

/// `Address`: the state dot, the error or the state word, the IP and the port (each
/// copies), `+1` for the other networks, and `mock data` under the mock.
fn address(
    model: &Model,
    with_state: bool,
    drop_state: bool,
    drop_mock: bool,
    theme: &Theme,
) -> Vec<Piece<TopStop>> {
    let has = |stop| model.focus == Focus::TopBar(stop);
    let chip = chip(model);
    let state = match (chip.running, chip.capturing) {
        (true, true) => "listening",
        (true, false) => "paused",
        (false, _) => "starting",
    };
    let dot = if chip.error.is_some() {
        theme.err
    } else if chip.running {
        if chip.capturing {
            theme.signal_dot
        } else {
            theme.warn
        }
    } else {
        theme.faint
    };
    let mut pieces = vec![Piece::text("●", Style::new().fg(dot), None)];
    match &chip.error {
        Some(error) => pieces.push(Piece::text(
            truncate(error, ERROR_MAX),
            theme.err_text(),
            None,
        )),
        None => {
            if (with_state && !drop_state) || !chip.running {
                pieces.push(Piece::text(state, theme.dim_text(), None));
            }
            if chip.running {
                let style = |stop| {
                    if has(stop) {
                        focused(theme.text(), theme)
                    } else {
                        theme.text()
                    }
                };
                pieces.push(Piece::text(
                    chip.ip.clone(),
                    style(TopStop::Ip),
                    Some(TopStop::Ip),
                ));
                pieces.push(Piece::text(":", theme.text(), None).glued());
                pieces.push(
                    Piece::text(
                        chip.port.to_string(),
                        style(TopStop::Port),
                        Some(TopStop::Port),
                    )
                    .glued(),
                );
            }
            if chip.running && chip.networks > 1 {
                let open = model
                    .frame
                    .menu
                    .as_ref()
                    .is_some_and(|m| m.owner == MenuOwner::Networks);
                let base = if open {
                    Style::new().fg(theme.fg).bg(theme.tint)
                } else {
                    theme.dim_text()
                };
                let style = if has(TopStop::Networks) {
                    focused(base, theme)
                } else {
                    base
                };
                pieces.push(Piece::text(
                    format!("+{}", chip.networks - 1),
                    style,
                    Some(TopStop::Networks),
                ));
            }
        }
    }
    if model.app.is_mock && !drop_mock {
        pieces.push(Piece::text("mock data", theme.warn_text(), None));
    }
    pieces
}

/// The networks menu's items, from the status as it is now (TopBar.tsx builds them on
/// every render, so a refresh shows in the open menu).
pub fn network_items(model: &Model) -> Option<Vec<MenuItem>> {
    let status = &model.app.status.as_ref()?.engine;
    let port = status.port;
    let entry = |address: String, hint: String| {
        MenuItem::Item(MenuEntry::new(address.clone(), MenuCommand::Copy(address)).hint(hint))
    };
    let mut items: Vec<MenuItem> = status
        .networks
        .iter()
        .map(|network| entry(format!("{}:{port}", network.ip), network_name(network)))
        .collect();
    items.push(MenuItem::Separator);
    items.push(entry(format!("127.0.0.1:{port}"), THIS_MACHINE.to_string()));
    Some(items)
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    f.render_widget(Block::new().style(theme.panel_style()), area);
    let pieces = layout(model, area.width, theme);
    for piece in &pieces {
        piece.draw(f, area);
        if let Some(stop) = piece.stop {
            model.frame.hit.push(piece.rect(area), Target::Top(stop));
        }
    }
}
