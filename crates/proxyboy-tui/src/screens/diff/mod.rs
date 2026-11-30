//! Diff: two JSON documents side by side, with what was added, removed and changed.
//! Port of `crates/proxyboy-app/src/screens/diff/mod.rs` (DiffScreen.tsx); the rows are
//! `list` (DiffList.tsx), the inputs `model::compare` (src/store/compare.ts).
//!
//! The page, top to bottom: the title with the counts, the two side pickers, the options
//! (Answers or Requests, "Paste JSON…", Sort keys, Show unchanged lines), the card with
//! each side's caption and actions over the rows of the comparison (or the two text
//! areas, or why there is nothing to compare), and the bar of the current difference.
//! The status bar says what the comparison ran with (`status`).
//!
//! What differs from the app, and why:
//! - The text areas are `widgets::editor` (tui-textarea-2, ARCHITECTURE.md D9), as the
//!   app's code editors: you type, the comparison runs again once typing has paused for
//!   200 ms (`model::compare::COMPARE_DELAY`, on the loop's tick), each has its own find
//!   box on Ctrl+F, Esc stays in it. A bracketed paste in a text area goes in at its
//!   cursor; with the focus on a side's picker or buttons it replaces that side's text,
//!   and elsewhere it goes to the side that still needs text (the app's rule for which
//!   text area "Paste JSON…" focuses). The differences are marked inside the text (the
//!   app's `mark_style`, alpha colours mixed over the field) while the text is the one
//!   compared; while typing the marks wait for the next comparison rather than follow the
//!   edits.
//! - "Open file" opens a path field on the side, with Tab completion (`path`), in place
//!   of the system's file dialog; Enter reads the file, Esc closes the field.
//! - ↓ and ↑ step through the differences as in the app (the actions table writes them
//!   `Down` and `Up`), with `j` and `k` beside them, from anywhere on the screen but a
//!   field, an open picker or a text area. On the list, `g` and `G` (Home, End) go to the
//!   first and last difference and Ctrl+D, Ctrl+U (Page Down, Page Up) scroll half a page.
//! - The app's buttons `↑`, `↓` are `Up` and `Down`, its swap icon `<->`, and the counts'
//!   `−` is `-` (D7). Tooltips have no hover to show on.

pub mod list;
pub mod path;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

use proxyboy_logic::diff_parts::{
    change_of, count_kinds, display_path, side_caption, side_name, status_text, text_marks, Item,
    Parsed, Side, SideOrigin,
};
use proxyboy_logic::format::format_bytes;
use proxyboy_logic::json_diff::{js_pretty, DifferenceKind};

use crate::actions::{self, Action};
use crate::model::compare::{at, name, word, CompareSide, DiffStop, SIDES};
use crate::model::frame::Target;
use crate::model::ui::View;
use crate::model::{Focus, Model, ScreenPart};
use crate::theme::Theme;
use crate::views::{bracketed, focused};
use crate::widgets::button::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::segmented::{segmented, SegmentedOption};
use crate::widgets::{click, cols, is_activate, rows, truncate, width, wrap, WidgetEvent};

const CARD: Focus = Focus::Screen(ScreenPart::Diff);

fn stop(stop: DiffStop) -> Focus {
    Focus::Screen(ScreenPart::DiffStop(stop))
}

/// The columns "Open file", "Format" and "Clear" take in a side's header, gaps included.
const SIDE_BUTTONS: u16 = 11 + 1 + 8 + 1 + 7;

// ---------------------------------------------------------------------------- reading

/// The status bar's account of the comparison (`DiffScreen::render`).
pub fn status(model: &Model) -> String {
    let c = &model.compare;
    let empty = c.left.text.trim().is_empty() && c.right.text.trim().is_empty();
    let problem = SIDES
        .into_iter()
        .find_map(|side| match &c.parsed[at(side)] {
            Parsed::Error(_) => Some(format!("the {} side is not valid JSON", word(side))),
            Parsed::Empty if !empty => Some(format!("the {} side is empty", word(side))),
            _ => None,
        });
    status_text(c.diff.as_ref(), c.sort_keys, problem.as_deref())
}

/// The status bar's line for the focused control: the app's tooltip of "Sort keys".
pub fn hint(model: &Model) -> Option<String> {
    (model.focus == stop(DiffStop::SortKeys)).then(|| {
        "Lay out object members alphabetically. Member order never counts as a difference."
            .to_string()
    })
}

/// The screen's tab stops in the order of the page (`views/tab_order.rs` puts them
/// between the bars). Disabled buttons are not stops, as in the app.
pub fn stops(model: &Model) -> Vec<Focus> {
    let c = &model.compare;
    let mut stops = vec![
        stop(DiffStop::Picker(Side::Left)),
        stop(DiffStop::Picker(Side::Right)),
        stop(DiffStop::Part),
        stop(DiffStop::Editing),
        stop(DiffStop::SortKeys),
        stop(DiffStop::ShowUnchanged),
    ];
    for side in SIDES {
        if side == Side::Right {
            stops.push(stop(DiffStop::Swap));
        }
        if c.path.as_ref().is_some_and(|p| p.side == side) {
            stops.push(stop(DiffStop::Path));
            continue;
        }
        let text = &c.side(side).text;
        stops.push(stop(DiffStop::Open(side)));
        if !text.trim().is_empty() {
            stops.push(stop(DiffStop::Format(side)));
        }
        if !text.is_empty() {
            stops.push(stop(DiffStop::Clear(side)));
        }
    }
    stops.push(CARD);
    if c.editing {
        stops.push(stop(DiffStop::RightEditor));
    } else if c.total() > 0 {
        stops.extend([
            stop(DiffStop::Previous),
            stop(DiffStop::Next),
            stop(DiffStop::CopyPath),
        ]);
    }
    stops
}

/// The stop of a side's text area: the card for the left, its own for the right.
fn editor_slot(side: Side) -> Focus {
    match side {
        Side::Left => CARD,
        Side::Right => stop(DiffStop::RightEditor),
    }
}

/// The side whose text area has the keyboard.
fn editor_focused(model: &Model) -> Option<Side> {
    if !model.compare.editing {
        return None;
    }
    SIDES
        .into_iter()
        .find(|side| model.focus == editor_slot(*side))
}

/// What follows the focus before every draw and after every event: the pickers' lists
/// and the path field close when the focus leaves them, the pickers follow the flows,
/// the text areas follow loads, swaps, formats and clears (their own edits are already
/// in them).
fn sync(model: &mut Model) {
    let editing = editor_focused(model);
    for side in SIDES {
        let c = &mut model.compare;
        let i = at(side);
        if c.side(side).text != c.shown[i] {
            let text = c.side(side).text.clone();
            c.editors[i].set_text(&text);
            c.shown[i] = text;
            c.marked[i] = false;
        }
        c.editors[i].focused = editing == Some(side);
    }
    model.compare.sync_pickers(&model.flows);
    for side in SIDES {
        let has = model.focus == stop(DiffStop::Picker(side));
        let picker = &mut model.compare.pickers[at(side)];
        picker.focused = has;
        if !has && picker.open {
            picker.open = false;
            model.dirty = true;
        }
    }
    if model.focus != stop(DiffStop::Path) && model.compare.path.is_some() {
        model.dirty |= model.compare.close_path();
    }
    if let Some(path) = model.compare.path.as_mut() {
        path.field.focused = true;
    }
}

// ---------------------------------------------------------------------------- drawing

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    sync(model);
    f.render_widget(Block::new().style(theme.page()), area);
    if area.width < 20 || area.height < 8 {
        return;
    }
    // `px-6 py-5 gap-5`: a column each side; the rows of air only where there is room.
    let tall = area.height >= 30;
    let gap = u16::from(tall);
    let page = Rect::new(
        area.x + 1,
        area.y + gap,
        area.width - 2,
        area.height.saturating_sub(gap * 2),
    );
    let bottom = page.bottom();
    let mut y = page.y;
    let rest = |y: u16| Rect::new(page.x, y, page.width, bottom.saturating_sub(y));

    y += title(f, rest(y), model, theme) + gap;
    y += pickers(f, rest(y), model, theme);
    y += options(f, rest(y), model, theme) + gap;

    let c = &model.compare;
    let bar = c.diff.is_some() && !c.editing;
    let bar_rows = if bar { 1 + gap } else { 0 };
    let room = bottom.saturating_sub(y).saturating_sub(bar_rows);
    let header = header_rows(model, page.width.saturating_sub(2));
    let card_h = if c.editing {
        room
    } else if c.diff.is_some() {
        (2 + header + c.items.len() as u16).min(room)
    } else {
        let lines = problems(model, theme)
            .iter()
            .map(|(text, _)| wrap(text, page.width.saturating_sub(4) as usize).len())
            .sum::<usize>() as u16;
        (2 + header + lines + 2 * gap).min(room)
    };
    card(
        f,
        Rect::new(page.x, y, page.width, card_h),
        header,
        model,
        theme,
    );
    y += card_h + gap;
    if bar && y < bottom {
        current_bar(f, Rect::new(page.x, y, page.width, 1), model, theme);
    }

    // The pickers' lists, over the page.
    for side in SIDES {
        model.compare.pickers[at(side)].draw_popup(f, area, theme);
    }
}

/// The heading ("Diff", or "#12 against #14") and the counts. Rows used.
fn title(f: &mut Frame, area: Rect, model: &Model, theme: &Theme) -> u16 {
    let c = &model.compare;
    let empty = c.left.text.trim().is_empty() && c.right.text.trim().is_empty();
    let bold = theme.text().add_modifier(Modifier::BOLD);
    let heading: Vec<(String, Style)> = if empty {
        vec![("Diff".into(), bold)]
    } else {
        vec![
            (side_name(&c.left.origin, &c.left.text), bold),
            (" against ".into(), theme.dim_text()),
            (side_name(&c.right.origin, &c.right.text), bold),
        ]
    };
    let mut chips: Vec<Span<'static>> = Vec::new();
    if let Some(diff) = &c.diff {
        let counts = count_kinds(diff);
        for (glyph, text, color) in [
            ("+", format!("{} added", counts.added), theme.fg),
            ("-", format!("{} removed", counts.removed), theme.err),
            ("~", format!("{} changed", counts.changed), theme.wire),
        ] {
            if !chips.is_empty() {
                chips.push(Span::raw(" "));
            }
            chips.push(Span::styled("[", theme.strong_border()));
            chips.push(Span::styled(
                glyph,
                Style::new().fg(color).add_modifier(Modifier::BOLD),
            ));
            chips.push(Span::styled(format!(" {text}"), Style::new().fg(color)));
            chips.push(Span::styled("]", theme.strong_border()));
        }
    }
    let chips_w: u16 = chips.iter().map(|s| width(&s.content) as u16).sum();
    let heading_w: u16 = heading.iter().map(|(t, _)| width(t) as u16).sum();
    // `flex-wrap`: the counts go under the heading when both do not fit.
    let one_row = chips.is_empty() || heading_w.min(20) + 2 + chips_w <= area.width;
    let heading_room = if one_row && !chips.is_empty() {
        area.width.saturating_sub(chips_w + 2)
    } else {
        area.width
    };
    let mut spans = list::clip(heading, heading_room as usize);
    if one_row && !chips.is_empty() {
        let used: u16 = spans.iter().map(|s| width(&s.content) as u16).sum();
        spans.push(Span::raw(
            " ".repeat((area.width - chips_w - used) as usize),
        ));
        spans.extend(chips.clone());
    }
    f.render_widget(Paragraph::new(Line::from(spans)), rows(area, 0, 1));
    if one_row {
        return 1;
    }
    f.render_widget(Paragraph::new(Line::from(chips)), rows(area, 1, 1));
    2
}

/// The two side pickers, each under its label. Rows used.
fn pickers(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) -> u16 {
    let half = area.width.saturating_sub(2) / 2;
    for side in SIDES {
        let x = if side == Side::Left { 0 } else { half + 2 };
        let w = if side == Side::Left {
            half
        } else {
            area.width.saturating_sub(half + 2)
        };
        let column = cols(rows(area, 0, 2), x, w);
        let has = model.focus == stop(DiffStop::Picker(side));
        let label = if has {
            theme.focused_border()
        } else {
            theme.muted_text()
        };
        f.render_widget(
            Paragraph::new(Span::styled(name(side), label)),
            rows(column, 0, 1),
        );
        let trigger = rows(column, 1, 1);
        model.compare.pickers[at(side)].draw(f, trigger, theme);
        model
            .frame
            .hit
            .push(column, Target::Region(stop(DiffStop::Picker(side))));
    }
    2
}

/// Answers or Requests, the text areas' toggle and the two options, wrapped onto a second
/// row when they do not fit (`flex-wrap`). Rows used.
fn options(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) -> u16 {
    let c = &model.compare;
    let has = |s: DiffStop| model.focus == stop(s);
    let part = segmented(
        vec![
            SegmentedOption::new("Answers"),
            SegmentedOption::new("Requests"),
        ],
        match c.part {
            proxyboy_logic::diff_parts::ComparePart::Response => 0,
            proxyboy_logic::diff_parts::ComparePart::Request => 1,
        },
        "Compare",
    )
    .focused(has(DiffStop::Part));
    let editing = button(if c.editing {
        "Show differences"
    } else {
        "Paste JSON…"
    })
    .pressed(c.editing)
    .focused(has(DiffStop::Editing));
    let sort = checkbox(c.sort_keys, "Sort keys").focused(has(DiffStop::SortKeys));
    let unchanged =
        checkbox(c.show_unchanged, "Show unchanged lines").focused(has(DiffStop::ShowUnchanged));
    let widths = [
        part.width(),
        editing.width(),
        sort.width(),
        unchanged.width(),
    ];
    let mut placed = [(0u16, 0u16); 4];
    let (mut x, mut row) = (0u16, 0u16);
    for (i, w) in widths.iter().enumerate() {
        if x > 0 && x + w > area.width {
            row += 1;
            x = 0;
        }
        placed[i] = (x, row);
        x += w + 2;
    }
    let slot = |i: usize| {
        let (x, row) = placed[i];
        cols(rows(area, row, 1), x, widths[i])
    };
    part.draw(f, slot(0), theme);
    editing.draw(f, slot(1), theme);
    sort.draw(f, slot(2), theme);
    unchanged.draw(f, slot(3), theme);
    for (i, s) in [
        DiffStop::Part,
        DiffStop::Editing,
        DiffStop::SortKeys,
        DiffStop::ShowUnchanged,
    ]
    .into_iter()
    .enumerate()
    {
        model.frame.hit.push(slot(i), Target::Region(stop(s)));
    }
    row + 1
}

/// The rows a side's header takes: one, or two when a side's caption and buttons do not
/// fit beside each other or a path field is open.
fn header_rows(model: &Model, inner_width: u16) -> u16 {
    let c = &model.compare;
    let number = list::number_width(c.diff.as_ref().map_or(0, |d| d.rows.len()));
    let half = inner_width.saturating_sub(number + list::GLYPH_WIDTH) / 2;
    if c.path.is_some() || half < SIDE_BUTTONS + 16 {
        2
    } else {
        1
    }
}

fn card(f: &mut Frame, area: Rect, header: u16, model: &mut Model, theme: &Theme) {
    if area.height < 3 {
        return;
    }
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border())
        .style(theme.panel_style());
    let inner = block.inner(area);
    f.render_widget(block, area);
    let rows_total = model
        .compare
        .diff
        .as_ref()
        .map_or(0, |diff| diff.rows.len());
    let number = list::number_width(rows_total);
    let head = rows(inner, 0, header);
    let [_, left, glyph, right] = list::columns(head, number);
    side_header(f, left, Side::Left, model, theme);
    side_header(f, right, Side::Right, model, theme);
    // The swap button, in the glyph column.
    let swap = rows(glyph, 0, 1);
    let style = if model.focus == stop(DiffStop::Swap) {
        focused(theme.muted_text(), theme)
    } else {
        theme.muted_text()
    };
    f.render_widget(Paragraph::new(Span::styled("<->", style)), swap);
    model
        .frame
        .hit
        .push(swap, Target::Region(stop(DiffStop::Swap)));

    let body = Rect::new(
        inner.x,
        inner.y + header.min(inner.height),
        inner.width,
        inner.height.saturating_sub(header),
    );
    if model.compare.editing {
        editors(f, body, number, model, theme);
    } else if model.compare.diff.is_some() {
        model.compare.set_list_rows(body.height as usize);
        model.compare.list_area = body;
        list::draw(f, body, &model.compare, theme);
        model.frame.hit.push(body, Target::Region(CARD));
    } else {
        let lines = problems(model, theme);
        let mut y = u16::from(body.height > lines.len() as u16 + 1);
        for (text, style) in lines {
            for line in wrap(&text, body.width.saturating_sub(2) as usize) {
                let w = width(&line) as u16;
                let x = body.width.saturating_sub(w) / 2;
                f.render_widget(
                    Paragraph::new(Span::styled(line, style)),
                    cols(rows(body, y, 1), x, w),
                );
                y += 1;
            }
        }
        model.frame.hit.push(body, Target::Region(CARD));
    }
}

/// The caption over one side, with what can be done to it (`side_header`).
fn side_header(f: &mut Frame, area: Rect, side: Side, model: &mut Model, theme: &Theme) {
    // `px-2.5`: a column of air each side, as the rows have.
    let area = cols(area, 1, area.width.saturating_sub(2));
    if area.width == 0 {
        return;
    }
    let c = &model.compare;
    if let Some(path) = c.path.as_ref().filter(|p| p.side == side) {
        let input = rows(area, 0, 1);
        path.field.draw(f, input, theme);
        if !path.candidates.is_empty() {
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate(&path.candidates.join("  "), area.width as usize),
                    theme.dim_text(),
                )),
                rows(area, 1, 1),
            );
        }
        model
            .frame
            .hit
            .push(input, Target::Region(stop(DiffStop::Path)));
        return;
    }
    let state = c.side(side);
    let edited = state.text != state.original;
    // For a flow, the source carries its method and address after the id.
    let address = match state.origin {
        SideOrigin::Flow { .. } => state
            .source
            .split(" · ")
            .skip(1)
            .collect::<Vec<_>>()
            .join(" · "),
        _ => String::new(),
    };
    let has_text = !state.text.trim().is_empty();
    let buttons = [
        (DiffStop::Open(side), "Open file", false),
        (DiffStop::Format(side), "Format", !has_text),
        (DiffStop::Clear(side), "Clear", state.text.is_empty()),
    ];
    let mut caption = vec![(
        side_caption(&state.origin, edited).to_uppercase(),
        theme.dim_text(),
    )];
    if !address.is_empty() {
        caption.push((format!(" · {address}"), theme.dim_text()));
    }
    let two_rows = area.height >= 2;
    let caption_room = if two_rows {
        area.width
    } else {
        area.width.saturating_sub(SIDE_BUTTONS + 1)
    };
    f.render_widget(
        Paragraph::new(Line::from(list::clip(caption, caption_room as usize))),
        rows(area, 0, 1),
    );
    let (row, mut x) = if two_rows {
        (1, 0)
    } else {
        (0, area.width.saturating_sub(SIDE_BUTTONS))
    };
    let line = rows(area, row, 1);
    for (s, label, disabled) in buttons {
        let has = model.focus == stop(s) && !disabled;
        let mut spans = bracketed(label, theme.muted_text(), has, theme);
        if disabled {
            for span in &mut spans {
                span.style = span.style.add_modifier(Modifier::DIM);
            }
        }
        let w = width(label) as u16 + 2;
        let slot = cols(line, x, w);
        f.render_widget(Paragraph::new(Line::from(spans)), slot);
        if !disabled {
            model.frame.hit.push(slot, Target::Region(stop(s)));
        }
        x += w + 1;
    }
}

/// The two text areas, each with the parser's verdict under it (`editors_view`).
fn editors(f: &mut Frame, body: Rect, number: u16, model: &mut Model, theme: &Theme) {
    let [_, left, _, right] = list::columns(body, number);
    for (side, area) in [(Side::Left, left), (Side::Right, right)] {
        let slot = if side == Side::Left {
            CARD
        } else {
            stop(DiffStop::RightEditor)
        };
        let c = &mut model.compare;
        let text = c.side(side).text.clone();
        let editor = rows(area, 0, area.height.saturating_sub(1));
        mark(c, side, theme);
        c.editors[at(side)].draw(f, editor, theme);
        let status = rows(area, area.height.saturating_sub(1), 1);
        let (line, style) = match &c.parsed[at(side)] {
            Parsed::Empty => (
                "Paste or type JSON, or open a file".to_string(),
                theme.dim_text(),
            ),
            Parsed::Error(message) => (message.clone(), theme.err_text()),
            Parsed::Ok(_) => (
                format!("Valid JSON · {}", format_bytes(Some(text.len() as u64))),
                theme.muted_text(),
            ),
        };
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(&format!(" {line}"), status.width as usize),
                style,
            )),
            status,
        );
        model.frame.hit.push(editor, Target::Region(slot));
    }
}

/// The differences inside a side's text area (`sync_marks`), while the text areas are
/// shown and the side holds the text the comparison was made of; none otherwise.
fn mark(c: &mut crate::model::compare::Compare, side: Side, theme: &Theme) {
    let i = at(side);
    if c.marked[i] {
        return;
    }
    c.marked[i] = true;
    let text = c.side(side).text.clone();
    let marks = match &c.diff {
        // A text with `\r` is shown without it: its offsets would not match.
        Some(diff) if c.editing && text == c.compared[i] && !text.contains('\r') => {
            text_marks(diff, side, &text)
                .into_iter()
                .filter(|m| m.from < m.to && m.to <= text.len())
                .map(|m| (m.from..m.to, mark_style(m.kind, theme)))
                .collect()
        }
        _ => Vec::new(),
    };
    c.editors[i].set_ranges(marks);
}

/// `mark_style`: added on the fg at 16 %, removed on `err_bg` struck through in err,
/// changed on the wire at 28 %, mixed over the field as the terminal has no alpha.
fn mark_style(kind: DifferenceKind, theme: &Theme) -> Style {
    match kind {
        DifferenceKind::Added => Style::new().bg(list::mix(theme.field, theme.fg, 0.16)),
        DifferenceKind::Removed => Style::new()
            .bg(theme.err_bg)
            .fg(theme.err)
            .add_modifier(Modifier::CROSSED_OUT),
        DifferenceKind::Changed => Style::new().bg(list::mix(theme.field, theme.wire, 0.28)),
    }
}

/// Why there is nothing to show yet: one sentence per side that is empty or broken.
fn problems(model: &Model, theme: &Theme) -> Vec<(String, Style)> {
    let parsed = &model.compare.parsed;
    let faint = theme.dim_text();
    if matches!(parsed, [Parsed::Empty, Parsed::Empty]) {
        return vec![(
            "Pick a captured flow for each side, paste JSON or open a file.".to_string(),
            faint,
        )];
    }
    SIDES
        .into_iter()
        .filter_map(|side| match &parsed[at(side)] {
            Parsed::Empty => Some((
                format!(
                    "The {} side is empty: pick a flow, paste JSON or open a file.",
                    word(side)
                ),
                faint,
            )),
            Parsed::Error(message) => Some((
                format!("The {} side is not valid JSON: {message}", word(side)),
                theme.err_text(),
            )),
            Parsed::Ok(_) => None,
        })
        .collect()
}

/// The bar under the card: which difference of how many, its path and what changed, and
/// the buttons to step and copy (`current_bar`).
fn current_bar(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    let c = &model.compare;
    let Some(diff) = &c.diff else {
        return;
    };
    let total = diff.differences.len();
    let Some(difference) = diff.differences.get(c.current).filter(|_| total > 0) else {
        f.buffer_mut().set_style(area, theme.panel_style());
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(" The two documents are the same.", area.width as usize),
                theme.muted_text(),
            )),
            area,
        );
        return;
    };
    let base = Style::new().fg(theme.fg).bg(theme.wire_bg);
    f.buffer_mut().set_style(area, base);
    let (from, to) = change_of(diff, difference);
    let (from, to) = (from.unwrap_or_default(), to.unwrap_or_default());
    let mut spans = vec![
        (
            format!(" {} of {total}", c.current + 1),
            base.fg(theme.muted),
        ),
        ("  ".into(), base),
        (
            display_path(&difference.path),
            base.add_modifier(Modifier::BOLD),
        ),
        ("  ".into(), base),
    ];
    let wire = base.fg(theme.wire).add_modifier(Modifier::BOLD);
    match difference.kind {
        DifferenceKind::Added => {
            spans.push(("added ".into(), base.fg(theme.faint)));
            spans.push((to, wire));
        }
        DifferenceKind::Removed => {
            spans.push(("removed ".into(), base.fg(theme.faint)));
            spans.push((from, base.fg(theme.err).add_modifier(Modifier::CROSSED_OUT)));
        }
        DifferenceKind::Changed => {
            spans.push((from, base.fg(theme.muted)));
            spans.push((" → ".into(), base.fg(theme.faint)));
            spans.push((to, wire));
        }
    }
    let buttons = [
        (DiffStop::Previous, "Up"),
        (DiffStop::Next, "Down"),
        (DiffStop::CopyPath, "Copy path"),
    ];
    let buttons_w: u16 = buttons.iter().map(|(_, l)| width(l) as u16 + 3).sum();
    let text_room = area.width.saturating_sub(buttons_w + 1);
    f.render_widget(
        Paragraph::new(Line::from(list::clip(spans, text_room as usize))),
        area,
    );
    let mut x = area.width.saturating_sub(buttons_w);
    for (s, label) in buttons {
        let has = model.focus == stop(s);
        let spans = bracketed(label, base.fg(theme.muted), has, theme);
        let w = width(label) as u16 + 2;
        let slot = cols(area, x, w);
        f.render_widget(Paragraph::new(Line::from(spans)), slot);
        model.frame.hit.push(slot, Target::Region(stop(s)));
        x += w + 1;
    }
}

// ----------------------------------------------------------------------------- events

/// ↓ or ↑ of the actions table, and the status bar's hints: the next or previous
/// difference, while there are differences and no text areas (`keys_active`).
pub fn step(model: &mut Model, by: isize) {
    if model.ui.view != View::Diff || !model.compare.keys_active() {
        return;
    }
    let current = model.compare.current as isize;
    model.dirty |= model.compare.go(current + by);
}

/// The side a paste goes to: the one whose control or text area has the focus, else the
/// one that still needs text (`toggle_editing`'s choice).
fn paste_side(model: &Model) -> Side {
    let c = &model.compare;
    match model.focus {
        Focus::Screen(ScreenPart::DiffStop(
            DiffStop::Picker(side)
            | DiffStop::Open(side)
            | DiffStop::Format(side)
            | DiffStop::Clear(side),
        )) => side,
        Focus::Screen(ScreenPart::DiffStop(DiffStop::RightEditor)) => Side::Right,
        CARD if c.editing => Side::Left,
        _ => {
            if c.left.text.trim().is_empty() || !c.right.text.trim().is_empty() {
                Side::Left
            } else {
                Side::Right
            }
        }
    }
}

/// A bracketed paste while Diff is shown: into the path field when it has the focus,
/// else the side's whole text (the stand-in text area has no cursor to paste at).
pub fn handle_paste(model: &mut Model, text: &str) {
    sync(model);
    if model.compare.pickers.iter().any(|p| p.open) {
        return;
    }
    if model.focus == stop(DiffStop::Path) {
        if let Some(path) = model.compare.path.as_mut() {
            if path.field.handle(&Event::Paste(text.to_string())) == Some(WidgetEvent::Changed) {
                path.candidates.clear();
                model.dirty = true;
            }
        }
        return;
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // In a text area: at its cursor, over its selection.
    if let Some(side) = editor_focused(model) {
        let editor = &mut model.compare.editors[at(side)];
        if editor.handle(&Event::Paste(text)) == Some(WidgetEvent::Changed) {
            edited(model, side);
        }
        model.dirty = true;
        return;
    }
    let side = paste_side(model);
    model.dirty |= model.compare.set_text(side, text);
}

/// A text area's edit: its text is the side's, compared once typing pauses.
fn edited(model: &mut Model, side: Side) {
    let text = model.compare.editors[at(side)].text();
    let now = model.ticks;
    model.compare.typed(side, text, now);
    model.dirty = true;
}

/// The key of the control that has the focus, before the actions table. True when the
/// screen took it.
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    if actions::is(Action::Quit, key) {
        return false;
    }
    sync(model);
    // An open picker owns the keys.
    if let Some(side) = SIDES
        .into_iter()
        .find(|side| model.compare.pickers[at(*side)].open)
    {
        picker_event(model, side, event);
        return true;
    }
    let Focus::Screen(part) = model.focus else {
        return false;
    };
    match part {
        ScreenPart::DiffStop(DiffStop::Path) => path_key(model, key, event),
        ScreenPart::DiffStop(DiffStop::Picker(side)) => picker_event(model, side, event),
        ScreenPart::DiffStop(DiffStop::Part) => match key.code {
            KeyCode::Left => {
                switch_part(model, proxyboy_logic::diff_parts::ComparePart::Response);
                true
            }
            KeyCode::Right => {
                switch_part(model, proxyboy_logic::diff_parts::ComparePart::Request);
                true
            }
            _ => false,
        },
        ScreenPart::DiffStop(DiffStop::RightEditor) => editor_key(model, Side::Right, key, event),
        ScreenPart::DiffStop(s) if is_activate(key) => {
            press(model, s);
            true
        }
        ScreenPart::Diff if model.compare.editing => editor_key(model, Side::Left, key, event),
        ScreenPart::Diff => list_key(model, key),
        _ => false,
    }
}

/// Keys on the list: the first and last difference, half a page down and up. ↓ ↑ `j`
/// `k` are the actions table's.
fn list_key(model: &mut Model, key: &KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let half = (model.compare.list_rows / 2).max(1) as isize;
    let total = model.compare.total() as isize;
    match key.code {
        KeyCode::Char('g') | KeyCode::Home if !ctrl => {
            if model.compare.keys_active() {
                model.dirty |= model.compare.go(0);
            }
            true
        }
        KeyCode::Char('G') | KeyCode::End if !ctrl => {
            if model.compare.keys_active() {
                model.dirty |= model.compare.go(total - 1);
            }
            true
        }
        KeyCode::Char('d') if ctrl => {
            model.dirty |= model.compare.scroll(half);
            true
        }
        KeyCode::PageDown => {
            model.dirty |= model.compare.scroll(half);
            true
        }
        KeyCode::Char('u') if ctrl => {
            model.dirty |= model.compare.scroll(-half);
            true
        }
        KeyCode::PageUp => {
            model.dirty |= model.compare.scroll(-half);
            true
        }
        _ => false,
    }
}

/// Keys in a text area: the editor's, its find box's; Tab and the window's keys go on.
fn editor_key(model: &mut Model, side: Side, key: &KeyEvent, event: &Event) -> bool {
    let editor = &mut model.compare.editors[at(side)];
    editor.focused = true;
    if !editor.wants(key) {
        return false;
    }
    if editor.handle(event) == Some(WidgetEvent::Changed) {
        edited(model, side);
    }
    model.dirty = true;
    true
}

/// The path field: Tab completes, Enter reads the file, Esc closes the field and gives
/// the focus back to "Open file"; the rest is the field's. Shift+Tab leaves it.
fn path_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    let Some(path) = model.compare.path.as_mut() else {
        return false;
    };
    let side = path.side;
    // The window's keys with Ctrl (Ctrl+K, Ctrl+F, Ctrl+Q) go on; the line's own stay.
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let editing = matches!(
        key.code,
        KeyCode::Char('a' | 'e' | 'w' | 'u' | 'h')
            | KeyCode::Backspace
            | KeyCode::Delete
            | KeyCode::Left
            | KeyCode::Right
    );
    if ctrl && !editing {
        return false;
    }
    match key.code {
        KeyCode::BackTab => false,
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => false,
        KeyCode::Tab => {
            let (completed, candidates) = path::complete(path.field.text());
            if completed != path.field.text() {
                path.field.set_text(completed);
            }
            path.candidates = candidates;
            model.dirty = true;
            true
        }
        _ => match path.field.handle(event) {
            Some(WidgetEvent::Submitted) => {
                let typed = path.field.text().trim().to_string();
                if !typed.is_empty() {
                    let _ = model.compare.close_path();
                    model.focus = stop(DiffStop::Open(side));
                    model.diff_open_file(side, path::expand(&typed));
                }
                model.dirty = true;
                true
            }
            Some(WidgetEvent::Cancelled) => {
                let _ = model.compare.close_path();
                model.focus = stop(DiffStop::Open(side));
                model.dirty = true;
                true
            }
            Some(WidgetEvent::Changed) => {
                path.candidates.clear();
                model.dirty = true;
                true
            }
            // Letters, cursor keys: the field's, even when nothing changed. The window's
            // keys with Ctrl (Ctrl+K, Ctrl+Q) go on.
            _ => {
                !key.modifiers.contains(KeyModifiers::CONTROL)
                    || matches!(key.code, KeyCode::Char('a' | 'e' | 'w' | 'u'))
            }
        },
    }
}

/// An event for a side's picker; true when it was the picker's.
fn picker_event(model: &mut Model, side: Side, event: &Event) -> bool {
    let picker = &mut model.compare.pickers[at(side)];
    picker.focused = true;
    match picker.handle(event) {
        Some(WidgetEvent::Selected(i)) => {
            let value = picker.options.get(i).map(|o| o.value.clone());
            if let Some(value) = value {
                pick_source(model, side, &value);
            }
            model.dirty = true;
            true
        }
        Some(_) => {
            model.dirty = true;
            true
        }
        None => model.compare.pickers[at(side)].open,
    }
}

/// `DiffScreen::pick_source`.
fn pick_source(model: &mut Model, side: Side, value: &str) {
    if value == "pasted" {
        model.dirty |= model.compare.detach(side);
    } else if let Some(id) = value.strip_prefix("flow:").and_then(|id| id.parse().ok()) {
        let part = model.compare.part;
        model.diff_load_flow(side, id, part);
    }
    // The select is the side's: what did not load goes back to what the side holds.
    model.compare.pickers[at(side)].selected = None;
    model.compare.sync_pickers(&model.flows);
}

fn switch_part(model: &mut Model, part: proxyboy_logic::diff_parts::ComparePart) {
    if model.compare.part != part {
        model.diff_switch_part(part);
    }
}

/// A control pressed, by Enter, Space or a click.
fn press(model: &mut Model, s: DiffStop) {
    let c = &mut model.compare;
    match s {
        DiffStop::Editing => toggle_editing(model),
        DiffStop::SortKeys => {
            let on = !c.sort_keys;
            model.dirty |= c.set_sort_keys(on);
        }
        DiffStop::ShowUnchanged => {
            let on = !c.show_unchanged;
            model.dirty |= c.set_show_unchanged(on);
        }
        DiffStop::Open(side) => {
            model.dirty |= c.open_path(side);
            model.focus = stop(DiffStop::Path);
        }
        DiffStop::Format(side) => format_side(model, side),
        DiffStop::Clear(side) => model.dirty |= c.load(side, CompareSide::default()),
        DiffStop::Swap => model.dirty |= c.swap(),
        DiffStop::Previous => step(model, -1),
        DiffStop::Next => step(model, 1),
        DiffStop::CopyPath => {
            let path = c
                .diff
                .as_ref()
                .and_then(|diff| diff.differences.get(c.current))
                .map(|d| d.path.clone());
            if let Some(path) = path {
                crate::views::context_menu::copy(model, &path);
            }
        }
        DiffStop::Picker(_) | DiffStop::Part | DiffStop::Path | DiffStop::RightEditor => {}
    }
}

/// `DiffScreen::toggle_editing`: the text areas come with the focus in the side that
/// still needs text, else the left one.
fn toggle_editing(model: &mut Model) {
    let c = &mut model.compare;
    let next = !c.editing;
    let target = if c.left.text.trim().is_empty() || !c.right.text.trim().is_empty() {
        CARD
    } else {
        stop(DiffStop::RightEditor)
    };
    model.dirty |= c.set_editing(next);
    if next {
        model.focus = target;
    }
}

/// `DiffScreen::format_side`.
fn format_side(model: &mut Model, side: Side) {
    match &model.compare.parsed[at(side)] {
        Parsed::Ok(value) => {
            let pretty = js_pretty(value);
            model.dirty |= model.compare.set_text(side, pretty);
        }
        _ => model.toast(format!("The {} side is not valid JSON", word(side))),
    }
}

/// The mouse on the screen: a picker's open list first, the wheel over the list or a
/// text area, a click on a control (focus and press), a row (its difference) or a fold
/// (unfolded). True when the screen took it.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent, event: &Event) -> bool {
    sync(model);
    if let Some(side) = SIDES
        .into_iter()
        .find(|side| model.compare.pickers[at(*side)].open)
    {
        if matches!(mouse.kind, MouseEventKind::Down(_)) {
            picker_event(model, side, event);
            return true;
        }
        return false;
    }
    let at_ = Position::new(mouse.column, mouse.row);
    let target = model.frame.hit.at(at_);
    let wheel = match mouse.kind {
        MouseEventKind::ScrollDown => Some(3),
        MouseEventKind::ScrollUp => Some(-3),
        _ => None,
    };
    // Over a text area the wheel scrolls it; a drag goes on selecting in the focused one.
    if model.compare.editing {
        let under = SIDES
            .into_iter()
            .find(|side| model.compare.editors[at(*side)].rect().contains(at_));
        let dragging = matches!(mouse.kind, MouseEventKind::Drag(_));
        let side = if dragging {
            editor_focused(model)
        } else if wheel.is_some() {
            under
        } else {
            None
        };
        if let Some(side) = side {
            let _ = model.compare.editors[at(side)].handle(event);
            model.dirty = true;
            return true;
        }
    }
    if let Some(by) = wheel {
        if matches!(target, Some(Target::Region(CARD))) && !model.compare.editing {
            model.dirty |= model.compare.scroll(by);
            return true;
        }
        return false;
    }
    if click(event).is_none() {
        return false;
    }
    let Some(Target::Region(Focus::Screen(part))) = target else {
        return false;
    };
    let focus = Focus::Screen(part);
    if model.focus != focus {
        model.focus = focus;
        model.dirty = true;
        sync(model);
    }
    match part {
        ScreenPart::Diff if !model.compare.editing => click_row(model, at_),
        ScreenPart::Diff => editor_click(model, Side::Left, event),
        ScreenPart::DiffStop(DiffStop::RightEditor) => editor_click(model, Side::Right, event),
        ScreenPart::DiffStop(DiffStop::Picker(side)) => {
            picker_event(model, side, event);
        }
        ScreenPart::DiffStop(DiffStop::Path) => {
            if let Some(path) = model.compare.path.as_mut() {
                path.field.handle(event);
            }
        }
        ScreenPart::DiffStop(DiffStop::Part) => {
            // `[ Answers │ Requests ]`: the bar between them splits the two.
            let start = model
                .frame
                .hit
                .rect(Target::Region(focus))
                .map_or(0, |r| r.x);
            let part = if mouse.column < start + 2 + width("Answers") as u16 + 2 {
                proxyboy_logic::diff_parts::ComparePart::Response
            } else {
                proxyboy_logic::diff_parts::ComparePart::Request
            };
            switch_part(model, part);
        }
        ScreenPart::DiffStop(s) => press(model, s),
        _ => {}
    }
    true
}

/// A click in a text area: the cursor there, or its find box's buttons.
fn editor_click(model: &mut Model, side: Side, event: &Event) {
    let editor = &mut model.compare.editors[at(side)];
    editor.focused = true;
    let _ = editor.handle(event);
    model.dirty = true;
}

/// A click on the list: a row picks its difference, a fold opens.
fn click_row(model: &mut Model, at_: Position) {
    let c = &mut model.compare;
    let area = c.list_area;
    if !area.contains(at_) {
        return;
    }
    let index = c.offset + (at_.y - area.y) as usize;
    match c.items.get(index).copied() {
        Some(Item::Row { row }) => {
            let pick = c.diff.as_ref().and_then(|d| d.rows[row].diff);
            if let Some(difference) = pick {
                model.dirty |= c.pick(difference);
            }
        }
        Some(Item::Fold { from, .. }) => model.dirty |= c.unfold(from),
        None => {}
    }
}

#[cfg(test)]
mod tests;
