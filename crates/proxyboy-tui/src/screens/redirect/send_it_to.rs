//! `SendItTo` of `crates/proxyboy-app/src/screens/redirect/send_it_to.rs`
//! (SendItTo.tsx): "SEND IT TO", each part of the address as the request arrives, and
//! what it leaves as. The fields are controlled, as in React: they edit the editor's
//! draft and show it again when it changes (`show`, every sync).

use crossterm::event::{Event, KeyModifiers};
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_core::rules::RedirectRule;
use proxyboy_logic::drafts::split_host_url;
use proxyboy_logic::redirect_parts::{arrives_as, Part, PARTS};

use super::{passes, PanelLayout, RedirectStop, Rows};
use crate::model::frame::Target;
use crate::model::rules::{RuleEditor, RuleHit, RuleStop};
use crate::model::{Focus, ScreenPart};
use crate::screens::rules::editor::{self, Env};
use crate::theme::Theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::{caption, truncate, wrap, WidgetEvent};

const PRESERVE_HOST: &str = "Keep the original Host header";

/// The value of a part's "leaves as" field, as the field shows it.
pub(super) fn value_of(rule: &RedirectRule, part: Part) -> String {
    match part {
        Part::Scheme => rule.to_scheme.clone(),
        Part::Host => rule.to_host.clone(),
        Part::Port => rule
            .to_port
            .map(|port| port.to_string())
            .unwrap_or_default(),
        Part::Path => rule.to_path.clone(),
        Part::Query => rule.to_query.clone(),
    }
}

/// The draft with a part's field set to `text`.
pub(super) fn patch_of(rule: &mut RedirectRule, part: Part, text: String) {
    match part {
        Part::Scheme => rule.to_scheme = text,
        Part::Host => rule.to_host = text,
        // Digits only, and never past the last port there is.
        Part::Port => {
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            rule.to_port = (!digits.is_empty()).then(|| {
                digits
                    .bytes()
                    .try_fold(0u32, |n, b| {
                        let n = n * 10 + u32::from(b - b'0');
                        (n <= 65535).then_some(n)
                    })
                    .map_or(65535, |n| n as u16)
            });
        }
        Part::Path => rule.to_path = text,
        Part::Query => rule.to_query = text,
    }
}

/// `{part}` as the row header says it.
fn name(part: Part) -> &'static str {
    match part {
        Part::Scheme => "scheme",
        Part::Host => "host",
        Part::Port => "port",
        Part::Path => "path",
        Part::Query => "query",
    }
}

/// The title of a part's field (`title` of the app), shown in the status bar while the
/// field has the focus.
pub(super) fn title(stop: RedirectStop) -> Option<&'static str> {
    Some(match part_of(stop)? {
        Part::Scheme => "http or https",
        Part::Host => "A host name, or a full URL to split over the empty fields",
        Part::Port => "Empty keeps the port, or takes the new scheme's default (80 or 443)",
        Part::Path => "Replaces the path. With a match ending in /*, the rest of the path is kept: /v1/* to /v2/ sends /v1/users to /v2/users",
        Part::Query => "Replaces the whole query",
    })
}

fn part_of(s: RedirectStop) -> Option<Part> {
    match s {
        RedirectStop::Scheme => Some(Part::Scheme),
        RedirectStop::Host => Some(Part::Host),
        RedirectStop::Port => Some(Part::Port),
        RedirectStop::Path => Some(Part::Path),
        RedirectStop::Query => Some(Part::Query),
        RedirectStop::PreserveHost | RedirectStop::Picker => None,
    }
}

fn stop_of(part: Part) -> RedirectStop {
    match part {
        Part::Scheme => RedirectStop::Scheme,
        Part::Host => RedirectStop::Host,
        Part::Port => RedirectStop::Port,
        Part::Path => RedirectStop::Path,
        Part::Query => RedirectStop::Query,
    }
}

fn index(part: Part) -> usize {
    PARTS.iter().position(|p| *p == part).unwrap_or(0)
}

fn focus_of(s: RedirectStop) -> Focus {
    Focus::Screen(ScreenPart::Rule(RuleStop::Redirect(s)))
}

/// The fields show the draft. A field set under the cursor puts it at the end, as a
/// browser does.
pub(super) fn show(e: &mut RuleEditor<RedirectRule>) {
    let Some(rule) = e.draft.as_ref() else {
        return;
    };
    for (field, part) in e.redirect.fields.iter_mut().zip(PARTS) {
        let value = value_of(rule, part);
        if field.text() != value {
            field.set_text(value);
        }
    }
}

/// A full URL typed or pasted in the host field is split over the fields that are still
/// empty, as the field is left.
pub(super) fn split_host(e: &mut RuleEditor<RedirectRule>, dirty: &mut bool) {
    let Some(rule) = e.draft.as_mut() else {
        return;
    };
    let split = split_host_url(rule);
    if split.to_host != rule.to_host {
        rule.to_scheme = split.to_scheme;
        rule.to_host = split.to_host;
        rule.to_port = split.to_port;
        rule.to_path = split.to_path;
        rule.to_query = split.to_query;
        *dirty = true;
    }
}

// ---------------------------------------------------------------------------- columns

/// The columns of the table inside its border: `px-3.5`, the part (88 px), the arrival,
/// the arrow (24 px), what it leaves as; `gap-x-3` between.
struct Columns {
    part: (u16, u16),
    arrives: (u16, u16),
    arrow: u16,
    leaves: (u16, u16),
}

fn columns(width_: u16) -> Columns {
    let inner = width_.saturating_sub(2);
    let part = (2, 6);
    let rest = inner.saturating_sub(1 + 6 + 2 + 1 + 3);
    let arrives_w = rest / 2;
    let leaves_w = rest - arrives_w;
    let arrives = (part.0 + part.1 + 2, arrives_w);
    let arrow = arrives.0 + arrives_w + 1;
    let leaves = (arrow + 2, leaves_w);
    Columns {
        part,
        arrives,
        arrow,
        leaves,
    }
}

const HEADERS: [&str; 3] = ["Part", "Arrives as", "Leaves as (empty keeps it)"];

/// A column header wraps between words where its column is narrow, as the app's does.
fn header_lines(width_: u16) -> [Vec<String>; 3] {
    let c = columns(width_);
    let lines = |text: &str, w: u16| {
        let mut lines = wrap(&text.to_uppercase(), w.max(1) as usize);
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    };
    [
        lines(HEADERS[0], c.part.1),
        lines(HEADERS[1], c.arrives.1),
        lines(HEADERS[2], c.leaves.1),
    ]
}

pub(super) fn header_height(width_: u16) -> u16 {
    header_lines(width_)
        .iter()
        .map(|lines| lines.len() as u16)
        .max()
        .unwrap_or(1)
}

// ---------------------------------------------------------------------------- drawing

pub(super) fn draw(
    f: &mut Frame,
    rows: &Rows,
    l: &PanelLayout,
    e: &mut RuleEditor<RedirectRule>,
    focus: Focus,
    env: &mut Env,
    theme: &Theme,
) {
    let Some(rule) = e.draft.clone() else {
        return;
    };
    let w = rows.area.width;
    if let Some(at) = rows.at(0) {
        caption::draw(f, at, "Send it to", theme);
    }
    // `rounded-lg border border-line bg-panel`.
    let c = columns(w);
    let border = theme.border();
    let edge = |left: &str, right: &str| {
        format!("{left}{}{right}", "─".repeat(w.saturating_sub(2) as usize))
    };
    let panel = theme.panel_style();
    let boxed = |f: &mut Frame, at: ratatui::layout::Rect| {
        f.buffer_mut().set_style(at, panel);
        f.render_widget(Paragraph::new(Span::styled("│", border)), cell(at, 0, 1));
        f.render_widget(
            Paragraph::new(Span::styled("│", border)),
            cell(at, w.saturating_sub(1), 1),
        );
    };
    if let Some(at) = rows.at(l.table) {
        f.render_widget(
            Paragraph::new(Span::styled(edge("┌", "┐"), border)).style(panel),
            at,
        );
    }
    let headers = header_lines(w);
    for row in 0..l.header_h {
        let Some(at) = rows.at(l.table + 1 + row) else {
            continue;
        };
        boxed(f, at);
        for (i, (x, cw)) in [c.part, c.arrives, c.leaves].into_iter().enumerate() {
            if let Some(text) = headers[i].get(row as usize) {
                f.render_widget(
                    Paragraph::new(Span::styled(truncate(text, cw as usize), theme.dim_text())),
                    cell(at, x, cw),
                );
            }
        }
    }
    let from = arrives_as(&rule.matcher);
    for part in PARTS {
        let s = stop_of(part);
        let Some(at) = rows.at(l.part_row(s)) else {
            continue;
        };
        boxed(f, at);
        let set = !value_of(&rule, part).trim().is_empty();
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(name(part), c.part.1 as usize),
                theme.muted_text(),
            )),
            cell(at, c.part.0, c.part.1),
        );
        let arrives = from.as_ref().and_then(|from| from.get(part));
        let (text, style) = match arrives {
            Some(text) => (text, theme.text()),
            None => ("-", theme.dim_text()),
        };
        f.render_widget(
            Paragraph::new(Span::styled(truncate(text, c.arrives.1 as usize), style)),
            cell(at, c.arrives.0, c.arrives.1),
        );
        // The arrow and a part that is set are Proxyboy acting: signal.
        let arrow = if set {
            theme.signal_text()
        } else {
            theme.dim_text()
        };
        f.render_widget(
            Paragraph::new(Span::styled("→", arrow)),
            cell(at, c.arrow, 1),
        );
        let place = cell(at, c.leaves.0, c.leaves.1);
        let field = &mut e.redirect.fields[index(part)];
        field.focused = focus == focus_of(s);
        field.draw(f, place, theme);
        if set {
            // The text, not the placeholder: the field draws it from its second column.
            let text =
                ratatui::layout::Rect::new(place.x + 1, place.y, place.width.saturating_sub(1), 1);
            f.buffer_mut().set_style(text, theme.signal_text());
        }
        env.frame
            .hit
            .push(place, Target::Rule(RuleHit::Stop(RuleStop::Redirect(s))));
    }
    if let Some(at) = rows.at(l.table + 1 + l.header_h + 5) {
        f.render_widget(
            Paragraph::new(Span::styled(edge("└", "┘"), border)).style(panel),
            at,
        );
    }
    // `pt-2.5 pl-1 text-muted`.
    if let Some(at) = rows.at(l.check) {
        let check = checkbox(rule.preserve_host, PRESERVE_HOST)
            .focused(focus == focus_of(RedirectStop::PreserveHost));
        let cw = check.width().min(w.saturating_sub(1));
        let place = cell(at, 1, cw);
        let mut line = check.line(theme, cw);
        if let Some(label) = line.spans.get_mut(3) {
            label.style = label.style.patch(theme.muted_text());
        }
        f.render_widget(Paragraph::new(line), place);
        env.frame.hit.push(
            place,
            Target::Rule(RuleHit::Stop(RuleStop::Redirect(
                RedirectStop::PreserveHost,
            ))),
        );
    }
}

/// `w` columns of row `at` from column `x`, clipped to it.
fn cell(at: ratatui::layout::Rect, x: u16, w: u16) -> ratatui::layout::Rect {
    let x = x.min(at.width);
    ratatui::layout::Rect::new(at.x + x, at.y, w.min(at.width - x), 1)
}

// ------------------------------------------------------------------------------ input

fn patch(e: &mut RuleEditor<RedirectRule>, env: &mut Env, part: Part) {
    let text = e.redirect.fields[index(part)].text().to_string();
    editor::edit(e, env, |rule| patch_of(rule, part, text));
    // The port keeps digits only: the field shows what the draft took.
    show(e);
}

fn toggle_preserve(e: &mut RuleEditor<RedirectRule>, env: &mut Env) {
    editor::edit(e, env, |rule| rule.preserve_host = !rule.preserve_host);
}

/// A key on a part's field or the Host-header box; false when it is not theirs (Tab,
/// Escape out of a field, the window's Ctrl keys).
pub(super) fn handle_key(
    e: &mut RuleEditor<RedirectRule>,
    env: &mut Env,
    s: RedirectStop,
    key: &crossterm::event::KeyEvent,
    event: &Event,
) -> bool {
    if passes(key) {
        return false;
    }
    if s == RedirectStop::PreserveHost {
        if crate::widgets::is_activate(key) {
            toggle_preserve(e, env);
            return true;
        }
        return false;
    }
    let Some(part) = part_of(s) else {
        return false;
    };
    let field = &mut e.redirect.fields[index(part)];
    field.focused = true;
    match field.handle(event) {
        Some(WidgetEvent::Changed) => {
            patch(e, env, part);
            true
        }
        Some(_) => {
            *env.dirty = true;
            true
        }
        None => {
            // Letters and the field's own keys stay in the field.
            *env.dirty = true;
            !key.modifiers.contains(KeyModifiers::CONTROL)
        }
    }
}

/// A click on a field places its cursor; on the box, it ticks.
pub(super) fn click(
    e: &mut RuleEditor<RedirectRule>,
    env: &mut Env,
    s: RedirectStop,
    event: &Event,
) {
    if s == RedirectStop::PreserveHost {
        toggle_preserve(e, env);
        return;
    }
    if let Some(part) = part_of(s) {
        let field = &mut e.redirect.fields[index(part)];
        field.focused = true;
        let _ = field.handle(event);
    }
}

/// A paste into the focused field.
pub(super) fn paste(e: &mut RuleEditor<RedirectRule>, env: &mut Env, s: RedirectStop, text: &str) {
    let Some(part) = part_of(s) else {
        return;
    };
    let field = &mut e.redirect.fields[index(part)];
    field.focused = true;
    if field.handle(&Event::Paste(text.to_string())) == Some(WidgetEvent::Changed) {
        patch(e, env, part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_port_takes_digits_only_and_never_past_the_last_port() {
        let mut rule = proxyboy_logic::drafts::new_redirect_rule("r".into());
        let port = |text: &str, rule: &mut RedirectRule| {
            patch_of(rule, Part::Port, text.into());
            rule.to_port
        };
        assert_eq!(port("8080", &mut rule), Some(8080));
        assert_eq!(port("80a8", &mut rule), Some(808));
        assert_eq!(port("abc", &mut rule), None);
        assert_eq!(port("", &mut rule), None);
        assert_eq!(port("99999", &mut rule), Some(65535));
        assert_eq!(
            port("123456789012345678901234567890", &mut rule),
            Some(65535)
        );
        assert_eq!(port("0", &mut rule), Some(0));
        assert_eq!(value_of(&rule, Part::Port), "0");
    }
}
