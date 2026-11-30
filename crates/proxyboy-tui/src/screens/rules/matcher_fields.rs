//! `MatcherFields` of `crates/proxyboy-app/src/screens/rules/matcher_fields.rs`
//! (MatcherFields.tsx): which requests a rule takes. Method, URL, how the URL is read,
//! and whether what lies below the path counts too. Under them, how many of the captured
//! flows it takes right now, and a field to try one more URL against it.
//!
//! The fields edit the matcher of the editor's draft and show the draft again when it
//! changes (`show`, from the editor's `sync`). The mode's hint is the select's tooltip in
//! the app; there is no hover here, so it is not shown.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_core::rules::matcher::{MatchMode, Matcher};
use proxyboy_logic::filters::matches_url;

use super::editor::{self, Env};
use super::specs::MatcherSpec;
use crate::actions::{self, Action};
use crate::model::flows::Flows;
use crate::model::frame::{FrameState, Target};
use crate::model::rules::{RuleBase, RuleEditor, RuleHit, RuleStats, RuleStop};
use crate::model::{Focus, ScreenPart};
use crate::theme::Theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::select::{select, SelectOption};
use crate::widgets::{caption, truncate, width, wrap, WidgetEvent};

const METHODS: [&str; 8] = [
    "ANY", "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS",
];

/// `MODES`: how the URL is read, its label, and the hint on the select (shown in the
/// status bar while the select has the focus).
const MODES: [(MatchMode, &str, &str, &str); 3] = [
    (
        MatchMode::Wildcard,
        "wildcard",
        "Wildcard",
        "* is any text, ? is one character.",
    ),
    (
        MatchMode::Regex,
        "regex",
        "Regex",
        "A regular expression, tested against the whole URL.",
    ),
    (
        MatchMode::Exact,
        "exact",
        "Exact URL",
        "The URL has to be identical, query included.",
    ),
];

/// The hint of the mode chosen in the select, by its id.
pub fn mode_hint(id: Option<&str>) -> Option<&'static str> {
    let id = id?;
    MODES
        .iter()
        .find(|(_, m, ..)| *m == id)
        .map(|(.., hint)| *hint)
}

const SUBPATHS: &str = "Include everything below this path";

fn mode_id(mode: MatchMode) -> &'static str {
    MODES
        .iter()
        .find(|(m, ..)| *m == mode)
        .map_or(MODES[0].1, |(_, id, ..)| id)
}

/// The methods, and the rule's own when it is none of them.
fn method_options(method: &str) -> Vec<SelectOption> {
    let mut options: Vec<SelectOption> = METHODS
        .iter()
        .map(|m| SelectOption::new(*m, if *m == "ANY" { "Any" } else { m }))
        .collect();
    if !METHODS.contains(&method) {
        options.push(SelectOption::new(method, method));
    }
    options
}

fn mode_options() -> Vec<SelectOption> {
    MODES
        .iter()
        .map(|(_, id, label, _)| SelectOption::new(*id, *label))
        .collect()
}

fn stop(stop: RuleStop) -> Focus {
    Focus::Screen(ScreenPart::Rule(stop))
}

/// The fields show the draft's matcher.
pub fn show<T: RuleBase>(e: &mut RuleEditor<T>, matcher: &Matcher) {
    if e.url.text() != matcher.url {
        e.url.set_text(matcher.url.clone());
    }
    let options = method_options(&matcher.method);
    if e.method.options != options && !e.method.open {
        let focused = e.method.focused;
        e.method = select(options, &matcher.method).focused(focused);
    } else if e.method.value() != Some(matcher.method.as_str()) {
        e.method.selected = e
            .method
            .options
            .iter()
            .position(|o| o.value == matcher.method);
    }
    if e.mode.options.is_empty() {
        e.mode = select(mode_options(), mode_id(matcher.mode));
    } else if e.mode.value() != Some(mode_id(matcher.mode)) {
        e.mode.selected = MODES.iter().position(|(m, ..)| *m == matcher.mode);
    }
}

/// "matches N of M captured flows", and whether it takes any.
fn counted(stats: &mut RuleStats, flows: &Flows, matcher: &Matcher) -> (String, bool) {
    let (count, total) = stats.match_count(matcher, flows);
    let flows_word = if total == 1 { "flow" } else { "flows" };
    (
        format!("matches {count} of {total} captured {flows_word}"),
        count > 0,
    )
}

/// Whether the checkbox and the count share a row at `width` (`flex-wrap`, the count
/// `ml-auto`): otherwise the count goes under it.
fn checks_rows(matcher: &Matcher, counted: &str, width_: u16) -> u16 {
    let check = checkbox(false, SUBPATHS).width();
    if matcher.mode == MatchMode::Regex || check + 2 + width(counted) as u16 <= width_ {
        1
    } else {
        2
    }
}

/// The rows the fields take at `width`.
pub fn height<T: RuleBase>(
    m: &MatcherSpec<T>,
    matcher: &Matcher,
    stats: &mut RuleStats,
    flows: &Flows,
    width_: u16,
) -> u16 {
    let caption = u16::from(m.caption.is_some());
    let hint = m
        .hint
        .map_or(0, |hint| wrap(hint, width_ as usize).len() as u16);
    let (text, _) = counted(stats, flows, matcher);
    // Labels and controls, the checks and the count, the sample.
    caption + 2 + checks_rows(matcher, &text, width_) + hint + 1
}

/// Draws the fields of the draft in `area`.
#[allow(clippy::too_many_arguments)]
pub fn draw<T: RuleBase>(
    f: &mut Frame,
    area: Rect,
    e: &mut RuleEditor<T>,
    m: &MatcherSpec<T>,
    stats: &mut RuleStats,
    flows: &Flows,
    focus: Focus,
    hit: &mut FrameState,
    theme: &Theme,
) {
    let Some(matcher) = e.draft.as_ref().map(|d| (m.get)(d).clone()) else {
        return;
    };
    let (counted, takes_any) = counted(stats, flows, &matcher);
    let mut y = area.y;
    let row = |y: u16, h: u16| {
        Rect::new(
            area.x,
            y,
            area.width,
            h.min(area.bottom().saturating_sub(y)),
        )
    };
    if let Some(text) = m.caption {
        caption::draw(f, row(y, 1), text, theme);
        y += 1;
    }

    // Method, URL, Match on one row, labels above.
    e.method.focused = focus == stop(RuleStop::Method);
    e.mode.focused = focus == stop(RuleStop::Mode);
    e.url.focused = focus == stop(RuleStop::Url);
    let method_w = e.method.width().min(area.width / 3);
    let mode_w = e.mode.width().min(area.width / 3);
    let url_w = area.width.saturating_sub(method_w + mode_w + 2);
    let label = |f: &mut Frame, at: Rect, text: &str, on: bool| {
        let style = if on {
            theme.focused_border()
        } else {
            theme.muted_text()
        };
        f.render_widget(
            Paragraph::new(Span::styled(truncate(text, at.width as usize), style)),
            at,
        );
    };
    let method_area = Rect::new(area.x, y, method_w, 2);
    let url_area = Rect::new(area.x + method_w + 1, y, url_w, 2);
    let mode_area = Rect::new(area.x + method_w + 1 + url_w + 1, y, mode_w, 2);
    label(
        f,
        Rect::new(method_area.x, y, method_w, 1),
        "Method",
        e.method.focused,
    );
    e.method
        .draw(f, Rect::new(method_area.x, y + 1, method_w, 1), theme);
    e.url.draw(f, url_area, theme);
    label(
        f,
        Rect::new(mode_area.x, y, mode_w, 1),
        "Match",
        e.mode.focused,
    );
    e.mode
        .draw(f, Rect::new(mode_area.x, y + 1, mode_w, 1), theme);
    hit.hit
        .push(method_area, Target::Rule(RuleHit::Stop(RuleStop::Method)));
    hit.hit
        .push(url_area, Target::Rule(RuleHit::Stop(RuleStop::Url)));
    hit.hit
        .push(mode_area, Target::Rule(RuleHit::Stop(RuleStop::Mode)));
    y += 2;

    // The checks and, at the right, how many captured flows it takes: lime when it
    // takes any, since that is Proxyboy about to act.
    let counted_style = if takes_any {
        theme.signal_text()
    } else {
        theme.dim_text()
    };
    let counted_w = (width(&counted) as u16).min(area.width);
    let two_rows = checks_rows(&matcher, &counted, area.width) == 2;
    if matcher.mode != MatchMode::Regex {
        let check =
            checkbox(matcher.include_subpaths, SUBPATHS).focused(focus == stop(RuleStop::Subpaths));
        let w = check.width().min(area.width);
        let at = Rect::new(area.x, y, w, 1);
        f.render_widget(Paragraph::new(check.line(theme, w)), at);
        hit.hit
            .push(at, Target::Rule(RuleHit::Stop(RuleStop::Subpaths)));
        if two_rows {
            y += 1;
        }
    }
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate(&counted, counted_w as usize),
            counted_style,
        )),
        Rect::new(area.right().saturating_sub(counted_w), y, counted_w, 1),
    );
    y += 1;

    if let Some(text) = m.hint {
        for line in wrap(text, area.width as usize) {
            f.render_widget(
                Paragraph::new(Span::styled(line, theme.muted_text())),
                row(y, 1),
            );
            y += 1;
        }
    }

    // One more URL, tried against the rule.
    e.sample.focused = focus == stop(RuleStop::Sample);
    let sample = e.sample.text().trim().to_string();
    let verdict = (!sample.is_empty()).then(|| {
        matches_url(
            matcher.url.trim(),
            matcher.mode,
            matcher.include_subpaths,
            &sample,
        )
    });
    let verdict_w = verdict.map_or(0, |ok| if ok { 8 } else { 9 });
    let sample_area = Rect::new(area.x, y, area.width.saturating_sub(verdict_w), 1);
    e.sample.draw(f, sample_area, theme);
    hit.hit
        .push(sample_area, Target::Rule(RuleHit::Stop(RuleStop::Sample)));
    if let Some(ok) = verdict {
        let (text, style) = if ok {
            ("matches", theme.signal_text())
        } else {
            ("no match", theme.err_text())
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(text, style))),
            Rect::new(sample_area.right() + 1, y, verdict_w - 1, 1),
        );
    }
}

/// The open select's list, drawn over everything.
pub fn draw_popups<T: RuleBase>(f: &mut Frame, frame: Rect, e: &RuleEditor<T>, theme: &Theme) {
    if e.method.open {
        e.method.draw_popup(f, frame, theme);
    }
    if e.mode.open {
        e.mode.draw_popup(f, frame, theme);
    }
}

/// Whether a select's list is open: it owns the keys and the next click.
pub fn popup_open<T: RuleBase>(e: &RuleEditor<T>) -> bool {
    e.method.open || e.mode.open
}

fn patch<T: RuleBase>(
    e: &mut RuleEditor<T>,
    m: &MatcherSpec<T>,
    env: &mut Env,
    change: impl FnOnce(&mut Matcher),
) {
    let get_mut = m.get_mut;
    editor::edit(e, env, |rule| change(get_mut(rule)));
}

/// A key on one of the fields; false when it is not theirs (Tab, Esc out of a field, the
/// window's Ctrl keys).
pub fn handle_key<T: RuleBase>(
    e: &mut RuleEditor<T>,
    m: &MatcherSpec<T>,
    env: &mut Env,
    at: RuleStop,
    key: &KeyEvent,
    event: &Event,
) -> bool {
    // A select's open list owns the keys, all but quitting.
    if popup_open(e) {
        if actions::is(Action::Quit, key) {
            return false;
        }
        let picked = if e.method.open {
            e.method.handle(event).map(|ev| (true, ev))
        } else {
            e.mode.handle(event).map(|ev| (false, ev))
        };
        if let Some((is_method, WidgetEvent::Selected(i))) = picked {
            if is_method {
                if let Some(option) = e.method.options.get(i) {
                    let method = option.value.clone();
                    patch(e, m, env, |matcher| matcher.method = method);
                }
            } else if let Some((mode, ..)) = MODES.get(i) {
                let mode = *mode;
                patch(e, m, env, |matcher| matcher.mode = mode);
            }
        }
        *env.dirty = true;
        return true;
    }
    if super::window_key(key) || matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::Esc)
    {
        return false;
    }
    e.method.focused = at == RuleStop::Method;
    e.mode.focused = at == RuleStop::Mode;
    e.url.focused = at == RuleStop::Url;
    e.sample.focused = at == RuleStop::Sample;
    match at {
        RuleStop::Method | RuleStop::Mode => {
            let select = if at == RuleStop::Method {
                &mut e.method
            } else {
                &mut e.mode
            };
            if select.handle(event).is_some() {
                *env.dirty = true;
                return true;
            }
            false
        }
        RuleStop::Url => match e.url.handle(event) {
            Some(WidgetEvent::Changed) => {
                let url = e.url.text().to_string();
                patch(e, m, env, |matcher| matcher.url = url);
                true
            }
            Some(_) => true,
            None => {
                // Letters and the field's own keys stay in the field.
                *env.dirty = true;
                !key.modifiers.contains(KeyModifiers::CONTROL)
            }
        },
        RuleStop::Sample => {
            let handled = e.sample.handle(event).is_some();
            *env.dirty = true;
            handled || !key.modifiers.contains(KeyModifiers::CONTROL)
        }
        RuleStop::Subpaths if crate::widgets::is_activate(key) => {
            patch(e, m, env, |matcher| {
                matcher.include_subpaths = !matcher.include_subpaths
            });
            true
        }
        _ => false,
    }
}

/// A click on one of the fields: it takes the focus (a select opens, the URL places its
/// cursor); the checkbox ticks.
pub fn click<T: RuleBase>(
    e: &mut RuleEditor<T>,
    m: &MatcherSpec<T>,
    env: &mut Env,
    at: RuleStop,
    event: &Event,
) {
    *env.focus = stop(at);
    *env.dirty = true;
    match at {
        RuleStop::Method => {
            e.method.focused = true;
            let _ = e.method.handle(event);
        }
        RuleStop::Mode => {
            e.mode.focused = true;
            let _ = e.mode.handle(event);
        }
        RuleStop::Url => {
            e.url.focused = true;
            let _ = e.url.handle(event);
        }
        RuleStop::Sample => {
            e.sample.focused = true;
            let _ = e.sample.handle(event);
        }
        RuleStop::Subpaths => patch(e, m, env, |matcher| {
            matcher.include_subpaths = !matcher.include_subpaths
        }),
        _ => {}
    }
}

/// A click while a select's list is open: an option is chosen, anywhere else closes it.
pub fn click_popup<T: RuleBase>(
    e: &mut RuleEditor<T>,
    m: &MatcherSpec<T>,
    env: &mut Env,
    event: &Event,
) {
    let is_method = e.method.open;
    let picked = if is_method {
        e.method.handle(event)
    } else {
        e.mode.handle(event)
    };
    if let Some(WidgetEvent::Selected(i)) = picked {
        if is_method {
            if let Some(option) = e.method.options.get(i) {
                let method = option.value.clone();
                patch(e, m, env, |matcher| matcher.method = method);
            }
        } else if let Some((mode, ..)) = MODES.get(i) {
            let mode = *mode;
            patch(e, m, env, |matcher| matcher.mode = mode);
        }
    }
    *env.dirty = true;
}

/// A paste into the focused field.
pub fn paste<T: RuleBase>(
    e: &mut RuleEditor<T>,
    m: &MatcherSpec<T>,
    env: &mut Env,
    at: RuleStop,
    text: &str,
) {
    let event = Event::Paste(text.to_string());
    match at {
        RuleStop::Url => {
            if e.url.handle(&event) == Some(WidgetEvent::Changed) {
                let url = e.url.text().to_string();
                patch(e, m, env, |matcher| matcher.url = url);
            }
        }
        RuleStop::Sample => {
            let _ = e.sample.handle(&event);
            *env.dirty = true;
        }
        _ => {}
    }
}
