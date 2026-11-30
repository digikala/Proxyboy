//! `TryIt` of `crates/proxyboy-app/src/screens/redirect/try_it.rs` (TryIt.tsx): "TRY IT
//! ON A CAPTURED FLOW", one of the flows the rule takes, and the address the engine
//! would send it to. The engine works it out with the code its pipeline uses
//! (`HostRequest::PreviewRedirect`, the app's `Host::preview_redirect`), so nothing here
//! guesses at it.
//!
//! The app asks once the fields have rested 200 ms and drops the answer to a question
//! the fields have moved on from; here the question waits two ticks of the loop, and an
//! answer counts only when it is the newest question's and no other is waiting.

use crossterm::event::Event;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_core::rules::matcher::{CompiledMatcher, Matcher};
use proxyboy_core::rules::RedirectRule;
use proxyboy_core::FlowSummary;
use proxyboy_logic::redirect_parts::{diff_url, normalize_redirect};

use super::{passes, PanelLayout, RedirectPanel, RedirectStop, Rows};
use crate::model::flows::Flows;
use crate::model::frame::Target;
use crate::model::rules::{RuleEditor, RuleHit, RuleStop};
use crate::model::{Focus, ScreenPart};
use crate::msg::HostRequest;
use crate::screens::rules::editor::Env;
use crate::theme::Theme;
use crate::widgets::select::SelectOption;
use crate::widgets::{caption, truncate, width, WidgetEvent};

/// How many of the matching flows the picker offers: the newest.
const OFFERED: usize = 200;
/// How long the fields must rest before the engine is asked again: 200 ms.
const DEBOUNCE_TICKS: u64 = 200 / crate::model::TICK_MS;
/// The widest the picker grows (420 px in the app).
const PICKER_MAX: u16 = 58;
const CAPTION: &str = "Try it on a captured flow";
const NONE_MATCHES: &str = "None of the captured flows matches this redirect yet.";

/// The engine's answer, and the address it answers for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub url: String,
    pub sent: Result<String, String>,
}

/// The flow shown: the one chosen while it still matches, otherwise the newest.
pub(super) fn flow(p: &RedirectPanel) -> Option<&FlowSummary> {
    p.offered
        .iter()
        .find(|flow| Some(flow.id) == p.chosen)
        .or_else(|| p.offered.first())
}

/// The answer shown against the flow shown.
pub(super) fn shown_sent(p: &RedirectPanel) -> Option<&Result<String, String>> {
    let flow = flow(p)?;
    p.preview
        .as_ref()
        .filter(|preview| preview.url == flow.url)
        .map(|preview| &preview.sent)
}

/// The newest `OFFERED` of `taken` that `matcher` takes, newest first: as the engine
/// decides it, as the match count beside the fields does.
fn offered(matcher: &Matcher, taken: &[u64], flows: &Flows) -> Vec<FlowSummary> {
    if matcher.url.trim().is_empty() {
        return Vec::new();
    }
    let compiled = CompiledMatcher::new(matcher);
    taken
        .iter()
        .rev()
        .filter_map(|id| flows.by_id.get(id))
        .filter(|flow| compiled.matches(&flow.method, &flow.url))
        .take(OFFERED)
        .cloned()
        .collect()
}

/// `#{id} {method} {path}`
fn option_label(flow: &FlowSummary) -> String {
    format!("#{} {} {}", flow.id, flow.method, flow.path)
}

/// Follows the draft and the captured flows: what is offered, what the picker shows,
/// and what the engine is asked.
pub(super) fn sync(e: &mut RuleEditor<RedirectRule>, env: &mut Env) {
    let Some(rule) = e.draft.clone() else {
        return;
    };
    let p = &mut e.redirect;
    let generation = env.stats.generation;
    if p.taken.0 != generation {
        let flows = env.flows;
        p.taken = (
            generation,
            flows
                .order
                .iter()
                .copied()
                .filter(|id| flows.by_id.contains_key(id))
                .collect(),
        );
    }
    let wanted = Some((generation, rule.matcher.clone()));
    if p.offered_for != wanted {
        p.offered = offered(&rule.matcher, &p.taken.1, env.flows);
        p.offered_for = wanted;
        *env.dirty = true;
    }

    let options: Vec<SelectOption> = p
        .offered
        .iter()
        .map(|flow| SelectOption::new(flow.id.to_string(), option_label(flow)))
        .collect();
    if p.picker.options != options {
        p.picker.options = options;
        p.picker.highlighted = p
            .picker
            .highlighted
            .min(p.picker.options.len().saturating_sub(1));
        p.picker.offset = 0;
        if p.picker.options.is_empty() {
            p.picker.open = false;
        }
        *env.dirty = true;
    }
    let shown = flow(p).map(|flow| (flow.id.to_string(), flow.url.clone()));
    let selected = shown
        .as_ref()
        .and_then(|(id, _)| p.picker.options.iter().position(|o| o.value == *id));
    if p.picker.selected != selected {
        p.picker.selected = selected;
        *env.dirty = true;
    }

    // As the draft would be saved: what the preview shows is what Save would give.
    let url = shown.map(|(_, url)| url);
    let asking = (normalize_redirect(&rule), url.clone());
    if p.asked.as_ref() != Some(&asking) {
        p.asked = Some(asking);
        match url {
            None => {
                p.preview = None;
                p.asking = None;
            }
            Some(_) => p.asking = Some(env.now + DEBOUNCE_TICKS),
        }
        *env.dirty = true;
    }
    if p.asking.is_some_and(|due| env.now >= due) {
        p.asking = None;
        if let Some((rule, Some(url))) = p.asked.clone() {
            p.in_flight.push_back(url.clone());
            env.requests
                .push(HostRequest::PreviewRedirect(Box::new(rule), url));
        }
    }
}

/// The engine's answer to the oldest question in flight; shown when no newer one is
/// in flight or waiting.
pub(super) fn answered(
    e: &mut RuleEditor<RedirectRule>,
    env: &mut Env,
    sent: Result<String, String>,
) {
    let p = &mut e.redirect;
    let Some(url) = p.in_flight.pop_front() else {
        return;
    };
    if p.in_flight.is_empty() && p.asking.is_none() {
        p.preview = Some(Preview { url, sent });
        *env.dirty = true;
    }
}

/// Whether the picker goes under the caption: `flex-wrap`, with no room beside it.
pub(super) fn picker_wraps(p: &RedirectPanel, width_: u16) -> bool {
    flow(p).is_some() && width(CAPTION) as u16 + 2 + picker_width(p, width_) > width_
}

fn picker_width(p: &RedirectPanel, width_: u16) -> u16 {
    p.picker.width().min(PICKER_MAX).min(width_)
}

pub(super) fn draw(
    f: &mut Frame,
    rows: &Rows,
    l: &PanelLayout,
    e: &mut RuleEditor<RedirectRule>,
    focus: Focus,
    env: &mut Env,
    theme: &Theme,
) {
    let w = rows.area.width;
    let p = &mut e.redirect;
    if let Some(at) = rows.at(l.try_head) {
        caption::draw(
            f,
            Rect::new(at.x, at.y, (width(CAPTION) as u16).min(w), 1),
            CAPTION,
            theme,
        );
    }
    let Some(shown) = flow(p).cloned() else {
        if let Some(at) = rows.at(l.body) {
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate(NONE_MATCHES, w as usize),
                    theme.muted_text(),
                )),
                at,
            );
        }
        return;
    };
    // `ml-auto`: the picker at the right, on the caption's row or under it.
    if let Some(at) = rows.at(l.picker.0) {
        let pw = picker_width(p, w);
        let place = Rect::new(at.right() - pw, at.y, pw, 1);
        p.picker.focused =
            focus == Focus::Screen(ScreenPart::Rule(RuleStop::Redirect(RedirectStop::Picker)));
        p.picker.draw(f, place, theme);
        env.frame.hit.push(
            place,
            Target::Rule(RuleHit::Stop(RuleStop::Redirect(RedirectStop::Picker))),
        );
    }

    // `rounded-lg border border-line bg-panel p-3.5 font-mono`: asked, then sent.
    let border = theme.border();
    let panel = theme.panel_style();
    let edge = |left: &str, right: &str| {
        Line::styled(
            format!("{left}{}{right}", "─".repeat(w.saturating_sub(2) as usize)),
            border,
        )
    };
    if let Some(at) = rows.at(l.body) {
        f.render_widget(Paragraph::new(edge("┌", "┐")).style(panel), at);
    }
    if let Some(at) = rows.at(l.body + 3) {
        f.render_widget(Paragraph::new(edge("└", "┘")).style(panel), at);
    }
    // `grid-cols-[64px_minmax(0,1fr)] gap-x-3`.
    let label_w = 6;
    let room = w.saturating_sub(4 + label_w) as usize;
    let sent: Line = match shown_sent(p) {
        None => Line::styled("…", theme.dim_text()),
        Some(Err(error)) => Line::styled(truncate(error, room), theme.err_text()),
        Some(Ok(sent)) => sent_line(&shown.url, sent, room, theme),
    };
    let asked = Line::styled(truncate(&shown.url, room), theme.muted_text());
    for (dy, label, value) in [(1, "asked", asked), (2, "sent", sent)] {
        let Some(at) = rows.at(l.body + dy) else {
            continue;
        };
        f.buffer_mut().set_style(at, panel);
        let mut spans = vec![
            Span::styled("│ ", border),
            Span::styled(
                format!("{label:<width$}", width = label_w as usize),
                theme.dim_text(),
            ),
        ];
        spans.extend(value.spans);
        f.render_widget(Paragraph::new(Line::from(spans)), at);
        f.render_widget(
            Paragraph::new(Span::styled("│", border)),
            Rect::new(at.right() - 1, at.y, 1, 1),
        );
    }
}

/// `sent`, with the parts that differ from `asked` in semibold signal, clipped to `room`.
fn sent_line(asked: &str, sent: &str, room: usize, theme: &Theme) -> Line<'static> {
    let mut spans = Vec::new();
    let mut left = room;
    let whole = width(sent);
    // Clipped as a whole, the `…` taking the last column.
    let clip = whole > room;
    let mut budget = if clip { room.saturating_sub(1) } else { room };
    for segment in diff_url(asked, sent) {
        if budget == 0 {
            break;
        }
        let text = cut(&segment.text, budget);
        budget -= width(&text);
        left = left.saturating_sub(width(&text));
        let style = if segment.changed {
            theme.signal_text().add_modifier(Modifier::BOLD)
        } else {
            theme.text()
        };
        spans.push(Span::styled(text, style));
    }
    if clip && left > 0 {
        spans.push(Span::styled("…", theme.text()));
    }
    Line::from(spans)
}

/// The start of `text` that fits in `room` columns, without a `…`.
fn cut(text: &str, room: usize) -> String {
    use unicode_width::UnicodeWidthChar as _;
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > room {
            break;
        }
        used += w;
        out.push(ch);
    }
    out
}

// ------------------------------------------------------------------------------ input

fn chose(e: &mut RuleEditor<RedirectRule>, env: &mut Env, picked: Option<WidgetEvent>) {
    if let Some(WidgetEvent::Selected(i)) = picked {
        if let Some(id) = e
            .redirect
            .picker
            .options
            .get(i)
            .and_then(|o| o.value.parse().ok())
        {
            e.redirect.chosen = Some(id);
            // The answer for the other flow is not this one's.
            sync(e, env);
        }
    }
    *env.dirty = true;
}

/// A key on the picker: it opens on Enter, Space and the arrows; open, it owns the keys
/// but quitting, and Escape closes it.
pub(super) fn handle_key(
    e: &mut RuleEditor<RedirectRule>,
    env: &mut Env,
    key: &crossterm::event::KeyEvent,
    event: &Event,
) -> bool {
    if e.redirect.picker.open {
        if crate::actions::is(crate::actions::Action::Quit, key) {
            return false;
        }
        let picked = e.redirect.picker.handle(event);
        chose(e, env, picked);
        return true;
    }
    if passes(key) {
        return false;
    }
    e.redirect.picker.focused = true;
    if e.redirect.picker.handle(event).is_some() {
        *env.dirty = true;
        return true;
    }
    false
}

/// A click on the picker opens its list.
pub(super) fn click(e: &mut RuleEditor<RedirectRule>, event: &Event) {
    e.redirect.picker.focused = true;
    let _ = e.redirect.picker.handle(event);
}

/// A click while the list is open: a flow is chosen, anywhere else closes it.
pub(super) fn click_popup(e: &mut RuleEditor<RedirectRule>, env: &mut Env, event: &Event) {
    let picked = e.redirect.picker.handle(event);
    chose(e, env, picked);
}
