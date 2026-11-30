//! `TraceDetail` of `crates/proxyboy-app/src/screens/trace/detail.rs` (TraceDetail.tsx):
//! the column beside the list. The focused row in full (a trace line with its data as a
//! tree and the flow just before it, or a flow in short), then how an app sends a line.
//!
//! The column scrolls (`overflow-y-auto`): its content is laid out as rows at the
//! column's width, the data tree among them as tall as its open rows, and the rows in
//! view are drawn. Tab walks the controls in the app's order and brings each into view;
//! on the tree the keys are the tree's (`widgets::json_tree`), and the column follows
//! its selected row. Up, Down and the page keys scroll the column elsewhere; so does the
//! wheel.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_core::flow::FlowState;
use proxyboy_core::{FlowSummary, TraceLine};
use proxyboy_logic::format::{format_clock_local, format_duration};
use proxyboy_logic::platform::THIS_MACHINE;
use proxyboy_logic::trace_addresses::{local_trace_url, TRACE_SNIPPET};
use proxyboy_logic::trace_copy::line_json;

use super::list::{flow_code, line_tag};
use super::{copy_text, open_flow, DETAIL};
use crate::model::trace::{flow_before, line_data, sender, tool_name, DetailStop, TraceHit};
use crate::model::ui::ConnectPart;
use crate::model::Model;
use crate::theme::Theme;
use crate::views::{bracketed, focused};
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::level_badge::level_badge;
use crate::widgets::reveal::nearest;
use crate::widgets::tag::tag;
use crate::widgets::{is_activate, truncate, width, wrap};

/// The rows the wheel moves.
const WHEEL: isize = 3;

const PLACEHOLDER: &str =
    "Select a line to read it in full, with its data and the flow just before it.";
const DROPPED_LEAD: &str =
    "Lines from apps are dropped while \"Accept trace lines from apps\" is off in ";

/// Where the focused row is, if anywhere.
enum Shown {
    Line(TraceLine),
    Flow(FlowSummary),
    Nothing,
}

fn shown(model: &Model) -> Shown {
    let Some(id) = model.ui.focused_id else {
        return Shown::Nothing;
    };
    if let Some(line) = model.flows.trace_lines.get(&id) {
        return Shown::Line(line.clone());
    }
    match model.flows.by_id.get(&id) {
        Some(flow) => Shown::Flow(flow.clone()),
        None => Shown::Nothing,
    }
}

fn accepting(model: &Model) -> bool {
    model
        .app
        .settings
        .as_ref()
        .is_none_or(|settings| settings.accept_trace_lines)
}

/// The column's controls now, in Tab order.
fn stops(model: &Model) -> Vec<DetailStop> {
    let mut stops = Vec::new();
    match shown(model) {
        Shown::Line(line) => {
            stops.push(DetailStop::Close);
            if line_data(&line).is_some() {
                stops.push(DetailStop::Tree);
            }
            stops.extend([DetailStop::CopyMessage, DetailStop::CopyJson]);
            if flow_before(&model.flows, line.id).is_some() {
                stops.push(DetailStop::JustBefore);
            }
        }
        Shown::Flow(_) => stops.extend([DetailStop::Close, DetailStop::OpenInCapture]),
        Shown::Nothing => {}
    }
    if !accepting(model) {
        stops.push(DetailStop::Settings);
    }
    stops.push(DetailStop::CopySnippet);
    stops
}

pub fn entered(model: &mut Model, forward: bool) {
    let stops = stops(model);
    let stop = if forward { stops.first() } else { stops.last() };
    model.trace.detail_stop = stop.copied().unwrap_or_default();
    reveal_stop(model);
}

fn sync(model: &mut Model) {
    let stops = stops(model);
    if !stops.contains(&model.trace.detail_stop) {
        model.trace.detail_stop = stops.first().copied().unwrap_or_default();
    }
}

// ----------------------------------------------------------------------------- layout

/// The controls on a row of text: column, width, which.
type Hits = Vec<(u16, u16, DetailStop)>;

/// A row of the column's content: text with the controls on it (column, width), or the
/// data tree, as many rows as it has open.
enum Item {
    Text(Line<'static>, Hits),
    Tree(usize),
}

fn text(spans: Vec<Span<'static>>) -> Item {
    Item::Text(Line::from(spans), Vec::new())
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| width(&s.content)).sum()
}

/// Spans clipped to `room` columns, the last one cut with `…`.
fn clip(spans: Vec<Span<'static>>, room: usize) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut left = room;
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

/// `break-all`: the text broken between any two characters at `room` columns.
fn wrap_anywhere(spans: &[Span<'static>], room: usize) -> Vec<Vec<Span<'static>>> {
    let mut lines = vec![Vec::new()];
    let mut used = 0;
    let room = room.max(1);
    for span in spans {
        let mut run = String::new();
        for ch in span.content.chars() {
            let w = width(ch.encode_utf8(&mut [0; 4]));
            if used + w > room && used > 0 {
                if !run.is_empty() {
                    lines
                        .last_mut()
                        .expect("a line")
                        .push(Span::styled(std::mem::take(&mut run), span.style));
                }
                lines.push(Vec::new());
                used = 0;
            }
            run.push(ch);
            used += w;
        }
        if !run.is_empty() {
            lines
                .last_mut()
                .expect("a line")
                .push(Span::styled(run, span.style));
        }
    }
    lines
}

/// `whitespace-pre-wrap break-words`: a line keeps its indent and wraps at spaces; what
/// follows a break starts at the edge.
fn wrap_pre(line: &str, room: usize) -> Vec<String> {
    let rest = line.trim_start();
    let indent = &line[..line.len() - rest.len()];
    if width(line) <= room || rest.is_empty() {
        return vec![line.to_string()];
    }
    let first_room = room.saturating_sub(width(indent)).max(1);
    let mut lines = wrap(rest, first_room);
    let tail = lines.split_off(1.min(lines.len()));
    let mut out: Vec<String> = lines.into_iter().map(|l| format!("{indent}{l}")).collect();
    // The rest wraps again at the whole width.
    let tail = tail.join(" ");
    if !tail.is_empty() {
        out.extend(wrap(&tail, room));
    }
    out
}

/// A word of a paragraph: its pieces (a word may change style, `Settings.`), the control
/// a piece is, and its width.
#[derive(Default)]
struct Word {
    pieces: Vec<(String, Style, Option<DetailStop>)>,
    width: usize,
}

/// Runs of styled text wrapped at spaces, with the controls among them.
fn wrap_words(
    segments: &[(&str, Style, Option<DetailStop>)],
    room: usize,
) -> Vec<(Vec<Span<'static>>, Hits)> {
    let mut words: Vec<Word> = Vec::new();
    let mut word = Word::default();
    for (segment, style, stop) in segments {
        for ch in segment.chars() {
            if ch.is_whitespace() {
                if word.width > 0 {
                    words.push(std::mem::take(&mut word));
                }
                continue;
            }
            match word.pieces.last_mut() {
                Some((piece, s, st)) if s == style && st == stop => piece.push(ch),
                _ => word.pieces.push((ch.to_string(), *style, *stop)),
            }
            word.width += width(ch.encode_utf8(&mut [0; 4]));
        }
    }
    if word.width > 0 {
        words.push(word);
    }
    let mut lines = Vec::new();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut hits: Hits = Vec::new();
    let mut used = 0;
    for word in words {
        if used > 0 && used + 1 + word.width > room {
            lines.push((std::mem::take(&mut spans), std::mem::take(&mut hits)));
            used = 0;
        }
        if used > 0 {
            spans.push(Span::raw(" "));
            used += 1;
        }
        for (piece, style, stop) in word.pieces {
            let w = width(&piece);
            if let Some(stop) = stop {
                hits.push((used as u16, w as u16, stop));
            }
            spans.push(Span::styled(piece, style));
            used += w;
        }
    }
    if used > 0 {
        lines.push((spans, hits));
    }
    lines
}

/// The column's content at `w` columns, built from the model.
struct Content {
    items: Vec<Item>,
    /// The inside of the card: its width less `│ ` and ` │`.
    inner: usize,
    edge: Style,
}

impl Content {
    fn rows(&self) -> usize {
        self.items
            .iter()
            .map(|item| match item {
                Item::Text(..) => 1,
                Item::Tree(rows) => *rows,
            })
            .sum()
    }

    /// A row inside the card: `│ ` the text ` │`.
    fn framed(&mut self, spans: Vec<Span<'static>>, hits: Hits) {
        let spans = clip(spans, self.inner);
        let pad = self.inner.saturating_sub(spans_width(&spans));
        let mut row = vec![Span::styled("│ ", self.edge)];
        row.extend(spans);
        row.push(Span::raw(" ".repeat(pad)));
        row.push(Span::styled(" │", self.edge));
        let hits = hits.into_iter().map(|(x, w, s)| (x + 2, w, s)).collect();
        self.items.push(Item::Text(Line::from(row), hits));
    }

    /// The card's top (`╭─╮`), bottom (`╰─╯`) or a rule across it (`├─┤`).
    fn edge_row(&mut self, left: &str, right: &str) {
        let line = format!("{left}{}{right}", "─".repeat(self.inner + 2));
        self.items.push(text(vec![Span::styled(line, self.edge)]));
    }

    /// A box inside the card, around rows of text: the link to the flow just before.
    fn boxed(&mut self, lines: Vec<Vec<Span<'static>>>, stop: DetailStop, edge: Style) {
        let w = self.inner;
        let room = w.saturating_sub(4);
        let all = (0, w as u16, stop);
        let top = format!("╭{}╮", "─".repeat(w.saturating_sub(2)));
        self.framed(vec![Span::styled(top, edge)], vec![all]);
        for line in lines {
            let line = clip(line, room);
            let pad = room.saturating_sub(spans_width(&line));
            let mut row = vec![Span::styled("│ ", edge)];
            row.extend(line);
            row.push(Span::raw(" ".repeat(pad)));
            row.push(Span::styled(" │", edge));
            self.framed(row, vec![all]);
        }
        let bottom = format!("╰{}╯", "─".repeat(w.saturating_sub(2)));
        self.framed(vec![Span::styled(bottom, edge)], vec![all]);
    }
}

fn has(model: &Model, stop: DetailStop) -> bool {
    model.focus == DETAIL && model.trace.detail_stop == stop
}

/// The header's close button at the right of what is before it.
fn with_close(
    mut spans: Vec<Span<'static>>,
    inner: usize,
    model: &Model,
    theme: &Theme,
) -> (Vec<Span<'static>>, Hits) {
    let close = bracketed("✗", theme.dim_text(), has(model, DetailStop::Close), theme);
    let room = inner.saturating_sub(4);
    spans = clip(spans, room);
    let pad = inner.saturating_sub(spans_width(&spans) + 3);
    spans.push(Span::raw(" ".repeat(pad)));
    spans.extend(close);
    let x = inner.saturating_sub(3) as u16;
    (spans, vec![(x, 3, DetailStop::Close)])
}

/// The buttons in a row, wrapping onto the next when they do not fit.
fn buttons(
    content: &mut Content,
    list: Vec<(crate::widgets::button::Button, DetailStop)>,
    theme: &Theme,
) {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut hits = Vec::new();
    let mut used = 0usize;
    for (b, stop) in list {
        let w = (b.width() as usize).min(content.inner);
        if used > 0 && used + 1 + w > content.inner {
            content.framed(std::mem::take(&mut spans), std::mem::take(&mut hits));
            used = 0;
        }
        if used > 0 {
            spans.push(Span::raw(" "));
            used += 1;
        }
        hits.push((used as u16, w as u16, stop));
        spans.extend(b.line(theme, w as u16).spans);
        used += w;
    }
    if used > 0 {
        content.framed(spans, hits);
    }
}

fn line_detail(content: &mut Content, line: &TraceLine, model: &Model, theme: &Theme) {
    let inner = content.inner;
    let sender = sender(&line.client, &line.client_addr, model.devices.list.as_ref());
    let data = line_data(line);
    // A line that was nothing but JSON has that JSON as its message; the tree shows it
    // better.
    let only_data = data.as_deref() == Some(line.message.as_str());
    let message = if line.message.is_empty() {
        "(empty line)".to_string()
    } else {
        line.message.clone()
    };

    let mut head = vec![
        Span::styled(format!("#{}", line.id), theme.dim_text()),
        Span::raw(" "),
        level_badge(line.level, theme),
    ];
    if let Some(t) = &line.tag {
        head.push(Span::raw(" "));
        head.extend(line_tag(t, theme));
    }
    let (head, hits) = with_close(head, inner, model, theme);
    content.framed(head, hits);

    // Nothing but data: `line-clamp-3`, otherwise the message large and bold.
    let mut lines = wrap(&message, inner);
    if only_data && lines.len() > 3 {
        lines.truncate(3);
        let last = lines.pop().unwrap_or_default();
        lines.push(format!("{}…", truncate(&last, inner.saturating_sub(1))));
    }
    let style = if only_data {
        theme.text()
    } else {
        theme.text().add_modifier(Modifier::BOLD)
    };
    for l in lines {
        content.framed(vec![Span::styled(l, style)], Vec::new());
    }
    let meta = format!("{} · {sender}", format_clock_local(line.time));
    for l in wrap(&meta, inner) {
        content.framed(vec![Span::styled(l, theme.dim_text())], Vec::new());
    }
    if let Some(tree) = data.as_ref().map(|_| model.trace.tree.rows().len()) {
        content.edge_row("├", "┤");
        content.items.push(Item::Tree(tree.max(1)));
        content.edge_row("├", "┤");
    }
    buttons(
        content,
        vec![
            (
                button("Copy message")
                    .variant(ButtonVariant::Ghost)
                    .focused(has(model, DetailStop::CopyMessage)),
                DetailStop::CopyMessage,
            ),
            (
                button("Copy as JSON")
                    .variant(ButtonVariant::Ghost)
                    .focused(has(model, DetailStop::CopyJson)),
                DetailStop::CopyJson,
            ),
        ],
        theme,
    );
    if let Some(before) = flow_before(&model.flows, line.id) {
        just_before(content, before, model, theme);
    }
}

/// The link to the flow just before the line: `just before #id METHOD CODE path`.
fn just_before(content: &mut Content, before: &FlowSummary, model: &Model, theme: &Theme) {
    let code = flow_code(before, theme);
    let spans = vec![
        Span::styled("just before ", theme.dim_text()),
        Span::styled(format!("#{} {} ", before.id, before.method), theme.text()),
        code,
        Span::styled(format!(" {}", before.path), theme.text()),
    ];
    let lines = wrap_anywhere(&spans, content.inner.saturating_sub(4));
    let edge = if has(model, DetailStop::JustBefore) {
        Style::new().fg(theme.wire)
    } else {
        theme.strong_border()
    };
    content.boxed(lines, DetailStop::JustBefore, edge);
}

fn flow_detail(content: &mut Content, flow: &FlowSummary, model: &Model, theme: &Theme) {
    let inner = content.inner;
    let sender = sender(&flow.client, "", model.devices.list.as_ref());
    let timing = if flow.state == FlowState::Pending {
        "pending".to_string()
    } else {
        format_duration(flow.duration_ms)
    };
    let meta = [format_clock_local(flow.started_at), timing, sender]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

    let mut head = vec![
        Span::styled(format!("#{}", flow.id), theme.dim_text()),
        Span::raw(" "),
        Span::styled(
            flow.method.clone(),
            theme.text().add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        flow_code(flow, theme),
    ];
    for t in &flow.tags {
        head.push(Span::raw(" "));
        head.push(tag(tool_name(*t), theme));
    }
    let (head, hits) = with_close(head, inner, model, theme);
    content.framed(head, hits);
    for l in wrap_anywhere(&[Span::styled(flow.url.clone(), theme.text())], inner) {
        content.framed(l, Vec::new());
    }
    for l in wrap(&meta, inner) {
        content.framed(vec![Span::styled(l, theme.dim_text())], Vec::new());
    }
    if let Some(error) = flow
        .error
        .as_ref()
        .filter(|error| flow.state == FlowState::Failed && !error.is_empty())
    {
        for l in wrap(error, inner) {
            content.framed(vec![Span::styled(l, theme.err_text())], Vec::new());
        }
    }
    buttons(
        content,
        vec![(
            button("Open in capture")
                .hint("Enter")
                .focused(has(model, DetailStop::OpenInCapture)),
            DetailStop::OpenInCapture,
        )],
        theme,
    );
}

/// `SendALine`: how an app sends a line, or that the engine is not taking any.
fn send_a_line(content: &mut Content, w: usize, model: &Model, theme: &Theme) {
    content
        .items
        .push(text(vec![caption("Send a line from your app", theme)]));
    if !accepting(model) {
        let link = if has(model, DetailStop::Settings) {
            focused(Style::new().fg(theme.wire), theme)
        } else {
            Style::new().fg(theme.wire)
        };
        let warn = theme.warn_text();
        for (spans, hits) in wrap_words(
            &[
                (DROPPED_LEAD, warn, None),
                ("Settings", link, Some(DetailStop::Settings)),
                (".", warn, None),
            ],
            w,
        ) {
            content.items.push(Item::Text(Line::from(spans), hits));
        }
    }
    // The snippet in its box, the copy button in the box's top edge.
    let copy_focus = has(model, DetailStop::CopySnippet);
    let copy = bracketed("copy", theme.muted_text(), copy_focus, theme);
    let edge = theme.border();
    let copy_w = 6;
    let left = w.saturating_sub(copy_w + 3);
    let mut top = vec![Span::styled(format!("╭{}", "─".repeat(left)), edge)];
    top.extend(copy);
    top.push(Span::styled("─╮", edge));
    content.items.push(Item::Text(
        Line::from(clip(top, w)),
        vec![(left as u16 + 1, copy_w as u16, DetailStop::CopySnippet)],
    ));
    let room = w.saturating_sub(4);
    for source in TRACE_SNIPPET.lines() {
        for l in wrap_pre(source, room) {
            let l = vec![Span::styled(l, theme.text())];
            let pad = room.saturating_sub(spans_width(&l));
            let mut row = vec![Span::styled("│ ", edge)];
            row.extend(l);
            row.push(Span::raw(" ".repeat(pad)));
            row.push(Span::styled(" │", edge));
            content.items.push(text(row));
        }
    }
    content.items.push(text(vec![Span::styled(
        format!("╰{}╯", "─".repeat(w.saturating_sub(2))),
        edge,
    )]));
    let port = model
        .app
        .status
        .as_ref()
        .map_or(9090, |status| status.engine.port);
    let lead = format!("Code on {THIS_MACHINE} that does not use the proxy posts to ");
    let url = local_trace_url(port);
    for (spans, hits) in wrap_words(
        &[
            (&lead, theme.muted_text(), None),
            (&url, theme.text(), None),
            (" instead. Plain text works too.", theme.muted_text(), None),
        ],
        w,
    ) {
        content.items.push(Item::Text(Line::from(spans), hits));
    }
}

fn build(model: &Model, w: usize, theme: &Theme) -> Content {
    let mut content = Content {
        items: Vec::new(),
        inner: w.saturating_sub(4),
        edge: theme.border(),
    };
    content.edge_row("╭", "╮");
    match shown(model) {
        Shown::Line(line) => line_detail(&mut content, &line, model, theme),
        Shown::Flow(flow) => flow_detail(&mut content, &flow, model, theme),
        Shown::Nothing => {
            for l in wrap(PLACEHOLDER, content.inner) {
                content.framed(vec![Span::styled(l, theme.dim_text())], Vec::new());
            }
        }
    }
    content.edge_row("╰", "╯");
    // `gap-4`.
    content.items.push(text(Vec::new()));
    send_a_line(&mut content, w, model, theme);
    content
}

// ---------------------------------------------------------------------------- drawing

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    sync(model);
    model.trace.detail_area = area;
    model.trace.detail_height = area.height as usize;
    if area.width < 8 || area.height == 0 {
        return;
    }
    let content = build(model, area.width as usize, theme);
    let total = content.rows();
    let height = area.height as usize;
    let state = &mut model.trace;
    state.detail_offset = state.detail_offset.min(total.saturating_sub(height));
    let offset = state.detail_offset;
    state.tree_top = None;
    state.stop_rows.clear();
    state.tree.area = Rect::default();
    let tree_focus = model.focus == DETAIL && model.trace.detail_stop == DetailStop::Tree;

    let mut y = 0usize;
    for item in content.items {
        match item {
            Item::Text(line, hits) => {
                for (_, _, stop) in &hits {
                    match model.trace.stop_rows.iter_mut().find(|(s, ..)| s == stop) {
                        Some((_, _, last)) => *last = y,
                        None => model.trace.stop_rows.push((*stop, y, y)),
                    }
                }
                if y >= offset && y < offset + height {
                    let row = area.y + (y - offset) as u16;
                    let at = Rect::new(area.x, row, area.width, 1);
                    f.render_widget(Paragraph::new(line), at);
                    for (x, w, stop) in hits {
                        let rect = Rect::new(area.x + x, row, w, 1).intersection(at);
                        model.trace.hits.push((rect, TraceHit::Detail(stop)));
                    }
                }
                y += 1;
            }
            Item::Tree(rows) => {
                model.trace.tree_top = Some(y);
                model
                    .trace
                    .stop_rows
                    .push((DetailStop::Tree, y, y + rows.saturating_sub(1)));
                let start = y.max(offset);
                let end = (y + rows).min(offset + height);
                if start < end {
                    let top = area.y + (start - offset) as u16;
                    let h = (end - start) as u16;
                    let inner = Rect::new(area.x + 2, top, area.width.saturating_sub(4), h);
                    let edge = theme.border();
                    for r in 0..h {
                        let left = Rect::new(area.x, top + r, 1, 1);
                        let right = Rect::new(area.right() - 1, top + r, 1, 1);
                        f.render_widget(Paragraph::new(Span::styled("│", edge)), left);
                        f.render_widget(Paragraph::new(Span::styled("│", edge)), right);
                    }
                    model.trace.tree.offset = start - y;
                    model.trace.tree.draw(f, inner, theme, tree_focus);
                    model
                        .trace
                        .hits
                        .push((inner, TraceHit::Detail(DetailStop::Tree)));
                }
                y += rows;
            }
        }
    }
}

// ----------------------------------------------------------------------------- events

/// Scrolls the column just far enough to show the control the keyboard is on.
fn reveal_stop(model: &mut Model) {
    let state = &mut model.trace;
    // The whole control (the link's box) where it fits, its top first.
    let rows = if state.detail_stop == DetailStop::Tree {
        state
            .tree_top
            .map(|top| (top + state.tree.selected, top + state.tree.selected))
    } else {
        state
            .stop_rows
            .iter()
            .find(|(s, ..)| *s == state.detail_stop)
            .map(|(_, first, last)| (*first, *last))
    };
    if let Some((first, last)) = rows {
        let height = state.detail_height.max(1);
        state.detail_offset = nearest(state.detail_offset, height, last);
        state.detail_offset = nearest(state.detail_offset, height, first);
    }
    model.dirty = true;
}

fn scroll(model: &mut Model, by: isize) {
    let state = &mut model.trace;
    state.detail_offset = state.detail_offset.saturating_add_signed(by);
    model.dirty = true;
}

pub fn wheel(model: &mut Model, down: bool) {
    scroll(model, if down { WHEEL } else { -WHEEL });
}

/// What a control does when pressed.
fn press(model: &mut Model, stop: DetailStop) {
    let shown = shown(model);
    match (stop, &shown) {
        (DetailStop::Close, _) => model.dirty |= model.ui.close_detail(),
        (DetailStop::CopyMessage, Shown::Line(line)) => {
            copy_text(model, &line.message, "Message");
        }
        (DetailStop::CopyJson, Shown::Line(line)) => {
            copy_text(model, &line_json(line), "Trace line");
        }
        (DetailStop::JustBefore, Shown::Line(line)) => {
            if let Some(id) = flow_before(&model.flows, line.id).map(|f| f.id) {
                open_flow(model, id);
            }
        }
        (DetailStop::OpenInCapture, Shown::Flow(flow)) => open_flow(model, flow.id),
        (DetailStop::Settings, _) => {
            model.dirty |= model.ui.open_connect(Some(ConnectPart::Settings));
        }
        (DetailStop::CopySnippet, _) => copy_text(model, TRACE_SNIPPET, "Snippet"),
        _ => {}
    }
}

/// One control on (or back) inside the column; false at its end, where Tab leaves it.
fn step(model: &mut Model, forward: bool) -> bool {
    let stops = stops(model);
    let Some(at) = stops.iter().position(|s| *s == model.trace.detail_stop) else {
        return false;
    };
    let next = if forward {
        at + 1
    } else {
        match at.checked_sub(1) {
            Some(next) => next,
            None => return false,
        }
    };
    match stops.get(next) {
        Some(stop) => {
            model.trace.detail_stop = *stop;
            reveal_stop(model);
            true
        }
        None => false,
    }
}

pub fn handle_key(model: &mut Model, key: &KeyEvent) -> bool {
    sync(model);
    match key.code {
        KeyCode::BackTab => return step(model, false),
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => return step(model, false),
        KeyCode::Tab => return step(model, true),
        _ => {}
    }
    let stop = model.trace.detail_stop;
    if stop == DetailStop::Tree && key.code != KeyCode::Esc {
        if model.trace.tree.handle_key(key) {
            reveal_stop(model);
            return true;
        }
        return false;
    }
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let page = model.trace.detail_height.max(2) as isize - 1;
    match key.code {
        _ if is_activate(key) && plain => press(model, stop),
        KeyCode::Down => scroll(model, 1),
        KeyCode::Up => scroll(model, -1),
        KeyCode::Char('j') if plain => scroll(model, 1),
        KeyCode::Char('k') if plain => scroll(model, -1),
        KeyCode::PageDown => scroll(model, page),
        KeyCode::PageUp => scroll(model, -page),
        KeyCode::Char('d') if ctrl => scroll(model, (page / 2).max(1)),
        KeyCode::Char('u') if ctrl => scroll(model, -(page / 2).max(1)),
        KeyCode::Home => scroll(model, isize::MIN / 2),
        KeyCode::End => scroll(model, isize::MAX / 2),
        KeyCode::Char('g') if plain => scroll(model, isize::MIN / 2),
        KeyCode::Char('G') if plain => scroll(model, isize::MAX / 2),
        _ => return false,
    }
    true
}

/// A press on a control of the column. The tree takes the keyboard with the press, as
/// its buttons do; the other controls are pressed without it.
pub fn click(model: &mut Model, stop: DetailStop, mouse: &MouseEvent) -> bool {
    if stop == DetailStop::Tree {
        model.focus = DETAIL;
        model.trace.detail_stop = DetailStop::Tree;
        let _ = model.trace.tree.handle_mouse(mouse);
        model.dirty = true;
        return true;
    }
    press(model, stop);
    true
}
