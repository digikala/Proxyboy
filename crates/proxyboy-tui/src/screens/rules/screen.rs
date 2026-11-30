//! `RuleScreen` of `crates/proxyboy-app/src/screens/rules/screen.rs` (RuleScreen.tsx) and
//! the `UnsavedBar` of `unsaved_bar.rs`: the list of rules on the left (`RuleList` and
//! `RuleRow` of `widgets::rule_list`), and for the rule that is selected its title, state
//! and actions over the editor, with a rail beside it.
//!
//! The editor's column scrolls by rows; the control with the focus is kept in view, the
//! wheel scrolls it otherwise. The list scrolls by rules.

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use proxyboy_logic::tools::has_name;

use super::editor::{self, list, tool_enabled, Env};
use super::last_flows;
use super::matcher_fields;
use super::specs::{Chip, Ink, Rail, RuleSpec, Run};
use crate::model::frame::Target;
use crate::model::rules::{Choice, RuleBase, RuleEditor, RuleHit, RuleStop};
use crate::model::{Focus, Model, ScreenPart};
use crate::theme::Theme;
use crate::views::focused;
use crate::widgets::button::{button, Button, ButtonVariant};
use crate::widgets::live_chip::live_chip;
use crate::widgets::reveal::nearest;
use crate::widgets::rule_list::{rule_row, ROW_HEIGHT};
use crate::widgets::switch::{switch, TRACK};
use crate::widgets::{is_activate, truncate, width, wrap, WidgetEvent};

fn rule(stop: RuleStop) -> Focus {
    Focus::Screen(ScreenPart::Rule(stop))
}

const LIST: Focus = Focus::Screen(ScreenPart::RuleList);
const PANEL: Focus = Focus::Screen(ScreenPart::RuleEditor);
const RAIL: Focus = Focus::Screen(ScreenPart::RuleRail);

/// The columns the editor's own column keeps before the rail goes under it
/// (`flex-[999_1_520px]`: the matcher's row of three fields needs about this much), and
/// the rail's widest (`railWidth`, 300 px).
const MAIN_BASIS: u16 = 64;
const RAIL_MAX: u16 = 30;
const RAIL_MIN: u16 = 24;

/// The last flows the rail shows for the draft: none for a new rule.
fn last<T: RuleBase>(e: &RuleEditor<T>, env: &Env) -> Vec<proxyboy_core::FlowSummary> {
    match &e.draft {
        Some(draft) if !e.is_new => env.stats.stat(draft.id()).last.clone(),
        _ => Vec::new(),
    }
}

/// Whether the rail takes the focus now.
fn rail_stop<T: RuleBase>(e: &RuleEditor<T>, spec: &RuleSpec<T>, last: usize) -> bool {
    e.draft.is_some()
        && match spec.rail {
            Rail::LastFlows { .. } => last > 0,
            Rail::Placeholder { stop, .. } => stop,
            Rail::Text { .. } => true,
        }
}

/// The stops after the list's (see `screens::rules::stops`).
pub fn stops<T: RuleBase>(
    e: &RuleEditor<T>,
    spec: &RuleSpec<T>,
    model: &Model,
    stops: &mut Vec<Focus>,
) {
    if e.pending(model.ui.pending_leave().is_some()) {
        stops.extend(
            [Choice::Save, Choice::Discard, Choice::Stay].map(|c| rule(RuleStop::Unsaved(c))),
        );
    }
    let Some(draft) = &e.draft else {
        stops.push(rule(RuleStop::EmptyNew));
        return;
    };
    stops.push(rule(RuleStop::Title));
    if !e.is_new {
        stops.push(rule(RuleStop::Duplicate));
    }
    stops.push(rule(RuleStop::Remove));
    if e.dirty(list(spec, &model.app)) {
        stops.push(rule(RuleStop::Save));
    }
    if let Some(m) = &spec.matcher {
        stops.extend([RuleStop::Method, RuleStop::Url, RuleStop::Mode].map(rule));
        if (m.get)(draft).mode != proxyboy_core::rules::matcher::MatchMode::Regex {
            stops.push(rule(RuleStop::Subpaths));
        }
        stops.push(rule(RuleStop::Sample));
    }
    match &spec.tool_panel {
        Some(p) => stops.extend((p.stops)(e).into_iter().map(rule)),
        None => stops.push(PANEL),
    }
    let last = match &e.draft {
        Some(draft) if !e.is_new => model.rules.stats.stat(draft.id()).last.len(),
        _ => 0,
    };
    if rail_stop(e, spec, last) {
        stops.push(RAIL);
    }
}

// ---------------------------------------------------------------------------- drawing

pub fn draw<T: RuleBase>(
    f: &mut Frame,
    area: Rect,
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    theme: &Theme,
) {
    if area.width < 20 || area.height < 3 {
        return;
    }
    // `w-[320px] border-r border-line`.
    let list_w = if area.width >= 100 { 32 } else { 28 }.min(area.width / 2);
    let list_area = Rect::new(area.x, area.y, list_w, area.height);
    let line = Rect::new(area.x + list_w, area.y, 1, area.height);
    let main = Rect::new(line.right(), area.y, area.width - list_w - 1, area.height);
    draw_list(f, list_area, e, spec, env, theme);
    let rows: Vec<Line> = (0..line.height)
        .map(|_| Line::styled("│", theme.border()))
        .collect();
    f.render_widget(Paragraph::new(rows), line);
    draw_main(f, main, e, spec, env, theme);
}

/// The list: its header (title, the tool's switch, New), what the tool does, the rows.
fn draw_list<T: RuleBase>(
    f: &mut Frame,
    area: Rect,
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    theme: &Theme,
) {
    f.buffer_mut().set_style(area, theme.panel_style());
    let enabled = tool_enabled(spec, env.app);
    let focus = *env.focus;
    // The header: `px-4 gap-2.5`, the title semibold, the switch, New.
    let mut new = button("New")
        .hint("⌘N")
        .focused(focus == rule(RuleStop::New));
    let fixed = 1 + 1 + TRACK + 1 + 1;
    if (width(spec.title) as u16) + fixed + new.width() > area.width {
        new.hint = None;
    }
    let new_w = new.width().min(area.width.saturating_sub(fixed));
    let new_x = area.right().saturating_sub(1 + new_w);
    let switch_x = new_x.saturating_sub(1 + TRACK);
    let title_w = switch_x.saturating_sub(area.x + 2);
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate(spec.title, title_w as usize),
            theme.text().add_modifier(Modifier::BOLD),
        )),
        Rect::new(area.x + 1, area.y, title_w, 1),
    );
    let label = if enabled {
        format!("{}: on. Switch all of them off", spec.title)
    } else {
        format!("{}: off. Switch them on", spec.title)
    };
    let toggle = switch(enabled, label).focused(focus == rule(RuleStop::ToolSwitch));
    let toggle_at = Rect::new(switch_x, area.y, TRACK, 1);
    toggle.draw(f, toggle_at, theme);
    let new_at = Rect::new(new_x, area.y, new_w, 1);
    new.draw(f, new_at, theme);
    env.frame
        .hit
        .push(toggle_at, Target::Rule(RuleHit::Stop(RuleStop::ToolSwitch)));
    env.frame
        .hit
        .push(new_at, Target::Rule(RuleHit::Stop(RuleStop::New)));

    // `px-4 pb-3 text-[12px] text-muted`, wrapped.
    let lines: Vec<Line> = wrap(spec.description, area.width.saturating_sub(2) as usize)
        .into_iter()
        .map(|l| Line::styled(l, theme.muted_text()))
        .collect();
    let description_h = (lines.len() as u16).min(area.height.saturating_sub(1));
    f.render_widget(
        Paragraph::new(lines),
        Rect::new(
            area.x + 1,
            area.y + 1,
            area.width.saturating_sub(2),
            description_h,
        ),
    );

    // The rows, the new rule's first.
    let rows = Rect::new(
        area.x,
        area.y + 1 + description_h,
        area.width,
        area.height.saturating_sub(1 + description_h),
    );
    env.frame.hit.push(rows, Target::Rule(RuleHit::List));
    let rules = list(spec, env.app);
    let shows_new = e.is_new && e.draft.is_some();
    let count = rules.len() + usize::from(shows_new);
    let visible = (rows.height / ROW_HEIGHT).max(1) as usize;
    let cursor = if shows_new {
        Some(0)
    } else {
        e.selected()
            .and_then(|id| rules.iter().position(|r| r.id() == id))
    };
    let mut offset = e.list_offset.min(count.saturating_sub(visible));
    if e.list_reveal {
        if let Some(cursor) = cursor {
            offset = nearest(offset, visible, cursor);
        }
        e.list_reveal = false;
    }
    e.list_offset = offset;
    let dim = !enabled;
    for (n, i) in (offset..count).enumerate() {
        let y = rows.y + n as u16 * ROW_HEIGHT;
        if y + ROW_HEIGHT > rows.bottom() {
            break;
        }
        let at = Rect::new(rows.x, y, rows.width, ROW_HEIGHT);
        if shows_new && i == 0 {
            draw_new_row(f, at, spec.noun, theme);
            env.frame.hit.push(at, Target::Rule(RuleHit::NewRow));
        } else {
            let at_rule = i - usize::from(shows_new);
            let r = &rules[at_rule];
            let lines = (spec.row)(r, env.app);
            let name = if has_name(r.name()) { r.name() } else { r.id() };
            let mut row = rule_row(
                format!("{} {name}", spec.noun),
                r.enabled(),
                lines.matches,
                lines.target,
            );
            match lines.state {
                Some((text, ink, title)) => {
                    row = row.count(text).count_title(title);
                    if let Some(ink) = ink {
                        row = row.count_style(ink_style(ink, theme));
                    }
                }
                None => row = row.count(env.stats.stat(r.id()).count.to_string()),
            }
            row.draw(f, at, theme, cursor == Some(i), dim);
            env.frame.hit.push(at, Target::Rule(RuleHit::Row(at_rule)));
            env.frame.hit.push(
                Rect::new(at.x + 1, at.y + 1, TRACK, 1),
                Target::Rule(RuleHit::RowSwitch(at_rule)),
            );
        }
        // The keyboard's place in the list.
        if focus == LIST && cursor == Some(i) {
            f.render_widget(
                Paragraph::new(Span::styled("▸", theme.focused_border())),
                Rect::new(at.x, at.y + 1, 1, 1),
            );
        }
    }
}

/// The row of the rule not saved yet: `border-t border-line bg-select`, `new mock` in
/// semibold over `not saved yet` in faint.
fn draw_new_row(f: &mut Frame, at: Rect, noun: &str, theme: &Theme) {
    f.render_widget(
        Paragraph::new("─".repeat(at.width as usize)).style(theme.border()),
        Rect::new(at.x, at.y, at.width, 1),
    );
    let body = Rect::new(at.x, at.y + 1, at.width, at.height.saturating_sub(1));
    f.buffer_mut().set_style(body, theme.selected_row());
    let room = at.width.saturating_sub(3) as usize;
    f.render_widget(
        Paragraph::new(vec![
            Line::styled(
                truncate(&format!("new {noun}"), room),
                theme.text().add_modifier(Modifier::BOLD),
            ),
            Line::styled(truncate("not saved yet", room), theme.dim_text()),
        ]),
        Rect::new(
            body.x + 2,
            body.y,
            body.width.saturating_sub(3),
            body.height,
        ),
    );
}

fn ink_style(ink: Ink, theme: &Theme) -> Style {
    match ink {
        Ink::Muted => theme.muted_text(),
        Ink::Faint => theme.dim_text(),
        Ink::Warn => theme.warn_text(),
        Ink::Err => theme.err_text(),
    }
}

/// `state_label`: `rounded-[3px] border border-strong px-2 font-mono text-faint`.
fn state_label(text: &str, max: u16, theme: &Theme) -> Line<'static> {
    let room = (max as usize).saturating_sub(4);
    Line::from(vec![
        Span::styled("[", theme.strong_border()),
        Span::styled(format!(" {} ", truncate(text, room)), theme.dim_text()),
        Span::styled("]", theme.strong_border()),
    ])
}

/// A block of the editor's column: where it starts (in rows from the column's top), how
/// tall it is, and which stops it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Bar,
    Header,
    Matcher,
    Panel,
    Rail,
}

#[derive(Clone, Copy, Debug)]
struct Placed {
    part: Part,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
}

/// The header's pieces: the chip and the buttons, in order.
fn header_buttons<T: RuleBase>(
    e: &RuleEditor<T>,
    dirty: bool,
    focus: Focus,
) -> Vec<(RuleStop, Button)> {
    let mut buttons = Vec::new();
    if !e.is_new {
        buttons.push((
            RuleStop::Duplicate,
            button("Duplicate").variant(ButtonVariant::Ghost),
        ));
    }
    buttons.push((
        RuleStop::Remove,
        button(if e.is_new { "Discard" } else { "Delete" }).variant(ButtonVariant::Ghost),
    ));
    if dirty {
        buttons.push((RuleStop::Save, button("Save").hint("⌘S")));
    }
    buttons
        .into_iter()
        .map(|(stop, b)| (stop, b.focused(focus == rule(stop))))
        .collect()
}

/// The chip beside the title.
fn chip_line<T: RuleBase>(
    e: &RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &Env,
    max: u16,
    theme: &Theme,
) -> Line<'static> {
    let Some(draft) = &e.draft else {
        return Line::default();
    };
    let count = env.stats.stat(draft.id()).count;
    let enabled = tool_enabled(spec, env.app);
    if e.is_new {
        return state_label("not saved yet", max, theme);
    }
    if let Some(chip) = spec.chip {
        return match chip(draft, count, env.app) {
            Chip::Live { text, tone, title } => {
                let mut c = live_chip().small(true).text(text).tone(tone);
                if let Some(title) = title {
                    c = c.title(title);
                }
                c.line(theme, max)
            }
            Chip::Label(text) => state_label(&text, max, theme),
        };
    }
    if draft.enabled() && enabled {
        live_chip()
            .small(true)
            .text(format!("on · {count} {}", spec.counted))
            .line(theme, max)
    } else if draft.enabled() {
        state_label(
            &format!("off: all {}s are switched off", spec.noun),
            max,
            theme,
        )
    } else {
        state_label("off", max, theme)
    }
}

/// The title's runs: the name, `on` in muted, then what the rule matches.
fn title_runs<T: RuleBase>(draft: &T, spec: &RuleSpec<T>) -> Vec<Run> {
    let mut runs = Vec::new();
    if has_name(draft.name()) {
        runs.push(Run::plain(format!("{} ", draft.name().trim())));
        runs.push(Run::inked("on", Ink::Muted));
        runs.push(Run::plain(" "));
    }
    runs.extend((spec.heading)(draft));
    runs
}

fn draw_main<T: RuleBase>(
    f: &mut Frame,
    area: Rect,
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    theme: &Theme,
) {
    env.frame.hit.push(area, Target::Rule(RuleHit::Main));
    // `px-6 py-5`.
    let pad = if area.width >= 80 { 2 } else { 1 };
    let inner = Rect::new(
        area.x + pad,
        area.y + 1,
        area.width.saturating_sub(2 * pad),
        area.height.saturating_sub(1),
    );
    if inner.width < 10 || inner.height == 0 {
        return;
    }
    let leave = env.ui.pending_leave().is_some();
    let pending = e.pending(leave);
    let Some(draft) = e.draft.clone() else {
        if pending {
            let h = bar_height(spec.noun, inner.width);
            draw_bar(
                f,
                Rect::new(inner.x, inner.y, inner.width, h),
                spec.noun,
                *env.focus,
                env,
                theme,
            );
        }
        return draw_empty(f, inner, spec, env, theme);
    };
    let focus = *env.focus;
    let dirty = editor::dirty(e, spec, env.app);
    let last = last(e, env);

    // Lay the column out in rows from its top.
    let mut placed: Vec<Placed> = Vec::new();
    let mut y = 0;
    if pending {
        let h = bar_height(spec.noun, inner.width);
        placed.push(Placed {
            part: Part::Bar,
            x: 0,
            y,
            w: inner.width,
            h,
        });
        y += h + 1;
    }
    let runs = title_runs(&draft, spec);
    let title_w: u16 = runs.iter().map(|r| width(&r.text) as u16).sum();
    let buttons = header_buttons(e, dirty, focus);
    let chip = chip_line(e, spec, env, inner.width, theme);
    let controls_w: u16 =
        chip.width() as u16 + buttons.iter().map(|(_, b)| b.width() + 2).sum::<u16>();
    let one_row = title_w + 2 + controls_w <= inner.width && e.renaming.is_none();
    let header_h = if one_row {
        1
    } else {
        1 + wrapped(&control_widths(&chip, &buttons), inner.width, 2).1
    };
    placed.push(Placed {
        part: Part::Header,
        x: 0,
        y,
        w: inner.width,
        h: header_h,
    });
    y += header_h + 1;
    let rail_w = RAIL_MAX.min(inner.width.saturating_sub(MAIN_BASIS + 2));
    let beside = rail_w >= RAIL_MIN;
    // A tool's own rail wants its own width, and goes beside the editor only with it.
    let (rail_w, beside) = spec.tool_rail.as_ref().map_or((rail_w, beside), |r| {
        let wanted = (r.width)(e);
        let w = wanted.min(inner.width.saturating_sub(MAIN_BASIS + 2));
        (w, w >= wanted)
    });
    let body_w = if beside {
        inner.width - rail_w - 2
    } else {
        inner.width
    };
    let body_top = y;
    if let Some(m) = &spec.matcher {
        let h = matcher_fields::height(m, (m.get)(&draft), env.stats, env.flows, body_w);
        placed.push(Placed {
            part: Part::Matcher,
            x: 0,
            y,
            w: body_w,
            h,
        });
        y += h + 1;
    }
    let panel_h = spec
        .tool_panel
        .as_ref()
        .map_or(3, |p| (p.height)(e, env, body_w));
    placed.push(Placed {
        part: Part::Panel,
        x: 0,
        y,
        w: body_w,
        h: panel_h,
    });
    y += panel_h + 1;
    let rail_h = match spec.rail {
        Rail::LastFlows { note, tag, .. } => {
            last_flows::height(last.len(), note, tag, if beside { rail_w } else { body_w })
        }
        Rail::Placeholder { .. } => 3,
        Rail::Text { height, .. } => height(if beside { rail_w } else { body_w }),
    };
    let rail_h = spec.tool_rail.as_ref().map_or(rail_h, |r| {
        (r.height)(e, if beside { rail_w } else { body_w })
    });
    if beside {
        placed.push(Placed {
            part: Part::Rail,
            x: body_w + 2,
            y: body_top,
            w: rail_w,
            h: rail_h,
        });
        y = y.max(body_top + rail_h + 1);
    } else {
        placed.push(Placed {
            part: Part::Rail,
            x: 0,
            y,
            w: body_w,
            h: rail_h,
        });
        y += rail_h + 1;
    }
    let total = y;

    // Keep the focused part in view; the wheel scrolls otherwise.
    let focused_part = match focus {
        Focus::Screen(ScreenPart::Rule(RuleStop::Unsaved(_))) => Some(Part::Bar),
        Focus::Screen(ScreenPart::Rule(
            RuleStop::Title | RuleStop::Duplicate | RuleStop::Remove | RuleStop::Save,
        )) => Some(Part::Header),
        Focus::Screen(ScreenPart::Rule(
            RuleStop::Method
            | RuleStop::Url
            | RuleStop::Mode
            | RuleStop::Subpaths
            | RuleStop::Sample,
        )) => Some(Part::Matcher),
        Focus::Screen(ScreenPart::RuleEditor) => Some(Part::Panel),
        Focus::Screen(ScreenPart::RuleRail) => Some(Part::Rail),
        Focus::Screen(ScreenPart::Rule(stop))
            if spec.tool_rail.as_ref().is_some_and(|r| (r.owns)(stop)) =>
        {
            Some(Part::Rail)
        }
        Focus::Screen(ScreenPart::Rule(stop)) if panel_owns(e, spec, stop) => Some(Part::Panel),
        _ => None,
    };
    let max_scroll = total.saturating_sub(inner.height);
    let mut scroll = e.scroll.min(max_scroll);
    if let Some(p) = focused_part.and_then(|part| placed.iter().find(|p| p.part == part)) {
        // The rail's cursor row, rather than the whole rail; a text rail from the row
        // the keyboard scrolled it to.
        let (top, bottom) = if p.part == Part::Rail && matches!(spec.rail, Rail::Text { .. }) {
            let most = (p.y + p.h)
                .saturating_sub(inner.height)
                .min(max_scroll)
                .saturating_sub(p.y);
            let from = (e.rail_cursor as u16).min(most);
            e.rail_cursor = from as usize;
            (p.y + from, (p.y + from + inner.height).min(p.y + p.h))
        } else if let Some((top, bottom)) = rail_rows(e, spec, focus, p.w, p.part) {
            (p.y + top, p.y + bottom)
        } else if p.part == Part::Rail && !last.is_empty() {
            let row = p.y + 1 + e.rail_cursor.min(last.len() - 1) as u16;
            (if e.rail_cursor == 0 { p.y } else { row }, row + 1)
        } else if let Some((top, bottom)) = panel_rows(e, spec, focus, p.w) {
            (p.y + top, p.y + bottom)
        } else {
            (p.y, p.y + p.h)
        };
        if bottom > scroll + inner.height {
            scroll = bottom.saturating_sub(inner.height);
        }
        if top < scroll {
            scroll = top;
        }
    }
    e.scroll = scroll;

    for p in placed {
        // A tool's own panel may be scrolled in part above the column's top.
        let own = (p.part == Part::Panel && spec.tool_panel.is_some())
            || (p.part == Part::Rail && matches!(spec.rail, Rail::Text { .. }))
            || (p.part == Part::Rail && spec.tool_rail.is_some());
        let skip = scroll.saturating_sub(p.y);
        if skip > 0 && !(own && skip < p.h) {
            continue;
        }
        let top = inner.y + p.y + skip - scroll;
        if top >= inner.bottom() {
            continue;
        }
        let room = inner.bottom() - top;
        let at = Rect::new(inner.x + p.x, top, p.w, (p.h - skip).min(room));
        // Only the rail may show in part; a part that does not fit waits for the scroll.
        if p.h - skip > room && p.part != Part::Rail && !own {
            continue;
        }
        match p.part {
            Part::Bar => draw_bar(f, at, spec.noun, focus, env, theme),
            Part::Header => {
                draw_header(f, at, e, &runs, chip.clone(), &buttons, one_row, env, theme)
            }
            Part::Matcher => {
                if let Some(m) = &spec.matcher {
                    matcher_fields::draw(
                        f, at, e, m, env.stats, env.flows, focus, env.frame, theme,
                    );
                }
            }
            Part::Panel => match &spec.tool_panel {
                Some(own) => (own.draw)(f, at, skip, e, env, theme),
                None => {
                    draw_placeholder(f, at, spec.panel, focus == PANEL, theme);
                    env.frame.hit.push(at, Target::Rule(RuleHit::Panel));
                }
            },
            Part::Rail if spec.tool_rail.is_some() => {
                if let Some(r) = &spec.tool_rail {
                    (r.draw)(f, at, skip, e, env, theme);
                }
            }
            Part::Rail => match spec.rail {
                Rail::LastFlows {
                    caption,
                    middle,
                    note,
                    tag,
                } => {
                    let cursor =
                        (focus == RAIL).then_some(e.rail_cursor.min(last.len().saturating_sub(1)));
                    last_flows::draw(
                        f,
                        at,
                        caption,
                        &last,
                        middle,
                        (note, tag),
                        cursor,
                        env.frame,
                        theme,
                    );
                }
                Rail::Placeholder { label, .. } => {
                    draw_placeholder(f, at, label, focus == RAIL, theme);
                    env.frame.hit.push(at, Target::Rule(RuleHit::Rail));
                }
                Rail::Text { draw, .. } => {
                    draw(f, at, skip, focus == RAIL, theme);
                    env.frame.hit.push(at, Target::Rule(RuleHit::Rail));
                }
            },
        }
    }
}

/// `UnsavedBar`: `rounded-lg border border-warn/45 bg-panel px-3 py-2`, the sentence and
/// Save, Discard, Stay.
fn draw_bar(f: &mut Frame, at: Rect, noun: &str, focus: Focus, env: &mut Env, theme: &Theme) {
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(theme.warn_text().add_modifier(Modifier::DIM))
        .style(theme.panel_style());
    let inner = block.inner(at);
    f.render_widget(block, at);
    if inner.width < 4 || inner.height == 0 {
        return;
    }
    let buttons = bar_buttons();
    let buttons_w: u16 = buttons.iter().map(|(_, b)| b.width() + 1).sum();
    let one_row = inner.height == 1;
    let text_w = if one_row {
        inner.width.saturating_sub(buttons_w + 1)
    } else {
        inner.width.saturating_sub(2)
    };
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate(&bar_sentence(noun), text_w as usize),
            theme.text(),
        )),
        Rect::new(inner.x + 1, inner.y, text_w, 1),
    );
    let (mut x, y) = if one_row {
        (inner.right().saturating_sub(buttons_w), inner.y)
    } else {
        (inner.x + 1, inner.y + 1)
    };
    for (choice, b) in buttons {
        let stop = RuleStop::Unsaved(choice);
        let b = b.focused(focus == rule(stop));
        let w = b.width().min(inner.right().saturating_sub(x));
        let place = Rect::new(x, y, w, 1);
        b.draw(f, place, theme);
        env.frame.hit.push(place, Target::Rule(RuleHit::Stop(stop)));
        x += w + 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_header<T: RuleBase>(
    f: &mut Frame,
    at: Rect,
    e: &mut RuleEditor<T>,
    runs: &[Run],
    chip: Line<'static>,
    buttons: &[(RuleStop, Button)],
    one_row: bool,
    env: &mut Env,
    theme: &Theme,
) {
    let focus = *env.focus;
    let on_title = focus == rule(RuleStop::Title);
    let controls_w: u16 =
        chip.width() as u16 + buttons.iter().map(|(_, b)| b.width() + 2).sum::<u16>();
    let title_room = if one_row {
        at.width.saturating_sub(controls_w + 2)
    } else {
        at.width
    };
    let title_at = Rect::new(at.x, at.y, title_room, 1);
    if e.renaming.is_some() {
        e.name.focused = on_title;
        e.name.draw(f, title_at, theme);
    } else {
        // `font-mono text-[17px] font-medium`: bold here; the keyboard on it underlines.
        let mut spans = Vec::new();
        let mut room = title_room as usize;
        for run in runs {
            let style = match run.ink {
                Some(ink) => ink_style(ink, theme),
                None => theme.text(),
            }
            .add_modifier(Modifier::BOLD);
            let style = if on_title {
                focused(style, theme)
            } else {
                style
            };
            let text = truncate(&run.text, room);
            room = room.saturating_sub(width(&text));
            spans.push(Span::styled(text, style));
            if room == 0 {
                break;
            }
        }
        f.render_widget(Paragraph::new(Line::from(spans)), title_at);
    }
    env.frame
        .hit
        .push(title_at, Target::Rule(RuleHit::Stop(RuleStop::Title)));
    let (x0, y0, room) = if one_row {
        (at.x + title_room + 2, at.y, controls_w)
    } else {
        (at.x, at.y + 1, at.width)
    };
    let widths = control_widths(&chip, buttons);
    let (places, _) = wrapped(&widths, room, 2);
    for (i, (dx, dy)) in places.into_iter().enumerate() {
        let y = y0 + dy;
        if y >= at.bottom() {
            break;
        }
        let place = Rect::new(
            x0 + dx,
            y,
            widths[i].min(at.right().saturating_sub(x0 + dx)),
            1,
        );
        if i == 0 {
            f.render_widget(Paragraph::new(chip.clone()), place);
            continue;
        }
        let (stop, b) = &buttons[i - 1];
        b.draw(f, place, theme);
        env.frame
            .hit
            .push(place, Target::Rule(RuleHit::Stop(*stop)));
    }
}

/// The chip's width, then each button's.
fn control_widths(chip: &Line<'static>, buttons: &[(RuleStop, Button)]) -> Vec<u16> {
    std::iter::once(chip.width() as u16)
        .chain(buttons.iter().map(|(_, b)| b.width()))
        .collect()
}

/// Items of `widths` laid out from the left, `gap` apart, onto as many rows of `room`
/// columns as they take (`flex-wrap`): where each goes, and the rows.
fn wrapped(widths: &[u16], room: u16, gap: u16) -> (Vec<(u16, u16)>, u16) {
    let mut places = Vec::new();
    let (mut x, mut row) = (0u16, 0u16);
    for &w in widths {
        if x > 0 && x + w > room {
            x = 0;
            row += 1;
        }
        places.push((x, row));
        x += w + gap;
    }
    (places, row + u16::from(!widths.is_empty()))
}

/// The bar's buttons, in order.
fn bar_buttons() -> [(Choice, Button); 3] {
    [
        (Choice::Save, button("Save")),
        (
            Choice::Discard,
            button("Discard").variant(ButtonVariant::Ghost),
        ),
        (Choice::Stay, button("Stay").variant(ButtonVariant::Ghost)),
    ]
}

fn bar_sentence(noun: &str) -> String {
    format!("This {noun} has unsaved edits.")
}

/// The bar's rows, borders included: the sentence and the buttons on one row when they
/// fit, else the buttons under the sentence.
fn bar_height(noun: &str, room: u16) -> u16 {
    let buttons: u16 = bar_buttons().iter().map(|(_, b)| b.width() + 1).sum();
    if width(&bar_sentence(noun)) as u16 + 2 + buttons + 2 <= room {
        3
    } else {
        4
    }
}

/// A tool's own panel or rail until its package: a card with its name.
fn draw_placeholder(f: &mut Frame, at: Rect, label: &str, on: bool, theme: &Theme) {
    let border = if on {
        theme.focused_border()
    } else {
        theme.border()
    };
    let block = Block::new().borders(Borders::ALL).border_style(border);
    let inner = block.inner(at);
    f.render_widget(block, at);
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate(label, inner.width.saturating_sub(2) as usize),
            theme.dim_text(),
        )),
        Rect::new(
            inner.x + 1,
            inner.y,
            inner.width.saturating_sub(2),
            inner.height.min(1),
        ),
    );
}

/// No rule yet: what the tool does and how to make one.
fn draw_empty<T: RuleBase>(
    f: &mut Frame,
    area: Rect,
    spec: &RuleSpec<T>,
    env: &mut Env,
    theme: &Theme,
) {
    let room = area.width.min(60);
    let description = wrap(spec.description, room as usize);
    let command = format!("Type {} in the command bar, or", spec.command);
    let new = button(format!("New {}", spec.noun))
        .hint("⌘N")
        .focused(*env.focus == rule(RuleStop::EmptyNew));
    let h = description.len() as u16 + 1 + 1 + 1 + 1;
    let mut y = area.y + area.height.saturating_sub(h) / 2;
    let centre = |w: u16| area.x + area.width.saturating_sub(w) / 2;
    for line in description {
        let w = width(&line) as u16;
        f.render_widget(
            Paragraph::new(Span::styled(line, theme.muted_text())),
            Rect::new(centre(w), y, w.min(area.width), 1),
        );
        y += 1;
    }
    y += 1;
    let command_w = (width(&command) as u16).min(area.width);
    let line = Line::from(vec![
        Span::styled("Type ", theme.dim_text()),
        Span::styled(spec.command, theme.text()),
        Span::styled(" in the command bar, or", theme.dim_text()),
    ]);
    if y < area.bottom() {
        f.render_widget(
            Paragraph::new(line),
            Rect::new(centre(command_w), y, command_w, 1),
        );
    }
    y += 2;
    let w = new.width().min(area.width);
    if y < area.bottom() {
        let at = Rect::new(centre(w), y, w, 1);
        new.draw(f, at, theme);
        env.frame
            .hit
            .push(at, Target::Rule(RuleHit::Stop(RuleStop::EmptyNew)));
    }
}

// ----------------------------------------------------------------------------- input

/// The rows of the list in order: the new rule's (None) first while there is one.
fn list_ids<T: RuleBase>(e: &RuleEditor<T>, spec: &RuleSpec<T>, env: &Env) -> Vec<Option<String>> {
    let mut ids: Vec<Option<String>> = Vec::new();
    if e.is_new && e.draft.is_some() {
        ids.push(None);
    }
    ids.extend(list(spec, env.app).iter().map(|r| Some(r.id().to_string())));
    ids
}

fn list_key<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    key: &KeyEvent,
) -> bool {
    let ids = list_ids(e, spec, env);
    if ids.is_empty() {
        return false;
    }
    let at = if e.is_new && e.draft.is_some() {
        0
    } else {
        e.selected()
            .and_then(|id| ids.iter().position(|i| i.as_deref() == Some(id)))
            .unwrap_or(0)
    };
    let last = ids.len() - 1;
    let half = 4;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let to = match key.code {
        KeyCode::Down | KeyCode::Char('j') if !ctrl => (at + 1).min(last),
        KeyCode::Up | KeyCode::Char('k') if !ctrl => at.saturating_sub(1),
        KeyCode::Home | KeyCode::Char('g') if !ctrl => 0,
        KeyCode::End | KeyCode::Char('G') if !ctrl => last,
        KeyCode::PageDown => (at + half).min(last),
        KeyCode::Char('d') if ctrl => (at + half).min(last),
        KeyCode::PageUp => at.saturating_sub(half),
        KeyCode::Char('u') if ctrl => at.saturating_sub(half),
        KeyCode::Enter => at,
        // Space switches the rule the keyboard is on, at once.
        KeyCode::Char(' ') => {
            if let Some(Some(id)) = ids.get(at) {
                let on = list(spec, env.app)
                    .iter()
                    .find(|r| r.id() == id)
                    .is_some_and(|r| r.enabled());
                editor::toggle(e, spec, env, id, !on);
            }
            return true;
        }
        _ => return false,
    };
    if let Some(Some(id)) = ids.get(to) {
        editor::select(e, spec, env, id);
    }
    e.list_reveal = true;
    *env.dirty = true;
    true
}

fn press<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env, stop: RuleStop) {
    match stop {
        RuleStop::ToolSwitch => {
            let on = !tool_enabled(spec, env.app);
            editor::set_tool_enabled(e, spec, env, on);
        }
        RuleStop::New | RuleStop::EmptyNew => editor::create(e, spec, env),
        RuleStop::Unsaved(choice) => editor::resolve(e, spec, env, choice),
        RuleStop::Duplicate => editor::duplicate(e, spec, env),
        RuleStop::Remove => editor::remove(e, spec, env),
        RuleStop::Save => {
            editor::save(e, spec, env, None);
        }
        RuleStop::Title => editor::rename(e),
        _ => {}
    }
    *env.dirty = true;
}

pub fn handle_key<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    key: &KeyEvent,
    event: &Event,
) -> bool {
    let focus = *env.focus;
    match focus {
        Focus::Screen(ScreenPart::RuleList) => list_key(e, spec, env, key),
        // A text rail: the keys scroll it, a row at a time or by pages.
        Focus::Screen(ScreenPart::RuleRail) if matches!(spec.rail, Rail::Text { .. }) => {
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            let at = e.rail_cursor;
            e.rail_cursor = match key.code {
                KeyCode::Down | KeyCode::Char('j') if !ctrl => at + 1,
                KeyCode::Up | KeyCode::Char('k') if !ctrl => at.saturating_sub(1),
                KeyCode::PageDown => at + 10,
                KeyCode::Char('d') if ctrl => at + 5,
                KeyCode::PageUp => at.saturating_sub(10),
                KeyCode::Char('u') if ctrl => at.saturating_sub(5),
                KeyCode::Home | KeyCode::Char('g') if !ctrl => 0,
                KeyCode::End | KeyCode::Char('G') if !ctrl => usize::from(u16::MAX),
                _ => return false,
            };
            *env.dirty = true;
            true
        }
        Focus::Screen(ScreenPart::RuleRail) => {
            let flows = last(e, env);
            match last_flows::handle_key(key, &flows, &mut e.rail_cursor) {
                Some(Some(id)) => {
                    *env.dirty |= env.ui.open_flow(id);
                    true
                }
                Some(None) => {
                    *env.dirty = true;
                    true
                }
                None => false,
            }
        }
        Focus::Screen(ScreenPart::Rule(RuleStop::Unsaved(choice))) => {
            // Left and Right walk the bar's buttons, as a dialog's row.
            let order = [Choice::Save, Choice::Discard, Choice::Stay];
            let at = order.iter().position(|c| *c == choice).unwrap_or(0);
            match key.code {
                KeyCode::Left => *env.focus = rule(RuleStop::Unsaved(order[at.saturating_sub(1)])),
                KeyCode::Right => *env.focus = rule(RuleStop::Unsaved(order[(at + 1).min(2)])),
                _ if is_activate(key) => press(e, spec, env, RuleStop::Unsaved(choice)),
                _ => return false,
            }
            *env.dirty = true;
            true
        }
        Focus::Screen(ScreenPart::Rule(RuleStop::Title)) if e.renaming.is_some() => {
            if super::window_key(key) || matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
                return false;
            }
            match e.name.handle(event) {
                // Enter keeps the name; Escape leaves it as it was. The title has the
                // keyboard again either way.
                Some(WidgetEvent::Submitted) => editor::keep_name(e),
                Some(WidgetEvent::Cancelled) => e.renaming = None,
                _ => {}
            }
            *env.dirty = true;
            true
        }
        Focus::Screen(ScreenPart::Rule(
            stop @ (RuleStop::Method
            | RuleStop::Url
            | RuleStop::Mode
            | RuleStop::Subpaths
            | RuleStop::Sample),
        )) => match &spec.matcher {
            Some(m) => matcher_fields::handle_key(e, m, env, stop, key, event),
            None => false,
        },
        Focus::Screen(ScreenPart::Rule(stop)) if panel_owns(e, spec, stop) => spec
            .tool_panel
            .as_ref()
            .is_some_and(|p| (p.key)(e, env, stop, key, event)),
        Focus::Screen(ScreenPart::Rule(stop)) if is_activate(key) => {
            press(e, spec, env, stop);
            true
        }
        _ => false,
    }
}

/// Whether a stop is one of the tool's own panel's.
fn panel_owns<T: RuleBase>(e: &RuleEditor<T>, spec: &RuleSpec<T>, stop: RuleStop) -> bool {
    spec.tool_panel
        .as_ref()
        .is_some_and(|p| (p.stops)(e).contains(&stop))
}

/// The rows of the tool's rail's control that has the focus, within the rail.
fn rail_rows<T: RuleBase>(
    e: &RuleEditor<T>,
    spec: &RuleSpec<T>,
    focus: Focus,
    width: u16,
    part: Part,
) -> Option<(u16, u16)> {
    let Focus::Screen(ScreenPart::Rule(stop)) = focus else {
        return None;
    };
    let rail = spec.tool_rail.as_ref().filter(|_| part == Part::Rail)?;
    (rail.rows_of)(e, stop, width)
}

/// The rows of the tool's panel's control that has the focus, within the panel.
fn panel_rows<T: RuleBase>(
    e: &RuleEditor<T>,
    spec: &RuleSpec<T>,
    focus: Focus,
    width: u16,
) -> Option<(u16, u16)> {
    let Focus::Screen(ScreenPart::Rule(stop)) = focus else {
        return None;
    };
    spec.tool_panel
        .as_ref()
        .and_then(|p| (p.rows_of)(e, stop, width))
}

pub fn handle_mouse<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    mouse: &MouseEvent,
    event: &Event,
) -> bool {
    let at = Position::new(mouse.column, mouse.row);
    let target = env.frame.hit.at(at);
    // A select's open list takes the next click, wherever it is.
    if mouse.kind == MouseEventKind::Down(MouseButton::Left) && matcher_fields::popup_open(e) {
        if let Some(m) = &spec.matcher {
            matcher_fields::click_popup(e, m, env, event);
        }
        return true;
    }
    if let Some(own) = &spec.tool_panel {
        if (own.mouse)(e, env, mouse, event) {
            return true;
        }
    }
    let Some(Target::Rule(hit)) = target else {
        return false;
    };
    match mouse.kind {
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            let down = mouse.kind == MouseEventKind::ScrollDown;
            if matches!(
                hit,
                RuleHit::List | RuleHit::Row(_) | RuleHit::RowSwitch(_) | RuleHit::NewRow
            ) {
                let count = list_ids(e, spec, env).len();
                e.list_offset = if down {
                    (e.list_offset + 1).min(count.saturating_sub(1))
                } else {
                    e.list_offset.saturating_sub(1)
                };
            } else {
                e.scroll = if down {
                    e.scroll + 1
                } else {
                    e.scroll.saturating_sub(1)
                };
            }
            *env.dirty = true;
            return true;
        }
        MouseEventKind::Down(MouseButton::Left) => {}
        _ => return true,
    }
    // A press elsewhere while naming keeps the name before what the press does.
    if e.renaming.is_some() && hit != RuleHit::Stop(RuleStop::Title) {
        editor::keep_name(e);
    }
    match hit {
        RuleHit::Stop(
            stop @ (RuleStop::Method
            | RuleStop::Url
            | RuleStop::Mode
            | RuleStop::Subpaths
            | RuleStop::Sample),
        ) => {
            if let Some(m) = &spec.matcher {
                matcher_fields::click(e, m, env, stop, event);
            }
        }
        RuleHit::Stop(RuleStop::Title) => {
            *env.focus = rule(RuleStop::Title);
            if e.renaming.is_none() {
                editor::rename(e);
            } else {
                let _ = e.name.handle(event);
            }
        }
        // Buttons do not take the focus on a press (`prevent_default`).
        RuleHit::Stop(stop) => press(e, spec, env, stop),
        RuleHit::Row(i) => {
            if let Some(id) = list(spec, env.app).get(i).map(|r| r.id().to_string()) {
                editor::select(e, spec, env, &id);
            }
        }
        RuleHit::RowSwitch(i) => {
            if let Some((id, on)) = list(spec, env.app)
                .get(i)
                .map(|r| (r.id().to_string(), r.enabled()))
            {
                editor::toggle(e, spec, env, &id, !on);
            }
        }
        RuleHit::LastFlow(id) => *env.dirty |= env.ui.open_flow(id),
        RuleHit::Rail => {
            if matches!(
                spec.rail,
                Rail::Placeholder { stop: true, .. } | Rail::Text { .. }
            ) {
                *env.focus = RAIL;
            }
        }
        RuleHit::Panel => *env.focus = PANEL,
        RuleHit::NewRow | RuleHit::List | RuleHit::Main => {}
    }
    *env.dirty = true;
    true
}

/// A bracketed paste into the focused field.
pub fn paste<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env, text: &str) {
    match *env.focus {
        Focus::Screen(ScreenPart::Rule(stop @ (RuleStop::Url | RuleStop::Sample))) => {
            if let Some(m) = &spec.matcher {
                matcher_fields::paste(e, m, env, stop, text);
            }
        }
        Focus::Screen(ScreenPart::Rule(RuleStop::Title)) if e.renaming.is_some() => {
            let _ = e.name.handle(&Event::Paste(text.to_string()));
            *env.dirty = true;
        }
        Focus::Screen(ScreenPart::Rule(stop)) if panel_owns(e, spec, stop) => {
            if let Some(own) = &spec.tool_panel {
                (own.paste)(e, env, stop, text);
            }
        }
        _ => {}
    }
}
