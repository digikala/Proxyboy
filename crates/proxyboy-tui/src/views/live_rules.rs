//! `LiveRules` of `crates/proxyboy-app/src/views/live_rules.rs`
//! (`src/components/LiveRules.tsx`): what Proxyboy is doing to the traffic right now, one
//! chip per tool that has rules switched on, and on the right how many hosts are left
//! encrypted. Shown on capture only.
//!
//! The strip wraps as the app's `flex-wrap` does. Each chip and the skipped-hosts button
//! is a stop of the Tab order; Enter or Space presses the one with the focus, a click
//! presses any. An exposed port in trouble keeps its reason in `title` (the app's
//! tooltip).

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent};
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use proxyboy_logic::tools::{live_rules, LivePort};

use crate::actions::{self, Action};
use crate::model::frame::Target;
use crate::model::ui::{ConnectPart, RuleToolView, ToolTarget, View};
use crate::model::{Focus, Model};
use crate::theme::Theme;
use crate::widgets::caption::caption;
use crate::widgets::live_chip::{live_chip, LiveChip, Tone};
use crate::widgets::{click, cols, is_activate, width};

/// What a press on an item of the strip does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveItem {
    /// A tool's screen.
    Tool(RuleToolView),
    /// Exposed ports, at one of its rules when given.
    Port(Option<String>),
    /// Connect, at the Skip setting.
    Skipped,
}

/// What the strip keeps between draws (`model.frame.live`): the item the keyboard is on,
/// by its place in the strip, and where each item was drawn.
#[derive(Clone, Debug, Default)]
pub struct LiveState {
    pub stop: usize,
    hits: Vec<(Rect, usize)>,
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

/// The chips of the strip now, in order, each with what it does.
fn chips(model: &Model) -> Vec<(LiveChip, LiveItem)> {
    let app = &model.app;
    let live = live_rules(
        app.rules.as_ref(),
        app.status.as_ref().map(|status| &status.engine),
    );
    let mut chips = Vec::new();
    for (verb, count, tool) in [
        ("mock", live.mock, RuleToolView::Mock),
        ("redirect", live.redirect, RuleToolView::Redirect),
        ("script", live.script, RuleToolView::Script),
    ] {
        if count > 0 {
            let chip = live_chip()
                .verb(verb)
                .text(format!("{count} on"))
                .clickable(true);
            chips.push((chip, LiveItem::Tool(tool)));
        }
    }
    let open: Vec<&LivePort> = live
        .ports
        .iter()
        .filter(|port| reason(port).is_none())
        .collect();
    if !open.is_empty() {
        let chip = live_chip()
            .verb("expose")
            .text(ports_label(&open))
            .clickable(true);
        chips.push((chip, LiveItem::Port(None)));
    }
    for port in live.ports.iter().filter(|port| reason(port).is_some()) {
        let tone = if given(&port.error).is_some() {
            Tone::Err
        } else {
            Tone::Warn
        };
        let mut chip = live_chip()
            .verb("expose")
            .tone(tone)
            .text(format!(":{}", port.port))
            .clickable(true);
        if let Some(reason) = reason(port) {
            chip = chip.title(reason);
        }
        chips.push((chip, LiveItem::Port(Some(port.rule_id.clone()))));
    }
    chips
}

/// Every stop of the strip, in Tab order: the chips, then the skipped hosts.
fn items(model: &Model) -> Vec<LiveItem> {
    let mut items: Vec<LiveItem> = chips(model).into_iter().map(|(_, item)| item).collect();
    items.push(LiveItem::Skipped);
    items
}

fn skipped(model: &Model) -> usize {
    model
        .app
        .settings
        .as_ref()
        .map_or(0, |settings| settings.ssl_exclude.len())
}

/// `ml-auto`, `px-3.5`, `gap-2`.
const PAD: u16 = 1;
const GAP: u16 = 1;
const CAPTION: &str = "LIVE RULES";
const NOTHING: &str = "no rules on";

/// What the strip lays out, before the skipped hosts at the right.
enum Piece {
    Caption,
    Chip(usize),
    Nothing,
    Skipped,
}

/// Where each piece goes: its line, column and width. The skipped hosts sit at the right
/// end of the last line, or alone on the next one when they do not fit.
fn layout(model: &Model, columns: u16) -> Vec<(Piece, u16, u16, u16)> {
    let chips = chips(model);
    let mut pieces = vec![(Piece::Caption, width(CAPTION) as u16)];
    pieces.extend(
        chips
            .iter()
            .enumerate()
            .map(|(i, (chip, _))| (Piece::Chip(i), chip.width())),
    );
    if chips.is_empty() {
        pieces.push((Piece::Nothing, width(NOTHING) as u16));
    }
    let right = columns.saturating_sub(PAD);
    let mut placed = Vec::new();
    let (mut x, mut line) = (PAD, 0u16);
    for (i, (piece, w)) in pieces.into_iter().enumerate() {
        let start = if i == 0 { x } else { x + GAP };
        if i > 0 && start + w > right {
            line += 1;
            x = PAD;
        } else {
            x = start;
        }
        let w = w.min(right.saturating_sub(x));
        placed.push((piece, line, x, w));
        x += w;
    }
    let w = width(&skipped_label(skipped(model))) as u16;
    if x + GAP + w > right {
        line += 1;
    }
    let at = right.saturating_sub(w).max(PAD);
    placed.push((Piece::Skipped, line, at, w.min(right.saturating_sub(at))));
    placed
}

/// The rows the strip takes at `columns`.
pub fn height(model: &Model, columns: u16) -> u16 {
    layout(model, columns)
        .last()
        .map_or(1, |(_, line, _, _)| line + 1)
}

/// The focus came to the strip by Tab (or Shift+Tab): its first (or last) item.
pub fn entered(model: &mut Model, forward: bool) {
    if model.focus != Focus::LiveRules {
        return;
    }
    model.frame.live.stop = if forward {
        0
    } else {
        items(model).len().saturating_sub(1)
    };
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    f.render_widget(Block::new().style(theme.page()), area);
    model.frame.hit.push(area, Target::Region(Focus::LiveRules));
    let count = items(model).len();
    if model.frame.live.stop >= count {
        model.frame.live.stop = count.saturating_sub(1);
    }
    let focus = model.focus == Focus::LiveRules;
    let stop = model.frame.live.stop;
    let chips = chips(model);
    let skipped_stop = chips.len();
    let mut hits = Vec::new();
    for (piece, line, x, w) in layout(model, area.width) {
        let y = area.y + line;
        if y >= area.bottom() {
            break;
        }
        let rect = cols(Rect::new(area.x, y, area.width, 1), x, w);
        match piece {
            Piece::Caption => {
                f.render_widget(Paragraph::new(caption(CAPTION, theme)), rect);
            }
            Piece::Chip(i) => {
                let chip = chips[i].0.clone().focused(focus && stop == i);
                chip.draw(f, rect, theme);
                hits.push((rect, i));
            }
            Piece::Nothing => {
                f.render_widget(
                    Paragraph::new(Span::styled(NOTHING, theme.dim_text())),
                    rect,
                );
            }
            Piece::Skipped => {
                let style = if focus && stop == skipped_stop {
                    super::focused(theme.text(), theme)
                } else {
                    theme.dim_text()
                };
                let label =
                    crate::widgets::truncate(&skipped_label(skipped(model)), rect.width as usize);
                f.render_widget(Paragraph::new(Span::styled(label, style)), rect);
                hits.push((rect, skipped_stop));
            }
        }
    }
    model.frame.live.hits = hits;
}

/// `openTool` and the skipped hosts' button.
fn press(model: &mut Model, item: LiveItem) {
    model.dirty |= match item {
        LiveItem::Tool(tool) => model.ui.open_tool_view(tool, ToolTarget::default()),
        LiveItem::Port(rule_id) => model.ui.open_tool_view(
            RuleToolView::Expose,
            ToolTarget {
                rule_id,
                ..ToolTarget::default()
            },
        ),
        LiveItem::Skipped => model.ui.open_connect(Some(ConnectPart::Skip)),
    };
}

/// A key while the strip has the focus; true when the strip took it.
pub fn handle_key(model: &mut Model, key: &KeyEvent, _event: &Event) -> bool {
    if actions::is(Action::Quit, key) {
        return false;
    }
    let items = items(model);
    let stop = model.frame.live.stop.min(items.len().saturating_sub(1));
    let back = key.code == KeyCode::BackTab
        || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT));
    if back {
        if stop == 0 {
            return false;
        }
        model.frame.live.stop = stop - 1;
        model.dirty = true;
        return true;
    }
    if key.code == KeyCode::Tab {
        if stop + 1 >= items.len() {
            return false;
        }
        model.frame.live.stop = stop + 1;
        model.dirty = true;
        return true;
    }
    if is_activate(key) {
        if let Some(item) = items.get(stop).cloned() {
            press(model, item);
        }
        return true;
    }
    false
}

/// A click on a chip or the skipped hosts presses it, without taking the keyboard (the
/// app's `prevent_default` on the press). True when the strip took it.
pub fn handle_mouse(model: &mut Model, _mouse: &MouseEvent, event: &Event) -> bool {
    if model.ui.view != View::Capture {
        return false;
    }
    let Some(at) = click(event) else {
        return false;
    };
    let Some(index) = model
        .frame
        .live
        .hits
        .iter()
        .find(|(rect, _)| rect.contains(at))
        .map(|(_, i)| *i)
    else {
        return false;
    };
    if let Some(item) = items(model).get(index).cloned() {
        press(model, item);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::Msg;
    use crate::views::test;
    use crate::widgets::test::{click_at, press, press_with, render, theme};
    use proxyboy_core::Rules;

    fn strip(model: &mut Model, columns: u16) -> String {
        let t = theme();
        let rows = height(model, columns);
        render(columns, rows, |f| {
            draw(f, Rect::new(0, 0, columns, rows), model, &t)
        })
    }

    /// The mock's rules (`--mock --seed 1`), two hosts skipped and one port that could
    /// not open.
    fn rules_on() -> Model {
        let mut model = test::model(120, 40);
        let settings = proxyboy_core::Settings {
            ssl_exclude: vec!["bank.example".into(), "*.apple.com".into()],
            ..Default::default()
        };
        model.app.settings = Some(settings);
        if let Some(status) = model.app.status.as_mut() {
            status.engine.exposed_listeners = vec![proxyboy_core::engine::ExposedListenerStatus {
                rule_id: "mock-expose-8888".into(),
                local_port: 8888,
                error: Some("Port 8888 is already in use".into()),
                warning: None,
            }];
        }
        model
    }

    #[test]
    fn the_strip_with_rules_on_at_three_widths() {
        let mut model = rules_on();
        insta::assert_snapshot!("rules_on_80", strip(&mut model, 80));
        insta::assert_snapshot!("rules_on_120", strip(&mut model, 120));
        insta::assert_snapshot!("rules_on_200", strip(&mut model, 200));
    }

    #[test]
    fn the_strip_with_no_rules_at_three_widths() {
        let mut model = test::model(120, 40);
        model.app.rules = Some(Rules::default());
        insta::assert_snapshot!("no_rules_80", strip(&mut model, 80));
        insta::assert_snapshot!("no_rules_120", strip(&mut model, 120));
        insta::assert_snapshot!("no_rules_200", strip(&mut model, 200));
    }

    #[test]
    fn a_click_on_a_chip_opens_its_tool() {
        let mut model = rules_on();
        let _ = strip(&mut model, 120);
        let at = |model: &Model, i: usize| model.frame.live.hits[i].0;
        assert!(matches!(
            chips(&model)[0].1,
            LiveItem::Tool(RuleToolView::Mock)
        ));
        let mock = at(&model, 0);
        model.update(Msg::Term(click_at(mock.x + 2, mock.y)));
        assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));

        // The port in trouble opens Exposed ports at its rule.
        let mut model = rules_on();
        let _ = strip(&mut model, 120);
        let troubled = chips(&model)
            .iter()
            .position(|(_, item)| *item == LiveItem::Port(Some("mock-expose-8888".into())))
            .unwrap();
        assert_eq!(
            chips(&model)[troubled].0.title.as_deref(),
            Some("Port 8888 is already in use")
        );
        let port = at(&model, troubled);
        model.update(Msg::Term(click_at(port.x + 2, port.y)));
        assert_eq!(model.ui.view, View::Rule(RuleToolView::Expose));
        // The screen took the request as it opened (WP11).
        let request = crate::screens::rules::test::request(&model).unwrap();
        assert_eq!(request.rule_id.as_deref(), Some("mock-expose-8888"));

        // The skipped hosts open Connect at Skip.
        let mut model = rules_on();
        let _ = strip(&mut model, 120);
        let last = *model.frame.live.hits.last().unwrap();
        model.update(Msg::Term(click_at(last.0.x + 1, last.0.y)));
        assert_eq!(model.ui.view, View::Connect);
    }

    #[test]
    fn tab_walks_the_chips_and_enter_presses_one() {
        let mut model = rules_on();
        let _ = strip(&mut model, 120);
        let count = items(&model).len();
        model.focus = Focus::TopBar(crate::model::TopStop::Clear);
        model.update(Msg::Term(press(KeyCode::Tab)));
        assert_eq!(model.focus, Focus::LiveRules);
        assert_eq!(model.frame.live.stop, 0);
        for i in 1..count {
            model.update(Msg::Term(press(KeyCode::Tab)));
            assert_eq!((model.focus, model.frame.live.stop), (Focus::LiveRules, i));
        }
        model.update(Msg::Term(press(KeyCode::Tab)));
        assert_ne!(model.focus, Focus::LiveRules);
        model.update(Msg::Term(press_with(KeyCode::Tab, KeyModifiers::SHIFT)));
        assert_eq!(
            (model.focus, model.frame.live.stop),
            (Focus::LiveRules, count - 1)
        );
        model.update(Msg::Term(press_with(KeyCode::Tab, KeyModifiers::SHIFT)));
        model.update(Msg::Term(press(KeyCode::Enter)));
        assert!(matches!(model.ui.view, View::Rule(_)));
    }

    #[test]
    fn the_skipped_hosts_are_counted_in_words() {
        assert_eq!(skipped_label(0), "HTTPS decrypted · no hosts skipped");
        assert_eq!(skipped_label(1), "HTTPS decrypted · 1 host skipped");
        assert_eq!(skipped_label(3), "HTTPS decrypted · 3 hosts skipped");
        let port = |error: Option<&str>, warning: Option<&str>| LivePort {
            port: 4000,
            rule_id: "r".into(),
            error: error.map(Into::into),
            warning: warning.map(Into::into),
        };
        assert_eq!(reason(&port(Some(""), Some(""))), None);
        assert_eq!(reason(&port(Some(""), Some("slow"))), Some("slow"));
        let (a, b) = (
            port(None, None),
            LivePort {
                port: 8888,
                ..port(None, None)
            },
        );
        assert_eq!(ports_label(&[&a, &b]), ":4000 :8888");
    }
}
