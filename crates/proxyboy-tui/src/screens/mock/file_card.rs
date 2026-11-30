//! `MockFileCard` of `crates/proxyboy-app/src/screens/mock/file_card.rs`
//! (`MockFileCard.tsx`): a mock's file, what it holds, in the editor, with how the engine
//! will read it.
//!
//! A rounded card (`card`): the file's name and "File holds" over a line; for a file of
//! your own the note and "Copy into the built-in editor"; why the file could not be
//! read; the editor; the footer with saved / unsaved / read-only, what the engine will
//! make of the text, Format, and the key. Rows wrap as the CSS's `flex-wrap` does.

use proxyboy_core::rules::MockTarget;
use proxyboy_logic::drafts::extension_for;
use proxyboy_logic::format::BodyLanguage;
use proxyboy_logic::http_message::{detect_format, MessageFormat};
use proxyboy_logic::mock_text::{base_name, json_check, JsonCheck};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

use super::{stop, MockStop, E};
use crate::model::frame::Target;
use crate::model::rules::RuleHit;
use crate::model::{Focus, ScreenPart};
use crate::screens::rules::editor::Env;
use crate::theme::Theme;
use crate::widgets::{truncate, width, wrap};

/// What the file holds, as the "File holds" choice says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Body,
    Message,
}

/// How the engine reads the text: a full message only when it starts with "HTTP/".
pub fn holds(content: &str) -> Holds {
    if detect_format(content) == MessageFormat::Body {
        Holds::Body
    } else {
        Holds::Message
    }
}

/// The editor's language for the text: the message, else JSON or plain text.
pub fn language(content: &str) -> BodyLanguage {
    if detect_format(content) != MessageFormat::Body {
        BodyLanguage::Http
    } else if extension_for(content) == "json" {
        BodyLanguage::Json
    } else {
        BodyLanguage::Text
    }
}

/// The editor's colours, made again when its text changed.
fn paint(e: &mut E, theme: &Theme) {
    let text = e.mock.editor.text();
    if e.mock.painted.as_deref() == Some(text.as_str()) {
        return;
    }
    let ranges = crate::views::code_view::highlight_ranges(&text, language(&text), theme);
    e.mock.editor.set_ranges(ranges);
    e.mock.painted = Some(text);
}

const OWN_NOTE: &str =
    "A file of your own: edit it in your own editor. Changes apply to the next request.";
const NOT_A_STATUS_LINE: &str =
    "the first line is not a status line such as HTTP/1.1 200 OK, so all of it is sent as the body";

/// The parts of the card from its top, with the rows each takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Header,
    Own,
    Error,
    Code,
    Footer,
}

/// One item of a wrapped row: its text, its colour, and the stop it is when it is one.
#[derive(Clone, Debug)]
struct Item {
    text: String,
    style: Style,
    stop: Option<MockStop>,
    /// Pushed to the right of its row (`ml-auto`).
    right: bool,
}

/// Items laid out in rows of `width` with `gap` columns between, as `flex-wrap` does;
/// an item wider than the row is clipped. Each item with its row and column.
fn flow(items: &[Item], width: u16, gap: u16) -> (Vec<(usize, u16, u16)>, u16) {
    let mut placed = Vec::new();
    let (mut row, mut x) = (0u16, 0u16);
    for (i, item) in items.iter().enumerate() {
        let w = (width_of(&item.text)).min(width);
        if x > 0 && x + gap + w > width {
            row += 1;
            x = 0;
        }
        let at = if x == 0 { 0 } else { x + gap };
        placed.push((i, row, at));
        x = at + w;
    }
    // `ml-auto`: the last item of its row goes to the right edge.
    for (i, row_of, at) in placed.iter_mut() {
        if items[*i].right {
            let w = width_of(&items[*i].text).min(width);
            *at = (*at).max(width.saturating_sub(w));
            let _ = row_of;
        }
    }
    (placed, row + 1)
}

fn width_of(text: &str) -> u16 {
    width(text).min(u16::MAX as usize) as u16
}

fn editable(e: &E) -> bool {
    super::editable(e)
}

/// The footer's items, in the app's order.
fn footer_items(e: &E, theme: &Theme, focus: Focus) -> Vec<Item> {
    let content = &e.mock.content;
    let editable = editable(e);
    let saved = !e.is_new
        && e.draft.as_ref().is_some_and(
            |d| matches!(&d.target, MockTarget::File { path, .. } if !path.is_empty()),
        )
        && e.mock.disk.as_deref() == Some(content.as_str());
    let state = if !editable {
        "read-only"
    } else if saved {
        "saved"
    } else {
        "unsaved"
    };
    let faint = theme.dim_text();
    let mut items = vec![Item {
        text: state.into(),
        style: faint,
        stop: None,
        right: false,
    }];
    if detect_format(content) == MessageFormat::Invalid {
        items.push(Item {
            text: NOT_A_STATUS_LINE.into(),
            style: theme.warn_text(),
            stop: None,
            right: false,
        });
    }
    match json_check(content) {
        Some(JsonCheck::Ok) => items.push(Item {
            text: "valid JSON body".into(),
            style: faint,
            stop: None,
            right: false,
        }),
        Some(JsonCheck::Error(error)) => items.push(Item {
            text: error,
            style: theme.warn_text(),
            stop: None,
            right: false,
        }),
        None => {}
    }
    if editable {
        let focused = focus == Focus::Screen(ScreenPart::Rule(stop(MockStop::Format)));
        let style = if focused {
            theme
                .focused_border()
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            theme.muted_text().add_modifier(Modifier::UNDERLINED)
        };
        items.push(Item {
            text: "Format".into(),
            style,
            stop: Some(MockStop::Format),
            right: false,
        });
    }
    items.push(Item {
        text: if editable {
            "Ctrl+S save · Ctrl+F find"
        } else {
            "Ctrl+F find"
        }
        .into(),
        style: faint,
        stop: None,
        right: true,
    });
    items
}

/// The rows of each part at a card width (borders included in the width).
fn parts(e: &E, width: u16, code_rows: u16) -> Vec<(Part, u16)> {
    let inner = width.saturating_sub(4);
    let mut out = Vec::new();
    // The name, and the choice at the right: one row when both fit.
    let name = width_of(&card_name(e));
    let header = if name + 2 + e.mock.holds.width() <= inner {
        1
    } else {
        2
    };
    out.push((Part::Header, header));
    if !editable(e) {
        out.push((Part::Own, own_rows(e, inner)));
    }
    if e.mock.load_error.is_some() {
        out.push((Part::Error, 1));
    }
    out.push((Part::Code, code_rows));
    // The footer's height does not depend on focus or colours.
    let items = footer_items(e, &Theme::dark(), Focus::Flows);
    out.push((Part::Footer, flow(&items, inner, 2).1));
    out
}

/// The note wraps beside the button when there is room for both, else above it.
fn own_rows(e: &E, inner: u16) -> u16 {
    let button = e.mock.copy_in.width();
    if inner >= 30 + 2 + button {
        wrap(OWN_NOTE, (inner - 2 - button) as usize).len().max(1) as u16
    } else {
        wrap(OWN_NOTE, inner as usize).len() as u16 + 1
    }
}

fn card_name(e: &E) -> String {
    let path = match e.draft.as_ref().map(|d| &d.target) {
        Some(MockTarget::File { path, .. }) => path.as_str(),
        _ => "",
    };
    let name = base_name(path);
    if name.is_empty() {
        "new file".into()
    } else {
        name
    }
}

/// The rows the card takes, its borders included.
pub fn height(e: &E, width: u16, code_rows: u16) -> u16 {
    2 + parts(e, width, code_rows)
        .iter()
        .map(|(_, h)| h)
        .sum::<u16>()
}

/// The rows of a control within the card.
pub fn rows_of(e: &E, s: MockStop, width: u16, code_rows: u16) -> Option<(u16, u16)> {
    let part = match s {
        MockStop::Holds => Part::Header,
        MockStop::CopyIn => Part::Own,
        MockStop::Code => Part::Code,
        MockStop::Format => Part::Footer,
        _ => return None,
    };
    let mut y = 1;
    for (p, h) in parts(e, width, code_rows) {
        if p == part {
            return Some((y, y + h));
        }
        y += h;
    }
    None
}

/// Draws the card from panel row `top`; `skip` rows of the panel are scrolled away above
/// `at`, whose top is panel row `skip`.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    f: &mut Frame,
    at: Rect,
    skip: u16,
    top: u16,
    code_rows: u16,
    e: &mut E,
    env: &mut Env,
    theme: &Theme,
) {
    let focus = *env.focus;
    let width = at.width;
    let total = height(e, width, code_rows);
    // The card's rows that are in view, on the screen.
    let first = top.max(skip);
    let last = (top + total).min(skip + at.height);
    if first >= last {
        return;
    }
    let screen_y = |y: u16| at.y + (y - skip);
    let mut borders = Borders::LEFT | Borders::RIGHT;
    if first == top {
        borders |= Borders::TOP;
    }
    if last == top + total {
        borders |= Borders::BOTTOM;
    }
    let block = Block::new()
        .borders(borders)
        .border_type(BorderType::Rounded)
        .border_style(theme.border())
        .style(theme.panel_style());
    f.render_widget(block, Rect::new(at.x, screen_y(first), width, last - first));
    let inner_w = width.saturating_sub(4);
    let in_view = |y: u16, h: u16| y >= skip && y + h <= skip + at.height;
    let mut y = top + 1;
    for (part, h) in parts(e, width, code_rows) {
        let x = at.x + 2;
        match part {
            Part::Header => {
                let name = card_name(e);
                let holds_w = e.mock.holds.width();
                if in_view(y, 1) {
                    let room = if h == 1 {
                        inner_w.saturating_sub(holds_w + 2)
                    } else {
                        inner_w
                    };
                    f.render_widget(
                        Paragraph::new(Span::styled(truncate(&name, room as usize), theme.text())),
                        Rect::new(x, screen_y(y), room, 1),
                    );
                }
                let holds_y = y + h - 1;
                if in_view(holds_y, 1) {
                    let w = holds_w.min(inner_w);
                    let rect = Rect::new(x + inner_w - w, screen_y(holds_y), w, 1);
                    e.mock.holds.focused =
                        focus == Focus::Screen(ScreenPart::Rule(stop(MockStop::Holds)));
                    e.mock.holds.draw(f, rect, theme);
                    env.frame
                        .hit
                        .push(rect, Target::Rule(RuleHit::Stop(stop(MockStop::Holds))));
                }
            }
            Part::Own => {
                let button_w = e.mock.copy_in.width();
                let beside = inner_w >= 30 + 2 + button_w;
                let note_w = if beside {
                    inner_w - 2 - button_w
                } else {
                    inner_w
                };
                for (i, line) in wrap(OWN_NOTE, note_w as usize).into_iter().enumerate() {
                    let row = y + i as u16;
                    if in_view(row, 1) {
                        f.render_widget(
                            Paragraph::new(Span::styled(line, theme.muted_text())),
                            Rect::new(x, screen_y(row), note_w, 1),
                        );
                    }
                }
                let (bx, by) = if beside {
                    (x + inner_w - button_w, y)
                } else {
                    (x, y + h - 1)
                };
                if in_view(by, 1) {
                    let rect = Rect::new(bx, screen_y(by), button_w.min(inner_w), 1);
                    e.mock.copy_in.focused =
                        focus == Focus::Screen(ScreenPart::Rule(stop(MockStop::CopyIn)));
                    e.mock.copy_in.draw(f, rect, theme);
                    env.frame
                        .hit
                        .push(rect, Target::Rule(RuleHit::Stop(stop(MockStop::CopyIn))));
                }
            }
            Part::Error => {
                if let (true, Some(error)) = (in_view(y, 1), &e.mock.load_error) {
                    f.render_widget(
                        Paragraph::new(Span::styled(
                            truncate(
                                &format!("Could not read the file: {error}"),
                                inner_w as usize,
                            ),
                            theme.err_text(),
                        )),
                        Rect::new(x, screen_y(y), inner_w, 1),
                    );
                }
            }
            Part::Code => {
                // The editor may show in part: the rows of it in view.
                let from = y.max(skip);
                let to = (y + h).min(skip + at.height);
                if to > from && to - from >= 3 {
                    let rect =
                        Rect::new(at.x + 1, screen_y(from), width.saturating_sub(2), to - from);
                    e.mock.editor.focused =
                        focus == Focus::Screen(ScreenPart::Rule(stop(MockStop::Code)));
                    paint(e, theme);
                    e.mock.editor.draw(f, rect, theme);
                    env.frame
                        .hit
                        .push(rect, Target::Rule(RuleHit::Stop(stop(MockStop::Code))));
                }
            }
            Part::Footer => {
                let items = footer_items(e, theme, focus);
                let (placed, _) = flow(&items, inner_w, 2);
                for (i, row, col) in placed {
                    let item = &items[i];
                    let row = y + row;
                    if !in_view(row, 1) {
                        continue;
                    }
                    let room = inner_w.saturating_sub(col);
                    let text = truncate(&item.text, room as usize);
                    let w = width_of(&text);
                    let rect = Rect::new(x + col, screen_y(row), w, 1);
                    f.render_widget(
                        Paragraph::new(Line::from(Span::styled(text, item.style))),
                        rect,
                    );
                    if let Some(s) = item.stop {
                        e.mock.format_hit.set(rect);
                        env.frame
                            .hit
                            .push(rect, Target::Rule(RuleHit::Stop(stop(s))));
                    }
                }
            }
        }
        y += h;
    }
}
