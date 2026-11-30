//! `StatusBar` of `crates/reroute-app/src/views/status_bar.rs` (StatusBar.tsx): the bar
//! under every view. What the view holds on the left (capture's counts), the `follow`
//! toggle where flows are listed, "system proxy on" while the system sends its traffic
//! here, on the right the view's keys, each a button that does the same, and at the far
//! right `UpdateNotice`, "Update to x.y.z", while a newer version is known. While a
//! control whose app tooltip says more than its label has the focus, that tooltip takes
//! the counts' place (`focus_hint`), the keys giving way to it: there is no hover to
//! show it on.
//!
//! The keys come from `actions::BINDINGS` through `actions::view_hints`. Short of room
//! the keys go from the right before the counts get shorter than `COUNTS_MIN`; the
//! counts are then clipped, as the app's `truncate` does. The update notice's ping ring
//! is an animation; a terminal shows the dot alone.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::Frame;

use super::{focused, place, row_width, Piece};
use crate::actions::{binding, view_hints, Action};
use crate::model::frame::Target;
use crate::model::ui::View;
use crate::model::{Focus, Model, StatusStop};
use crate::theme::Theme;
use crate::widgets::kbd::kbd;
use crate::widgets::{truncate, width};

/// `gap-4` between the parts, `gap-3.5` between the keys.
const GAP: u16 = 2;
/// The counts keep this much before the keys give way.
const COUNTS_MIN: usize = 24;

/// A key of the bar: what it runs, the key as written and what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub action: Action,
    pub keys: String,
    pub does: String,
}

fn plural(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// Capture's counts (`Frame::capture`): the selection, the flows the filters leave, the
/// trace lines.
pub fn capture_counts(model: &Model) -> String {
    let total = model.flows.order.len();
    let shown = model.visible.ids().len();
    let lines = model.flows.trace_lines.len();
    let selected = model.ui.selected().len();
    format!(
        "{}{} · {} · kept in memory until you quit",
        if selected > 1 {
            format!("{selected} selected · ")
        } else {
            String::new()
        },
        if shown == total {
            plural(total, "flow")
        } else {
            format!("{shown} of {}", plural(total, "flow"))
        },
        plural(lines, "trace line"),
    )
}

/// The view's keys as the bar shows them. Space says pause or resume, and only once the
/// proxy's state is known.
pub fn hints(model: &Model) -> Vec<Hint> {
    let capturing = model
        .app
        .status
        .as_ref()
        .map(|status| status.engine.capturing);
    // The script editor's completion list takes Tab, Enter, Esc, Ctrl+N and Ctrl+P while
    // it is open: its own hint stands in the counts' place and the view's keys give way.
    if crate::screens::script::completion_open(model) {
        return Vec::new();
    }
    // The Store panel's keys while it has the focus (Scripting, 0.1.1).
    crate::screens::script::store::hints(model)
        .unwrap_or_else(|| view_hints(model.ui.view))
        .iter()
        .filter_map(|action| {
            let b = binding(*action);
            let does = match action {
                Action::TogglePause => match capturing? {
                    true => "pause",
                    false => "resume",
                },
                Action::Back => crate::screens::script::store::back_does(model).unwrap_or(b.does),
                _ => b.does,
            };
            Some(Hint {
                action: *action,
                keys: kbd(b.hint),
                does: does.to_string(),
            })
        })
        .collect()
}

/// What the app's tooltip says about the control that has the focus, where it says more
/// than its label: a terminal has no hover, so the bar shows it in place of the view's
/// counts while that control has the focus. Each place answers for its own stops; a
/// screen adds itself here with a `hint(&Model) -> Option<String>` of its own.
pub fn focus_hint(model: &Model) -> Option<String> {
    match model.focus {
        Focus::TopBar(_) => super::top_bar::hint(model),
        Focus::FlowHeader(_) | Focus::FlowEdge(_) => {
            super::flow_table::hint(model).map(str::to_string)
        }
        Focus::Screen(_) => match model.ui.view {
            View::Connect => crate::screens::connect::hint(model),
            View::Rule(_) => crate::screens::rules::hint(model),
            View::Diff => crate::screens::diff::hint(model),
            View::Capture | View::Trace => None,
        },
        _ => None,
    }
}

/// The version the update notice offers, while a newer one is known.
pub fn update_available(model: &Model) -> Option<String> {
    let check = model.update.check.as_ref()?;
    check
        .update_available
        .then(|| check.latest_version.clone().unwrap_or_default())
}

/// Whether the view lists what arrives, and so has the follow toggle.
fn has_follow(view: View) -> bool {
    matches!(view, View::Capture | View::Trace)
}

/// The bar laid out at `width`, in drawing (and Tab) order.
pub fn layout(model: &Model, width_: u16, theme: &Theme) -> Vec<Piece<StatusStop>> {
    let has = |stop| model.focus == Focus::StatusBar(stop);
    let style = |stop, base: Style| {
        if has(stop) {
            focused(base, theme)
        } else {
            base
        }
    };
    let hint = focus_hint(model);
    let counts = match model.ui.view {
        _ if hint.is_some() => hint.clone().unwrap_or_default(),
        View::Capture => capture_counts(model),
        View::Diff => crate::screens::diff::status(model),
        View::Connect => crate::screens::connect::status(model),
        View::Trace => crate::screens::trace::status(model),
        View::Rule(_) => crate::screens::rules::status(model),
    };

    let mut middle: Vec<Piece<StatusStop>> = Vec::new();
    if has_follow(model.ui.view) {
        let base = if model.ui.follow {
            theme.text().add_modifier(Modifier::BOLD)
        } else {
            theme.dim_text()
        };
        middle.push(Piece::text(
            "follow",
            style(StatusStop::Follow, base),
            Some(StatusStop::Follow),
        ));
    }
    let system_proxy = model
        .app
        .status
        .as_ref()
        .is_some_and(|status| status.system_proxy_enabled);
    if system_proxy {
        middle.push(Piece::text("system proxy on", theme.signal_text(), None));
    }

    let mut right: Vec<Piece<StatusStop>> = hints(model)
        .into_iter()
        .map(|hint| {
            let stop = StatusStop::Hint(hint.action);
            Piece::text(
                format!("{} {}", hint.keys, hint.does),
                style(stop, theme.dim_text()),
                Some(stop),
            )
        })
        .collect();
    let update = update_available(model).map(|latest| {
        let base = Style::new().fg(theme.wire).add_modifier(Modifier::BOLD);
        Piece::new(
            vec![
                Span::styled("● ", Style::new().fg(theme.wire)),
                Span::styled(
                    format!("Update to {latest}"),
                    style(StatusStop::Update, base),
                ),
            ],
            Some(StatusStop::Update),
        )
    });

    // `px-3.5`: a column each side.
    let room = width_.saturating_sub(2);
    // A tooltip is read whole: the keys give way to it, as they do to the counts' first
    // columns.
    let counts_min = if hint.is_some() {
        width(&counts) as u16
    } else {
        width(&counts).min(COUNTS_MIN) as u16
    };
    let fixed = |right: &[Piece<StatusStop>]| {
        let mut used = row_width(&middle, GAP) + row_width(right, GAP);
        let parts = middle.len() + usize::from(!right.is_empty()) + usize::from(update.is_some());
        used += update.as_ref().map_or(0, |u| u.width);
        used + GAP * parts as u16
    };
    while !right.is_empty() && fixed(&right) + counts_min > room {
        right.pop();
    }
    let counts_room = room.saturating_sub(fixed(&right)) as usize;
    let counts = truncate(&counts, counts_room);

    let mut pieces = Vec::new();
    let mut x = 1;
    if !counts.is_empty() {
        let style = if hint.is_some() {
            theme.muted_text()
        } else {
            theme.dim_text()
        };
        let piece = Piece::text(counts, style, None);
        x += piece.width;
        pieces.push(Piece { x: 1, ..piece });
    }
    if !middle.is_empty() {
        x = place(&mut middle, x + GAP, GAP);
        pieces.extend(middle);
    }
    let _ = x;
    let update_width = update.as_ref().map_or(0, |u| u.width + GAP);
    let right_x = (width_.saturating_sub(1))
        .saturating_sub(update_width)
        .saturating_sub(row_width(&right, GAP));
    place(&mut right, right_x, GAP);
    pieces.extend(right);
    if let Some(mut update) = update {
        update.x = width_.saturating_sub(1 + update.width);
        pieces.push(update);
    }
    pieces
}

/// The tab stops of the bar, in order.
pub fn stops(model: &Model) -> Vec<StatusStop> {
    let theme = Theme::dark();
    layout(model, model.size.0, &theme)
        .iter()
        .filter_map(|p| p.stop)
        .collect()
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    f.render_widget(Block::new().style(theme.panel_style()), area);
    for piece in layout(model, area.width, theme) {
        piece.draw(f, area);
        if let Some(stop) = piece.stop {
            model.frame.hit.push(piece.rect(area), Target::Status(stop));
        }
    }
}
