//! Drawing the inspector (`render`, `header`, `header_line`, `banners`, `actions`,
//! `pane` and `find_box` of `crates/proxyboy-app/src/views/inspector/mod.rs`) from what
//! `refresh` worked out. Each control records its rectangle for the mouse.
//!
//! The app's borders between the header, the banners, the actions and the panes are
//! rows of `─` in the line colour beside the table, where there is height; below the
//! table the header is one line and the tabs' own rule separates. The whole URL wraps
//! over up to three rows beside the table, as the app shows it whole; everything else
//! is one row, clipped with `…` (D7). The close button is `✗`; the find box's previous,
//! next and close are `▲`, `▾` and `✗`.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use proxyboy_core::flow::FlowState;
use proxyboy_core::{FlowDetail, FlowSummary};

use super::rows::{applied, banner_words, meta, tool_name, Applied, Words};
use super::{can_step, focused_pane, key_value_table, tab_choices, tab_label, tab_shown};
use crate::model::inspector::{Act, Content, FindMode, Hit, Pane, Stop};
use crate::model::Model;
use crate::theme::Theme;
use crate::views::code_view::MAX_FIND_MATCHES;
use crate::views::focused;
use crate::widgets::kbd::kbd;
use crate::widgets::tabs::{tabs, TabsVariant};
use crate::widgets::tag::tag;
use crate::widgets::{empty_state, truncate, width};

/// The header line's facts show from this width of the inspector on (`@min-[1100px]`).
const WIDE_LINE: u16 = 140;
/// The find field's columns (`w-[110px]`).
const FIND_FIELD: u16 = 14;
/// The left pane below the table: the app's 520 px, and at least 240 px for each pane.
const LEFT_PANE: u16 = 70;
const MIN_PANE: u16 = 32;

/// Where the keys are inside the inspector, for drawing the focus.
#[derive(Clone, Copy)]
struct Keys {
    pane: Option<Pane>,
    stop: Stop,
}

impl Keys {
    fn on(&self, stop: Stop, pane: Pane) -> bool {
        self.pane == Some(pane) && self.stop == stop
    }

    /// A header control, which belongs to the first pane.
    fn on_header(&self, stop: Stop) -> bool {
        self.pane.is_some() && self.stop == stop
    }
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    model.inspector.area = area;
    model.inspector.hits.clear();
    if area.width == 0 || area.height == 0 {
        return;
    }
    f.render_widget(Block::new().style(theme.panel_style()), area);
    let Some(detail) = model.inspector.detail.clone() else {
        empty_state::draw(f, area, "Select a flow to inspect it", theme);
        return;
    };
    let applied = applied(&detail.summary, model.app.rules.as_ref());
    let device = model.devices.list.as_ref().and_then(|list| {
        list.devices
            .iter()
            .find(|d| d.ip.to_string() == detail.summary.client)
            .map(|d| d.name.clone())
            .filter(|name| !name.is_empty())
    });
    let keys = Keys {
        pane: focused_pane(model),
        stop: model.inspector.stop,
    };
    let mut y = area.y;
    let bottom = area.bottom();
    let row = |y: u16| Rect::new(area.x, y, area.width, 1);
    if model.inspector.stacked() {
        y = header(f, model, area, &detail, &applied, device, keys, theme);
        if y < bottom {
            rule(f, row(y), theme);
            y += 1;
        }
        for (i, rule) in applied.iter().enumerate() {
            if y >= bottom {
                break;
            }
            banner(f, model, row(y), &detail, rule, i, keys, theme);
            y += 1;
        }
        y = actions(
            f,
            model,
            Rect::new(area.x, y, area.width, bottom - y),
            &applied,
            keys,
            theme,
        );
        if y < bottom {
            rule(f, row(y), theme);
            y += 1;
        }
        let pane = crate::model::inspector::InspectorState::pane_of(model.inspector.tab);
        draw_pane(
            f,
            model,
            Rect::new(area.x, y, area.width, bottom - y),
            pane,
            keys,
            theme,
        );
    } else {
        header_line(f, model, row(y), &detail, &applied, device, keys, theme);
        y += 1;
        for (i, rule) in applied.iter().enumerate() {
            if y >= bottom {
                break;
            }
            banner(f, model, row(y), &detail, rule, i, keys, theme);
            y += 1;
        }
        let rest = Rect::new(area.x, y, area.width, bottom.saturating_sub(y));
        let left = LEFT_PANE
            .min(rest.width.saturating_sub(MIN_PANE + 1))
            .max(MIN_PANE.min(rest.width));
        let [first, line, second] = Layout::horizontal([
            Constraint::Length(left),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(rest);
        let divider: Vec<Line> = (0..line.height)
            .map(|_| Line::styled("│", theme.border()))
            .collect();
        f.render_widget(Paragraph::new(divider), line);
        draw_pane(f, model, first, Pane::Request, keys, theme);
        draw_pane(f, model, second, Pane::Response, keys, theme);
    }
}

/// A border under a block: a row of `─`.
fn rule(f: &mut Frame, area: Rect, theme: &Theme) {
    f.render_widget(
        Paragraph::new("─".repeat(area.width as usize)).style(theme.border()),
        area,
    );
}

/// The flow's id, method, status and the tags of the rules that touched it.
fn identity(flow: &FlowSummary, applied: &[Applied], theme: &Theme) -> Vec<Span<'static>> {
    let status = if flow.state == FlowState::Failed {
        Span::styled("ERR", theme.err_text().add_modifier(Modifier::BOLD))
    } else {
        Span::styled(
            flow.status
                .map(|s| s.to_string())
                .unwrap_or_else(|| "…".to_string()),
            theme.status(flow.status).add_modifier(Modifier::BOLD),
        )
    };
    let mut spans = vec![
        Span::styled(format!("#{}", flow.id), theme.dim_text()),
        Span::raw(" "),
        Span::styled(
            flow.method.clone(),
            theme.text().add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        status,
    ];
    for rule in applied {
        spans.push(Span::raw(" "));
        spans.push(tag(tool_name(rule.tool), theme));
    }
    spans
}

/// Spans clipped to `room` columns as a whole.
fn clip(spans: Vec<Span<'static>>, room: usize) -> Vec<Span<'static>> {
    let mut left = room;
    let mut out = Vec::new();
    for span in spans {
        if left == 0 {
            break;
        }
        let w = width(&span.content);
        if w <= left {
            left -= w;
            out.push(span);
        } else {
            out.push(Span::styled(truncate(&span.content, left), span.style));
            left = 0;
        }
    }
    out
}

fn spans_width(spans: &[Span]) -> u16 {
    spans.iter().map(|s| width(&s.content)).sum::<usize>() as u16
}

/// `✗`, wire with the focus: "Close the inspector".
fn close_button(f: &mut Frame, model: &mut Model, at: Rect, keys: Keys, theme: &Theme) {
    let style = if keys.on_header(Stop::Close) {
        focused(theme.muted_text(), theme)
    } else {
        theme.dim_text()
    };
    f.render_widget(Paragraph::new(Span::styled("✗", style)), at);
    model.inspector.hits.push((at, Hit::Close));
}

/// Beside the table: the flow's identity, its whole URL, a line of facts and the error.
/// Returns the row after it.
#[allow(clippy::too_many_arguments)]
fn header(
    f: &mut Frame,
    model: &mut Model,
    area: Rect,
    flow: &FlowDetail,
    applied: &[Applied],
    device: Option<String>,
    keys: Keys,
    theme: &Theme,
) -> u16 {
    let s = &flow.summary;
    let inner = Rect::new(
        area.x + 1,
        area.y,
        area.width.saturating_sub(2),
        area.height,
    );
    let mut y = inner.y;
    let room = inner.width as usize;
    // The identity, the close button at the right edge.
    let ident = clip(identity(s, applied, theme), room.saturating_sub(2));
    f.render_widget(
        Paragraph::new(Line::from(ident)),
        Rect::new(inner.x, y, inner.width, 1),
    );
    if inner.width > 0 {
        close_button(f, model, Rect::new(inner.right() - 1, y, 1, 1), keys, theme);
    }
    y += 1;
    // The URL, whole, over up to three rows.
    let mut lines = crate::widgets::wrap(&s.url.replace(' ', "\u{a0}"), room.max(1));
    if lines.len() > 3 {
        lines.truncate(3);
        if let Some(last) = lines.last_mut() {
            *last = truncate(&format!("{last}…"), room);
        }
    }
    for line in lines {
        if y >= area.bottom() {
            break;
        }
        let style = if s.state == FlowState::Failed {
            theme.err_text()
        } else {
            theme.text()
        };
        f.render_widget(
            Paragraph::new(Span::styled(line.replace('\u{a0}', " "), style)),
            Rect::new(inner.x, y, inner.width, 1),
        );
        y += 1;
    }
    if y < area.bottom() {
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(&meta(s, device), room),
                theme.dim_text(),
            )),
            Rect::new(inner.x, y, inner.width, 1),
        );
        y += 1;
    }
    if let Some(error) = &s.error {
        if y < area.bottom() {
            f.render_widget(
                Paragraph::new(Span::styled(truncate(error, room), theme.err_text())),
                Rect::new(inner.x, y, inner.width, 1),
            );
            y += 1;
        }
    }
    y
}

/// Below the table there is width to spare and little height: the same, on one line,
/// with the actions and the close button.
#[allow(clippy::too_many_arguments)]
fn header_line(
    f: &mut Frame,
    model: &mut Model,
    area: Rect,
    flow: &FlowDetail,
    applied: &[Applied],
    device: Option<String>,
    keys: Keys,
    theme: &Theme,
) {
    let s = &flow.summary;
    let inner = Rect::new(area.x + 1, area.y, area.width.saturating_sub(2), 1);
    let ident = identity(s, applied, theme);
    let ident_w = spans_width(&ident);
    let facts = (area.width >= WIDE_LINE).then(|| meta(s, device));
    let facts_w = facts.as_deref().map_or(0, |m| width(m) as u16 + 2);
    // The actions in full when the URL keeps some room, their verbs alone otherwise.
    let full = action_spans(applied, true, keys, theme);
    let short = action_spans(applied, false, keys, theme);
    let row_w = |buttons: &[(Act, Vec<Span<'static>>)]| {
        buttons.iter().map(|(_, b)| spans_width(b) + 1).sum::<u16>()
    };
    let fixed = ident_w + 2 + facts_w + 2;
    let buttons = if inner.width >= fixed + row_w(&full) + 12 {
        full
    } else {
        short
    };
    let buttons_w = row_w(&buttons);
    let mut x = inner.x;
    let put = |f: &mut Frame, x: u16, spans: Vec<Span<'static>>, w: u16| {
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(x, inner.y, w, 1),
        );
    };
    let ident = clip(ident, inner.width as usize);
    let w = spans_width(&ident);
    put(f, x, ident, w);
    x += w + 2;
    // What is left for the URL once the facts, the actions and the close button have
    // theirs.
    let right = inner.right();
    let url_room = right
        .saturating_sub(x)
        .saturating_sub(facts_w + buttons_w + 2);
    if url_room > 0 {
        let style = if s.state == FlowState::Failed {
            theme.err_text()
        } else {
            theme.text()
        };
        put(
            f,
            x,
            vec![Span::styled(truncate(&s.url, url_room as usize), style)],
            url_room,
        );
        x += url_room;
    }
    if let Some(facts) = facts {
        x += 2;
        let w = width(&facts) as u16;
        if x + w <= right {
            put(f, x, vec![Span::styled(facts, theme.dim_text())], w);
            x += w;
        }
    }
    x = right.saturating_sub(buttons_w + 2).max(x + 1);
    for (act, spans) in buttons {
        let w = spans_width(&spans);
        if x + w > right.saturating_sub(2) {
            break;
        }
        put(f, x, spans, w);
        model
            .inspector
            .hits
            .push((Rect::new(x, inner.y, w, 1), Hit::Action(act)));
        x += w + 1;
    }
    if inner.width > 0 {
        close_button(f, model, Rect::new(right - 1, inner.y, 1, 1), keys, theme);
    }
}

/// One rule's sentence on a signal row, with Open rule when the rule is still there.
#[allow(clippy::too_many_arguments)]
fn banner(
    f: &mut Frame,
    model: &mut Model,
    area: Rect,
    flow: &FlowDetail,
    rule: &Applied,
    index: usize,
    keys: Keys,
    theme: &Theme,
) {
    f.render_widget(Block::new().style(Style::new().bg(theme.signal_bg)), area);
    let inner = Rect::new(area.x + 1, area.y, area.width.saturating_sub(2), 1);
    let open = rule.found.is_some().then(|| {
        let on = keys.on_header(Stop::OpenRule(index));
        let edge = Style::new().fg(if on { theme.wire } else { theme.signal_line });
        let label = if on {
            focused(theme.signal_text(), theme)
        } else {
            theme.signal_text()
        };
        vec![
            Span::styled("[", edge),
            Span::styled("Open rule", label),
            Span::styled("]", edge),
        ]
    });
    let open_w = open.as_ref().map_or(0, |b| spans_width(b));
    let words: Vec<Span<'static>> = banner_words(flow, rule)
        .into_iter()
        .map(|word| match word {
            Words::Plain(text) | Words::Address(text) => Span::styled(text, theme.text()),
            Words::Rule(text) => {
                Span::styled(text, theme.signal_text().add_modifier(Modifier::BOLD))
            }
        })
        .collect();
    let room = inner
        .width
        .saturating_sub(open_w + if open_w > 0 { 1 } else { 0 });
    f.render_widget(
        Paragraph::new(Line::from(clip(words, room as usize))),
        Rect::new(inner.x, inner.y, room, 1),
    );
    if let Some(button) = open {
        let at = Rect::new(inner.right().saturating_sub(open_w), inner.y, open_w, 1);
        f.render_widget(Paragraph::new(Line::from(button)), at);
        model.inspector.hits.push((at, Hit::OpenRule(index)));
    }
}

/// The action buttons: `[mock this answer]`, the verb bold and what it does faint; a
/// tool that already touched the flow says `edit rule`.
fn action_spans(
    applied: &[Applied],
    full: bool,
    keys: Keys,
    theme: &Theme,
) -> Vec<(Act, Vec<Span<'static>>)> {
    let edits = |tool| super::rule_of(applied, tool).is_some();
    use proxyboy_logic::tools::RuleTool;
    let list = [
        (
            Act::Mock,
            "mock",
            if edits(RuleTool::Mock) {
                Some("edit rule")
            } else {
                Some("this answer")
            },
        ),
        (
            Act::Redirect,
            "redirect",
            if edits(RuleTool::Redirect) {
                Some("edit rule")
            } else {
                Some("this host")
            },
        ),
        (
            Act::Script,
            "script",
            edits(RuleTool::Script).then_some("edit rule"),
        ),
        (Act::Diff, "diff", Some("with…")),
    ];
    list.into_iter()
        .map(|(act, verb, what)| {
            let on = keys.on_header(Stop::Action(act));
            let edge = Style::new().fg(if on { theme.wire } else { theme.strong });
            let verb_style = if on {
                focused(theme.text(), theme).add_modifier(Modifier::BOLD)
            } else {
                theme.text().add_modifier(Modifier::BOLD)
            };
            let mut spans = vec![Span::styled("[", edge), Span::styled(verb, verb_style)];
            if let Some(what) = what.filter(|_| full) {
                spans.push(Span::styled(format!(" {what}"), theme.dim_text()));
            }
            spans.push(Span::styled("]", edge));
            (act, spans)
        })
        .collect()
}

/// Beside the table the actions have their own rows, wrapped as the app's `flex-wrap`.
/// Returns the row after them.
fn actions(
    f: &mut Frame,
    model: &mut Model,
    area: Rect,
    applied: &[Applied],
    keys: Keys,
    theme: &Theme,
) -> u16 {
    if area.height == 0 {
        return area.y;
    }
    let inner = Rect::new(
        area.x + 1,
        area.y,
        area.width.saturating_sub(2),
        area.height,
    );
    let (mut x, mut y) = (inner.x, inner.y);
    for (act, spans) in action_spans(applied, true, keys, theme) {
        let w = spans_width(&spans).min(inner.width);
        if x > inner.x && x + w > inner.right() {
            x = inner.x;
            y += 1;
        }
        if y >= area.bottom() {
            break;
        }
        let at = Rect::new(x, y, w, 1);
        f.render_widget(Paragraph::new(Line::from(clip(spans, w as usize))), at);
        model.inspector.hits.push((at, Hit::Action(act)));
        x += w + 1;
    }
    (y + 1).min(area.bottom())
}

/// A row of tabs, the parts of the chosen one with the find box, and what the part
/// holds.
fn draw_pane(f: &mut Frame, model: &mut Model, area: Rect, pane: Pane, keys: Keys, theme: &Theme) {
    if area.width < 2 || area.height == 0 {
        return;
    }
    let at = pane.at();
    model.inspector.hits.push((area, Hit::Pane(pane)));
    let inner = Rect::new(area.x + 1, area.y, area.width - 2, area.height);

    // The tabs, underlined, with the line under the whole row.
    let state = &mut model.inspector;
    let choices = tab_choices(state, pane);
    let chosen = tab_shown(state, pane);
    let labels: Vec<String> = choices.iter().map(|t| tab_label(*t).to_string()).collect();
    let value = choices.iter().position(|t| *t == chosen).unwrap_or(0);
    let start = first_shown(&labels, value, inner.width, 3);
    let row = tabs(labels[start..].to_vec(), Some(value - start))
        .variant(TabsVariant::Underline)
        .label("Sections of the flow")
        .focused(keys.on(Stop::Tabs, pane));
    let tabs_area = Rect::new(inner.x, inner.y, inner.width, inner.height.min(2));
    row.draw(f, tabs_area, theme);
    if tabs_area.height == 2 {
        let y = tabs_area.y + 1;
        let buffer = f.buffer_mut();
        for x in area.x..area.right() {
            let cell = &mut buffer[(x, y)];
            if cell.symbol() == " " {
                cell.set_symbol("─");
                cell.set_fg(theme.line);
            }
        }
    }
    state.hits.push((tabs_area, Hit::Tabs(pane)));
    state.tab_rows[at] = Some((row, start));
    if inner.height <= 2 {
        return;
    }

    // The parts and the find box.
    let parts_y = inner.y + 2;
    let Some(shown) = state.panes[at].clone() else {
        return;
    };
    let find_w = find_box(
        f,
        model,
        Rect::new(inner.x, parts_y, inner.width, 1),
        pane,
        keys,
        theme,
    );
    let state = &mut model.inspector;
    let parts_room = inner.width.saturating_sub(find_w + 2);
    if let Some((choices, part)) = &shown.parts {
        let labels: Vec<String> = choices.iter().map(|(_, label)| label.clone()).collect();
        let value = choices.iter().position(|(p, _)| p == part).unwrap_or(0);
        let start = first_shown(&labels, value, parts_room, 2);
        let row = tabs(labels[start..].to_vec(), Some(value - start))
            .label(format!("Parts of {}", tab_label(chosen).to_lowercase()))
            .focused(keys.on(Stop::Parts, pane));
        let parts_area = Rect::new(inner.x, parts_y, parts_room, 1);
        row.draw(f, parts_area, theme);
        state.hits.push((parts_area, Hit::Parts(pane)));
        state.part_rows[at] = Some((row, start));
    } else {
        state.part_rows[at] = None;
    }
    if inner.height <= 3 {
        return;
    }

    // What the part holds, the whole width of the pane.
    let content = Rect::new(
        area.x,
        parts_y + 1,
        area.width,
        inner.bottom() - parts_y - 1,
    );
    state.hits.push((content, Hit::Content(pane)));
    let on = keys.on(Stop::Content, pane);
    match &shown.content {
        Content::Empty(text) => empty_state::draw(f, content, text, theme),
        Content::Table { rows, empty } => {
            let query = state.finds[at].query().to_string();
            key_value_table::draw(
                f,
                content,
                rows,
                empty,
                &query,
                &mut state.table_offsets[at],
                &mut state.table_heights[at],
                theme,
            );
        }
        Content::Code { truncated } => {
            let mut code_area = content;
            if *truncated && content.height > 1 {
                f.render_widget(
                    Paragraph::new(Span::styled(
                        truncate(
                            "The body was larger than the capture limit and is cut here.",
                            content.width.saturating_sub(2) as usize,
                        ),
                        theme.warn_text(),
                    )),
                    Rect::new(content.x + 1, content.y, content.width.saturating_sub(2), 1),
                );
                code_area = Rect::new(content.x, content.y + 1, content.width, content.height - 1);
            }
            state.codes[at].draw(f, code_area, theme);
        }
        Content::Tree => {
            let tree_area = Rect::new(
                content.x + 1,
                content.y,
                content.width.saturating_sub(1),
                content.height,
            );
            state.tree.draw(f, tree_area, theme, on);
        }
    }
}

/// The first of `labels` a row of `room` columns shows so that the chosen one fits: the
/// app's row scrolls sideways (`overflow-x-auto`), this one starts later.
fn first_shown(labels: &[String], chosen: usize, room: u16, gap: u16) -> usize {
    let room = room as usize;
    let mut start = 0;
    while start < chosen {
        let used: usize = labels[start..=chosen]
            .iter()
            .map(|l| width(l))
            .sum::<usize>()
            + gap as usize * (chosen - start);
        if used <= room {
            break;
        }
        start += 1;
    }
    start
}

/// Closed, a line that says what it would search; open, the field with its count and
/// steps. Draws at the right of `area`; returns the columns it took.
fn find_box(
    f: &mut Frame,
    model: &mut Model,
    area: Rect,
    pane: Pane,
    keys: Keys,
    theme: &Theme,
) -> u16 {
    let at = pane.at();
    let state = &mut model.inspector;
    let Some(shown) = state.panes[at].as_ref() else {
        return 0;
    };
    let (mode, what, count) = (shown.mode, shown.what, shown.count);
    let stepping = can_step(state, pane);
    let find = &mut state.finds[at];
    let on = keys.on(Stop::Find, pane);
    if !find.open {
        let label = format!("find in {what}");
        let hint = kbd("⌘F");
        let full = width(&label) as u16 + 1 + width(&hint) as u16;
        let w = if full <= area.width / 2 {
            full
        } else {
            (width(&label) as u16).min(area.width)
        };
        let style = if on {
            focused(theme.dim_text(), theme)
        } else {
            theme.dim_text()
        };
        let mut spans = vec![Span::styled(label, style)];
        if w == full {
            spans.push(Span::styled(format!(" {hint}"), theme.dim_text()));
        }
        let rect = Rect::new(area.right().saturating_sub(w), area.y, w, 1);
        f.render_widget(Paragraph::new(Line::from(clip(spans, w as usize))), rect);
        state.hits.push((rect, Hit::FindOpen(pane)));
        return w;
    }

    let mut status = String::new();
    if mode == FindMode::None {
        status = "not searchable".to_string();
    } else if !find.query().is_empty() {
        let total = if count >= MAX_FIND_MATCHES {
            format!("{MAX_FIND_MATCHES}+")
        } else {
            count.to_string()
        };
        let current = if count > 0 {
            find.index.rem_euclid(count as isize) + 1
        } else {
            0
        };
        status = if mode == FindMode::Step {
            format!("{current}/{total}")
        } else {
            total
        };
    }
    let failing = !find.query().is_empty() && count == 0 && mode != FindMode::None;
    let status_w = width(&status) as u16;
    // field, a space, the count, a space, ▲ ▾ ✗
    let w = (FIND_FIELD + 1 + status_w + 1 + 5).min(area.width);
    let x = area.right().saturating_sub(w);
    let field_w = w.saturating_sub(status_w + 7).max(1);
    let field_rect = Rect::new(x, area.y, field_w, 1);
    find.field.placeholder = format!("find in {what}");
    find.field.focused = on;
    find.field.draw(f, field_rect, theme);
    state.hits.push((field_rect, Hit::FindField(pane)));
    let mut cx = x + field_w + 1;
    let status_style = if failing {
        theme.err_text()
    } else {
        theme.dim_text()
    };
    f.render_widget(
        Paragraph::new(Span::styled(status, status_style)),
        Rect::new(cx, area.y, status_w, 1),
    );
    cx += status_w + 1;
    let step_style = if stepping {
        theme.muted_text()
    } else {
        theme.dim_text().add_modifier(Modifier::DIM)
    };
    for (glyph, hit, style) in [
        ("▲", Hit::FindPrevious(pane), step_style),
        ("▾", Hit::FindNext(pane), step_style),
        ("✗", Hit::FindClose(pane), theme.muted_text()),
    ] {
        if cx >= area.right() {
            break;
        }
        let rect = Rect::new(cx, area.y, 1, 1);
        f.render_widget(Paragraph::new(Span::styled(glyph, style)), rect);
        model.inspector.hits.push((rect, hit));
        cx += 2;
    }
    w
}
