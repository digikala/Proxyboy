//! The Scripting screen's own panel, from `crates/reroute-app/src/screens/script/`
//! (`mod.rs`, `parts.rs`, `console.rs`, `reference.rs`; ScriptingScreen.tsx,
//! ScriptConsole.tsx and ScriptReference.tsx of the React original), on the rule-screen
//! scaffold (`screens::rules`, its `ToolPanel` hook and the `Rail::Text` rail).
//!
//! Under the matcher: the ticks Request and Response, Answer without the server with its
//! note; the editor's card (`<name>.js`, the functions it runs, `saved`/`unsaved`, the
//! JavaScript editor with the code view's colours); the console of the rule shown. The
//! reference is the rail. The editor and the console belong to the rule shown and are
//! made again for another rule, as React keys them by `draft.id`: the editor's undo
//! history and the console's lines do not carry over.
//!
//! The editor is `widgets::editor` (WP12), coloured on the lines around the cursor by
//! `views::code_view::syntax_styles`; `wrap: false` as the app's script view. Tab leaves
//! it, Escape stays in it, and Ctrl+S in it saves whether or not anything changed, so a
//! saved rule that fails the check says why (the app's `onSaveRequest`); elsewhere on the
//! screen Ctrl+S saves only edits, through the scaffold.
//!
//! The console asks the engine on the loop's tick while the screen is shown: the editor of
//! the scaffold, and this panel with it, exists only then, and only for a rule shown.
//!
//! The editor completes what a script can name (`script_completion` of reroute-logic):
//! the list opens as the user types after an identifier character or `.`, and on
//! Ctrl+Space; while it is open the status bar says `COMPLETION_HINT` in place of the
//! view's counts and keys (Ctrl+N and Esc are the list's then, not the window's).
//!
//! What differs from the app, and why:
//! - The ticks are the panel's first row, after the sample, rather than on the matcher's
//!   row: the scaffold's matcher has no slot for a tool's fields. The Tab order follows
//!   the page.
//! - Ctrl+/ toggles `//` on the selected lines as the app's Cmd+/ does; terminals without
//!   the kitty keyboard protocol send it as Ctrl+7 (Connect), where it is not reachable.

mod console;
pub mod parts;
mod reference;
pub mod store;

#[cfg(test)]
mod tests;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use reroute_core::rules::ScriptRule;
use reroute_logic::format::BodyLanguage;
use reroute_logic::tools::has_name;

use self::console::Console;
pub use self::reference::{draw as draw_reference, height as reference_height};
use super::rules::editor::{self as rule_editor, Env};
use super::rules::specs::{self, ToolPanel};
use crate::model::frame::Target;
use crate::model::rules::{RuleEditor, RuleHit, RuleStop};
use crate::model::{Focus, ScreenPart};
use crate::msg::{HostRequest, HostResult};
use crate::theme::Theme;
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::checkbox::checkbox;
use crate::widgets::editor::Editor;
use crate::widgets::{is_activate, truncate, width, wrap, WidgetEvent};

/// The controls of the panel, in Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptStop {
    Request,
    Response,
    NoServer,
    /// The script's editor.
    Code,
    /// The console's Clear.
    Clear,
    /// The console's lines, while there are any: the keyboard scrolls them.
    Console,
}

/// The editor's rows, its border included: the app's 356 px of 20 px lines.
const EDITOR_ROWS: u16 = 18;

/// Around the cursor, the lines the editor's colours are handed for: more than any view
/// shows, so the lines on screen are coloured however the view was scrolled.
const MARKED_LINES: usize = 200;

const NO_SERVER: &str = "Answer without the server";
/// The status bar while the completion list is open.
pub const COMPLETION_HINT: &str = "Tab accept · Esc close";
const NO_SERVER_NOTE: &str = "The server is not asked; onResponse starts from an empty 200.";

/// What the panel keeps while the screen is shown (`Shown` of the app's screen).
#[derive(Clone, Debug, Default)]
pub struct ScriptPanel {
    /// The rule the editor and the console belong to.
    id: Option<String>,
    pub code: Editor,
    /// The draft's code the editor last showed or wrote: the editor shows the draft's
    /// again only when it changed elsewhere (discarded edits, an agent).
    shown_code: String,
    /// The text the colours were taken of, and the style of each of its bytes.
    painted: Option<(String, Vec<Style>)>,
    pub console: Console,
    /// A poll is under way; the next answer is someone else's console's (another rule
    /// was shown while it was under way) and is dropped.
    asking: bool,
    drop_next: bool,
    /// The tick of the next poll.
    next_poll: u64,
}

fn stop(s: ScriptStop) -> RuleStop {
    RuleStop::Script(s)
}

fn script_stop(at: RuleStop) -> Option<ScriptStop> {
    match at {
        RuleStop::Script(s) => Some(s),
        _ => None,
    }
}

fn focused_stop(env: &Env) -> Option<ScriptStop> {
    match *env.focus {
        Focus::Screen(ScreenPart::Rule(RuleStop::Script(s))) => Some(s),
        _ => None,
    }
}

pub const PANEL: ToolPanel<ScriptRule> = ToolPanel {
    stops: stops_of,
    typing: |_, at| script_stop(at) == Some(ScriptStop::Code),
    sync,
    answered,
    height: |e, _env, width| layout(e, width).total,
    rows_of: |e, at, width| {
        let l = layout(e, width);
        Some(match script_stop(at)? {
            ScriptStop::Request => (l.request.1, l.request.1 + 1),
            ScriptStop::Response => (l.response.1, l.response.1 + 1),
            ScriptStop::NoServer => (l.no_server.1, l.no_server.1 + 1),
            ScriptStop::Code => (l.code, l.code + 1 + EDITOR_ROWS),
            ScriptStop::Clear => (l.console, l.console + 2),
            ScriptStop::Console => (l.console, l.total),
        })
    },
    draw,
    draw_popups: |_, _, _, _| {},
    key,
    mouse,
    paste,
};

fn stops_of(e: &RuleEditor<ScriptRule>) -> Vec<RuleStop> {
    if e.draft.is_none() {
        return Vec::new();
    }
    let mut stops = [
        ScriptStop::Request,
        ScriptStop::Response,
        ScriptStop::NoServer,
        ScriptStop::Code,
        ScriptStop::Clear,
    ]
    .map(stop)
    .to_vec();
    if !e.script.console.entries.is_empty() {
        stops.push(stop(ScriptStop::Console));
    }
    stops
}

// ------------------------------------------------------------------------- effects

/// After every message: the editor and the console follow the draft (made again for
/// another rule; the draft's code shown again when it changed elsewhere), and the console
/// asks the engine once its interval has passed.
fn sync(e: &mut RuleEditor<ScriptRule>, env: &mut Env) {
    let p = &mut e.script;
    let Some(draft) = &e.draft else {
        if p.id.is_some() {
            *p = ScriptPanel {
                asking: p.asking,
                drop_next: p.asking,
                ..ScriptPanel::default()
            };
            *env.dirty = true;
        }
        return;
    };
    if p.id.as_deref() != Some(draft.id.as_str()) {
        let mut code = Editor::new(&draft.code)
            .comment("//")
            .completion(reroute_logic::script_completion::complete);
        code.wrap = false;
        *p = ScriptPanel {
            id: Some(draft.id.clone()),
            code,
            shown_code: draft.code.clone(),
            painted: None,
            console: Console::new(draft.id.clone()),
            asking: p.asking,
            drop_next: p.asking,
            next_poll: env.now,
        };
        *env.dirty = true;
    } else if draft.code != p.shown_code {
        p.code.set_text(&draft.code);
        p.shown_code = draft.code.clone();
        *env.dirty = true;
    }
    if !p.asking && env.now >= p.next_poll {
        p.asking = true;
        p.next_poll = env.now + console::POLL_TICKS;
        env.requests
            .push(HostRequest::GetScriptLogs(p.console.last_seq));
    }
}

fn answered(e: &mut RuleEditor<ScriptRule>, env: &mut Env, result: &HostResult) {
    let HostResult::ScriptLogs(fresh) = result else {
        return;
    };
    let p = &mut e.script;
    if !p.asking {
        return;
    }
    p.asking = false;
    if p.drop_next {
        // Asked for by the console before; this one asks at once.
        p.drop_next = false;
        p.next_poll = env.now;
        return;
    }
    if p.id.is_some() && p.console.take(fresh.clone()) {
        *env.dirty = true;
    }
}

// -------------------------------------------------------------------------- layout

/// Where the panel's pieces go, in rows from its top and columns from its left.
#[derive(Clone, Debug, Default)]
struct Layout {
    /// The ticks: (column, row, width).
    request: (u16, u16, u16),
    response: (u16, u16, u16),
    no_server: (u16, u16, u16),
    /// The note's lines beside or under Answer without the server: (column, row, text).
    note: Vec<(u16, u16, String)>,
    /// The editor card's header row; the editor's box is under it.
    code: u16,
    /// The console card's top row.
    console: u16,
    total: u16,
}

fn tick(checked: bool, label: &str) -> u16 {
    checkbox(checked, label).width()
}

fn layout(e: &RuleEditor<ScriptRule>, width_: u16) -> Layout {
    let mut l = Layout::default();
    let Some(draft) = &e.draft else {
        return l;
    };
    let w = width_.max(1);
    // Request and Response, `gap-2.5`, wrapped.
    let request_w = tick(false, "Request");
    let response_w = tick(false, "Response");
    l.request = (0, 0, request_w.min(w));
    l.response = if request_w + 2 + response_w <= w {
        (request_w + 2, 0, response_w)
    } else {
        (0, 1, response_w.min(w))
    };
    let mut y = l.response.1 + 1;
    // Answer without the server and, while it is ticked, its note: `gap-x-3`, wrapped.
    let no_server_w = tick(false, NO_SERVER);
    l.no_server = (0, y, no_server_w.min(w));
    if draft.answer_without_server {
        let note_w = width(NO_SERVER_NOTE) as u16;
        if no_server_w + 2 + note_w <= w {
            l.note
                .push((no_server_w + 2, y, NO_SERVER_NOTE.to_string()));
        } else {
            for line in wrap(NO_SERVER_NOTE, w as usize) {
                y += 1;
                l.note.push((0, y, line));
            }
        }
    }
    y += 2;
    l.code = y;
    y += 1 + EDITOR_ROWS + 1;
    l.console = y;
    // The card: its borders, the header, the lines.
    let inner = w.saturating_sub(4);
    y += 2 + 1 + e.script.console.body_rows(inner);
    l.total = y;
    l
}

// --------------------------------------------------------------------------- drawing

/// The editor's colours for the lines around the cursor, as marks.
fn paint(p: &mut ScriptPanel, theme: &Theme) {
    let text = p.code.text();
    if p.painted.as_ref().map(|(t, _)| t) != Some(&text) {
        let styles = crate::views::code_view::syntax_styles(&text, BodyLanguage::Javascript, theme)
            .unwrap_or_default();
        p.painted = Some((text, styles));
    }
    let Some((text, styles)) = &p.painted else {
        return;
    };
    let plain = crate::theme::code::CodeTheme::for_theme(theme).text;
    let (cursor, _) = p.code.cursor();
    let from = cursor.saturating_sub(MARKED_LINES);
    let to = cursor + MARKED_LINES;
    let mut marks = Vec::new();
    let mut start = 0;
    for (n, line) in text.split('\n').enumerate() {
        if n > to {
            break;
        }
        if n >= from {
            let mut run: Option<(usize, Style)> = None;
            for (i, _) in line
                .char_indices()
                .chain(std::iter::once((line.len(), ' ')))
            {
                let style = if i < line.len() {
                    styles.get(start + i).copied().unwrap_or(plain)
                } else {
                    plain
                };
                match run {
                    Some((_, s)) if s == style => {}
                    Some((at, s)) => {
                        if s != plain {
                            marks.push(((n, at), (n, i), s));
                        }
                        run = Some((i, style));
                    }
                    None => run = Some((i, style)),
                }
            }
        }
        start += line.len() + 1;
    }
    p.code.set_marks(marks);
}

fn draw(
    f: &mut Frame,
    at: Rect,
    skip: u16,
    e: &mut RuleEditor<ScriptRule>,
    env: &mut Env,
    theme: &Theme,
) {
    let Some(draft) = e.draft.clone() else {
        return;
    };
    let l = layout(e, at.width);
    let focus = focused_stop(env);
    let dirty = rule_editor::dirty(e, &specs::SCRIPT, env.app);
    // A row of the panel on screen, or None while it is scrolled away or cut off.
    let row = |y: u16| -> Option<u16> {
        let y = y.checked_sub(skip)?;
        (y < at.height).then_some(at.y + y)
    };
    let mut hit = |f: &mut Frame, x: u16, y: u16, w: u16, line: Line<'static>, s: ScriptStop| {
        if let Some(sy) = row(y) {
            let place = Rect::new(at.x + x, sy, w.min(at.width.saturating_sub(x)), 1);
            f.render_widget(Paragraph::new(line), place);
            env.frame
                .hit
                .push(place, Target::Rule(RuleHit::Stop(stop(s))));
        }
    };

    // The ticks.
    let ticks = [
        (
            ScriptStop::Request,
            l.request,
            checkbox(draft.run_on_request, "Request"),
        ),
        (
            ScriptStop::Response,
            l.response,
            checkbox(parts::runs_on_response(&draft), "Response")
                .disabled(draft.answer_without_server),
        ),
        (
            ScriptStop::NoServer,
            l.no_server,
            checkbox(draft.answer_without_server, NO_SERVER),
        ),
    ];
    for (s, (x, y, w), b) in ticks {
        let line = b.focused(focus == Some(s)).line(theme, w);
        hit(f, x, y, w, line, s);
    }
    for (x, y, text) in &l.note {
        if let Some(sy) = row(*y) {
            let room = at.width.saturating_sub(*x);
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate(text, room as usize),
                    theme.dim_text(),
                )),
                Rect::new(at.x + x, sy, room, 1),
            );
        }
    }

    // The editor's card: `<name>.js`, the functions, saved or unsaved.
    if let Some(sy) = row(l.code) {
        let name = if has_name(&draft.name) {
            draft.name.trim().to_string()
        } else {
            "script".to_string()
        };
        let state = if dirty { "unsaved" } else { "saved" };
        let functions = parts::functions(&draft);
        let right = width(state) as u16;
        let room = at.width.saturating_sub(right + 2) as usize;
        let file = truncate(&format!("{name}.js"), room);
        let functions_room = room.saturating_sub(width(&file) + 2);
        let functions = truncate(&functions, functions_room);
        let used = width(&file)
            + if functions.is_empty() {
                0
            } else {
                2 + width(&functions)
            };
        let line = Line::from(vec![
            Span::styled(file, theme.text()),
            Span::raw(if functions.is_empty() { "" } else { "  " }),
            Span::styled(functions, theme.dim_text()),
            Span::raw(" ".repeat((at.width as usize).saturating_sub(used + right as usize))),
            Span::styled(state, theme.dim_text()),
        ]);
        f.render_widget(Paragraph::new(line), Rect::new(at.x, sy, at.width, 1));
    }
    // The editor's box, as much of it as is on screen.
    let top = (l.code + 1).max(skip);
    let bottom = (l.code + 1 + EDITOR_ROWS).min(skip + at.height);
    if bottom > top + 2 {
        let place = Rect::new(at.x, at.y + top - skip, at.width, bottom - top);
        let p = &mut e.script;
        p.code.focused = focus == Some(ScriptStop::Code);
        paint(p, theme);
        p.code.draw(f, place, theme);
        env.frame
            .hit
            .push(place, Target::Rule(RuleHit::Stop(stop(ScriptStop::Code))));
    }

    // The console's card: `CONSOLE` and Clear, then the lines or the empty line.
    let console = &e.script.console;
    let w = at.width as usize;
    let inner = at.width.saturating_sub(4);
    // The keyboard on the lines: the card's border in wire.
    let on_list = focus == Some(ScriptStop::Console);
    let border = if on_list {
        theme.focused_border()
    } else {
        theme.border()
    };
    let edge = |left: &str, right: &str| {
        Line::styled(
            format!("{left}{}{right}", "─".repeat(w.saturating_sub(2))),
            border,
        )
    };
    let boxed = |content: Line<'static>| {
        let pad = (inner as usize).saturating_sub(content.width());
        let mut spans = vec![Span::styled("│ ", border)];
        spans.extend(content.spans);
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(" │", border));
        Line::from(spans)
    };
    let clear = button("Clear")
        .variant(ButtonVariant::Ghost)
        .disabled(console.entries.is_empty())
        .focused(focus == Some(ScriptStop::Clear));
    let clear_w = clear.width().min(inner);
    let title_w = inner.saturating_sub(clear_w + 1) as usize;
    let mut header = vec![Span::styled(truncate("CONSOLE", title_w), theme.dim_text())];
    header.push(Span::raw(" ".repeat(
        (inner as usize).saturating_sub(width(&header[0].content) + clear_w as usize),
    )));
    header.extend(clear.line(theme, clear_w).spans);
    let mut rows = vec![edge("╭", "╮"), boxed(Line::from(header))];
    rows.extend(console.lines(inner, theme).into_iter().map(boxed));
    rows.push(edge("╰", "╯"));
    let lines_top = l.console + 2;
    let lines_h = console.body_rows(inner);
    for (i, line) in rows.into_iter().enumerate() {
        if let Some(sy) = row(l.console + i as u16) {
            f.render_widget(Paragraph::new(line), Rect::new(at.x, sy, at.width, 1));
        }
    }
    if let Some(sy) = row(l.console + 1) {
        let place = Rect::new(at.x + 2 + inner.saturating_sub(clear_w), sy, clear_w, 1);
        env.frame
            .hit
            .push(place, Target::Rule(RuleHit::Stop(stop(ScriptStop::Clear))));
    }
    if !e.script.console.entries.is_empty() {
        let first = lines_top.max(skip);
        let last = (lines_top + lines_h).min(skip + at.height);
        if last > first {
            env.frame.hit.push(
                Rect::new(at.x, at.y + first - skip, at.width, last - first),
                Target::Rule(RuleHit::Stop(stop(ScriptStop::Console))),
            );
        }
    }
}

// ----------------------------------------------------------------------------- input

fn press(e: &mut RuleEditor<ScriptRule>, env: &mut Env, s: ScriptStop) {
    let Some(draft) = &e.draft else {
        return;
    };
    match s {
        ScriptStop::Request => {
            let on = !draft.run_on_request;
            rule_editor::edit(e, env, |rule| rule.run_on_request = on);
        }
        // Disabled without the server: its function runs anyway.
        ScriptStop::Response if draft.answer_without_server => {}
        ScriptStop::Response => {
            let on = !draft.run_on_response;
            rule_editor::edit(e, env, |rule| rule.run_on_response = on);
        }
        ScriptStop::NoServer => {
            let on = !draft.answer_without_server;
            rule_editor::edit(e, env, |rule| rule.answer_without_server = on);
        }
        // The engine keeps one console for all scripts, so this empties it for every
        // script. Disabled while there is nothing to clear.
        ScriptStop::Clear => {
            if !e.script.console.entries.is_empty() {
                env.requests.push(HostRequest::ClearScriptLogs);
                e.script.console.clear();
            }
        }
        ScriptStop::Code | ScriptStop::Console => {}
    }
    *env.dirty = true;
}

/// The editor changed: the draft takes its text.
fn edited(e: &mut RuleEditor<ScriptRule>, env: &mut Env) {
    let text = e.script.code.text();
    e.script.shown_code = text.clone();
    if e.draft.as_ref().is_some_and(|draft| draft.code != text) {
        rule_editor::edit(e, env, |rule| rule.code = text);
    }
    *env.dirty = true;
}

fn key(
    e: &mut RuleEditor<ScriptRule>,
    env: &mut Env,
    at: RuleStop,
    key: &KeyEvent,
    event: &Event,
) -> bool {
    let Some(s) = script_stop(at) else {
        return false;
    };
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match s {
        ScriptStop::Code => {
            // The editor's own Ctrl+S: saves whether or not anything changed.
            if ctrl && key.code == KeyCode::Char('s') {
                rule_editor::save(e, &specs::SCRIPT, env, None);
                *env.dirty = true;
                return true;
            }
            e.script.code.focused = true;
            match e.script.code.handle(event) {
                Some(WidgetEvent::Changed) => {
                    edited(e, env);
                    true
                }
                _ => {
                    let wants = e.script.code.wants(key);
                    *env.dirty |= wants;
                    wants
                }
            }
        }
        ScriptStop::Console => {
            let c = &mut e.script.console;
            let page = console::MAX_ROWS as isize;
            match key.code {
                KeyCode::Down | KeyCode::Char('j') if !ctrl => c.scroll(1),
                KeyCode::Up | KeyCode::Char('k') if !ctrl => c.scroll(-1),
                KeyCode::PageDown => c.scroll(page),
                KeyCode::PageUp => c.scroll(-page),
                KeyCode::Char('d') if ctrl => c.scroll(page / 2),
                KeyCode::Char('u') if ctrl => c.scroll(-page / 2),
                KeyCode::Home | KeyCode::Char('g') if !ctrl => c.scroll_to(false),
                KeyCode::End | KeyCode::Char('G') if !ctrl => c.scroll_to(true),
                _ => return false,
            }
            *env.dirty = true;
            true
        }
        _ if is_activate(key) => {
            press(e, env, s);
            true
        }
        _ => false,
    }
}

/// Whether the script's editor has the keyboard and its completion list is open.
pub fn completion_open(model: &crate::model::Model) -> bool {
    model.focus == Focus::Screen(ScreenPart::Rule(stop(ScriptStop::Code)))
        && matches!(
            &model.rules.shown,
            Some(crate::model::rules::Shown::Script(e)) if e.script.code.completion_open()
        )
}

/// The status bar's hint for the panel's stop that has the focus.
pub fn hint(model: &crate::model::Model) -> Option<&'static str> {
    completion_open(model).then_some(COMPLETION_HINT)
}

fn mouse(e: &mut RuleEditor<ScriptRule>, env: &mut Env, m: &MouseEvent, event: &Event) -> bool {
    let position = Position::new(m.column, m.row);
    let Some(Target::Rule(RuleHit::Stop(RuleStop::Script(s)))) = env.frame.hit.at(position) else {
        // A drag that left the editor still selects in it.
        if matches!(m.kind, MouseEventKind::Drag(MouseButton::Left))
            && focused_stop(env) == Some(ScriptStop::Code)
        {
            return e.script.code.handle(event).is_some();
        }
        return false;
    };
    match (s, m.kind) {
        (ScriptStop::Code, _) => {
            if matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) {
                *env.focus = Focus::Screen(ScreenPart::Rule(stop(ScriptStop::Code)));
            }
            if e.script.code.handle(event) == Some(WidgetEvent::Changed) {
                edited(e, env);
            }
            *env.dirty = true;
            true
        }
        (ScriptStop::Console, MouseEventKind::ScrollDown) => {
            e.script.console.scroll(1);
            *env.dirty = true;
            true
        }
        (ScriptStop::Console, MouseEventKind::ScrollUp) => {
            e.script.console.scroll(-1);
            *env.dirty = true;
            true
        }
        (ScriptStop::Console, MouseEventKind::Down(MouseButton::Left)) => {
            *env.focus = Focus::Screen(ScreenPart::Rule(stop(ScriptStop::Console)));
            *env.dirty = true;
            true
        }
        // A tick or Clear: pressed without taking the keyboard, as the scaffold's buttons.
        (_, MouseEventKind::Down(MouseButton::Left)) => {
            press(e, env, s);
            true
        }
        // The wheel elsewhere on the panel scrolls the column.
        _ => false,
    }
}

fn paste(e: &mut RuleEditor<ScriptRule>, env: &mut Env, at: RuleStop, text: &str) {
    if script_stop(at) != Some(ScriptStop::Code) {
        return;
    }
    e.script.code.focused = true;
    if e.script.code.handle(&Event::Paste(text.to_string())) == Some(WidgetEvent::Changed) {
        edited(e, env);
    }
}
