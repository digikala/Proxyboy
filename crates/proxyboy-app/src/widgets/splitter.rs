//! `Splitter` of `src/components/Splitter.tsx`: two panes with a draggable divider; the
//! fixed pane's size is remembered per `storage_key` (`split.<key>` in ui-prefs.json).
//!
//! The owner view keeps an `Entity<SplitterState>` (the size, as React kept it in
//! component state) and renders `splitter(&state).first(..).second(..)` each time. A
//! pane given as `None` is put away and the other has the whole room; the other keeps
//! its place among the children, so its element state (scroll position) is kept.
//!
//! In a window too small for the remembered size the fixed pane gives way, so the other
//! keeps `min_other` (the TSX's `maxWidth: calc(100% - minOther)`): the fixed pane may
//! shrink and the other has `min_other` less the 1px divider as its minimum, which
//! lands on the same widths. The size itself stays the user's.

use gpui::{
    deferred, div, prelude::*, px, AnyElement, App, Bounds, Context, DragMoveEvent, EntityId,
    FocusHandle, KeyDownEvent, MouseButton, Orientation, Pixels, Point, Render, Role, SharedString,
    Window,
};
use gpui_component::ElementExt as _;

use crate::prefs::{read_stored, write_stored};
use crate::theme::ActiveTokens as _;
use crate::widgets::reveal::reveal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Panes side by side.
    Row,
    /// Panes stacked.
    Column,
}

/// Which pane has the fixed size; the other fills the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    First,
    Second,
}

#[derive(Clone, Debug)]
pub struct SplitterOptions {
    pub direction: Direction,
    pub fixed: Fixed,
    pub initial: f32,
    pub min: f32,
    pub max: f32,
    /// Room always left for the other pane, in a window too small for the remembered
    /// size.
    pub min_other: f32,
    pub storage_key: SharedString,
}

impl SplitterOptions {
    /// With the TSX's defaults: `min` 120, `max` 2000, `minOther` 80.
    pub fn new(
        direction: Direction,
        fixed: Fixed,
        initial: f32,
        storage_key: impl Into<SharedString>,
    ) -> Self {
        Self {
            direction,
            fixed,
            initial,
            min: 120.,
            max: 2000.,
            min_other: 80.,
            storage_key: storage_key.into(),
        }
    }

    pub fn min(mut self, min: f32) -> Self {
        self.min = min;
        self
    }

    pub fn max(mut self, max: f32) -> Self {
        self.max = max;
        self
    }

    pub fn min_other(mut self, min_other: f32) -> Self {
        self.min_other = min_other;
        self
    }

    fn pref_name(&self) -> String {
        format!("split.{}", self.storage_key)
    }

    /// Always leave room for the flexible pane.
    fn clamp(&self, value: f32, total: f32) -> f32 {
        self.min
            .max(value.min(self.max).min(total - self.min_other))
    }
}

/// `Number(readStored(..))`, kept when it is above zero.
fn parse_stored(stored: Option<&str>) -> Option<f32> {
    let value: f64 = stored?.trim().parse().ok()?;
    (value.is_finite() && value > 0.).then_some(value as f32)
}

pub struct SplitterState {
    options: SplitterOptions,
    size: f32,
    /// The container's bounds at the last paint, for the arrow keys.
    bounds: Bounds<Pixels>,
    dragging: bool,
    hovered: bool,
    focus: FocusHandle,
}

impl SplitterState {
    pub fn new(options: SplitterOptions, cx: &mut Context<Self>) -> Self {
        // Without the `Prefs` global (the gallery, tests) a size lives for the run only.
        let stored = parse_stored(read_stored(cx, &options.pref_name()).as_deref());
        Self {
            size: stored.unwrap_or(options.initial),
            options,
            bounds: Bounds::default(),
            dragging: false,
            hovered: false,
            // `tabIndex={0}`
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    /// The fixed pane's size as the user left it.
    pub fn size(&self) -> f32 {
        self.size
    }

    fn row(&self) -> bool {
        self.options.direction == Direction::Row
    }

    fn total(&self, bounds: &Bounds<Pixels>) -> f32 {
        let size = if self.row() {
            bounds.size.width
        } else {
            bounds.size.height
        };
        f32::from(size)
    }

    fn drag_to(&mut self, position: Point<Pixels>, bounds: Bounds<Pixels>) {
        let total = self.total(&bounds);
        let offset = f32::from(if self.row() {
            position.x - bounds.origin.x
        } else {
            position.y - bounds.origin.y
        });
        let raw = match self.options.fixed {
            Fixed::First => offset,
            Fixed::Second => total - offset,
        };
        self.size = self.options.clamp(raw, total);
    }

    /// The same move without a pointer: arrows nudge the divider, Shift+arrow takes a
    /// larger step.
    fn nudge(&mut self, forward: bool, large: bool) {
        let total = self.total(&self.bounds);
        let delta = if forward { 1. } else { -1. } * if large { 40. } else { 10. };
        let next = match self.options.fixed {
            Fixed::First => self.size + delta,
            Fixed::Second => self.size - delta,
        };
        self.size = self.options.clamp(next, total);
    }

    fn save(&self, cx: &mut App) {
        write_stored(
            cx,
            &self.options.pref_name(),
            &self.size.round().to_string(),
        );
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            self.save(cx);
            cx.notify();
        }
    }
}

/// What is dragged: the divider of one splitter, so that nested splitters (the
/// inspector's inside the sources') each move only their own.
#[derive(Clone)]
struct SplitDrag(EntityId);

/// The drag shows nothing under the pointer; the divider itself moves.
struct NoGhost;

impl Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[derive(IntoElement)]
pub struct Splitter {
    state: gpui::Entity<SplitterState>,
    first: Option<AnyElement>,
    second: Option<AnyElement>,
}

pub fn splitter(state: &gpui::Entity<SplitterState>) -> Splitter {
    Splitter {
        state: state.clone(),
        first: None,
        second: None,
    }
}

impl Splitter {
    pub fn first(mut self, pane: Option<impl IntoElement>) -> Self {
        self.first = pane.map(IntoElement::into_any_element);
        self
    }

    pub fn second(mut self, pane: Option<impl IntoElement>) -> Self {
        self.second = pane.map(IntoElement::into_any_element);
        self
    }
}

impl RenderOnce for Splitter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let state = self.state.clone();
        let id = state.entity_id();
        let s = state.read(cx);
        let options = s.options.clone();
        let row = s.row();
        let size = px(s.size);
        // `hover:bg-wire focus-visible:bg-wire`
        let lit = s.hovered || (s.focus.is_focused(window) && window.last_input_was_keyboard());
        let dragging = s.dragging;
        let options_min = options.min;
        let options_max = options.max;
        let focus = s.focus.clone();
        let both = self.first.is_some() && self.second.is_some();
        let other_min = px((options.min_other - 1.).max(0.));

        // `min-h-0 min-w-0`, and `shrink-0` with the size for the fixed pane.
        let pane = |which: Fixed, content: AnyElement| {
            let fixed = both && options.fixed == which;
            div()
                .flex()
                .min_w_0()
                .min_h_0()
                .map(|this| {
                    if fixed {
                        if row {
                            this.w(size).flex_shrink(1.)
                        } else {
                            this.h(size).flex_shrink(1.)
                        }
                    } else if both {
                        let this = this.flex_1();
                        if row {
                            this.min_w(other_min)
                        } else {
                            this.min_h(other_min)
                        }
                    } else {
                        this.flex_1()
                    }
                })
                .child(content)
        };

        let separator = both.then(|| {
            let drag_state = state.clone();
            // `relative z-10 shrink-0 bg-line hover:bg-wire focus-visible:bg-wire`, 1px,
            // with a 9px hit area around it that is drawn later, above both panes. The
            // focus is the line's, between the panes, so Tab reaches it in the order of
            // the page.
            reveal(
                &focus,
                div()
                    .id(("splitter-separator", id.as_u64()))
                    .relative()
                    .flex_none()
                    .bg(if lit { t.wire } else { t.line })
                    .track_focus(&focus)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_key_down(window.listener_for(
                        &state,
                        move |s, event: &KeyDownEvent, _, cx| {
                            let key = event.keystroke.key.as_str();
                            let (forward, backward) = if row {
                                (key == "right", key == "left")
                            } else {
                                (key == "down", key == "up")
                            };
                            if !forward && !backward {
                                return;
                            }
                            cx.stop_propagation();
                            s.nudge(forward, event.keystroke.modifiers.shift);
                            s.save(cx);
                            cx.notify();
                        },
                    ))
                    .map(|this| {
                        if row {
                            this.w(px(1.)).h_full()
                        } else {
                            this.h(px(1.)).w_full()
                        }
                    })
                    .child(deferred(
                        div()
                            .id(("splitter-divider", id.as_u64()))
                            .role(Role::Splitter)
                            .aria_label(if row {
                                "Resize the side-by-side panes"
                            } else {
                                "Resize the stacked panes"
                            })
                            .aria_orientation(if row {
                                Orientation::Vertical
                            } else {
                                Orientation::Horizontal
                            })
                            .aria_min_numeric_value(options_min as f64)
                            .aria_max_numeric_value(options_max as f64)
                            .aria_numeric_value(f32::from(size).round() as f64)
                            .absolute()
                            .map(|this| {
                                if row {
                                    this.top_0()
                                        .bottom_0()
                                        .left(px(-4.))
                                        .w(px(9.))
                                        .cursor_col_resize()
                                } else {
                                    this.left_0()
                                        .right_0()
                                        .top(px(-4.))
                                        .h(px(9.))
                                        .cursor_row_resize()
                                }
                            })
                            // A press does not focus it, as the TSX's preventDefault.
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_hover(window.listener_for(&state, |s, hovered: &bool, _, cx| {
                                s.hovered = *hovered;
                                cx.notify();
                            }))
                            .on_drag(SplitDrag(id), move |_, _, _, cx| {
                                drag_state.update(cx, |s, cx| {
                                    s.dragging = true;
                                    cx.notify();
                                });
                                cx.new(|_| NoGhost)
                            }),
                    )),
            )
        });

        div()
            .id(("splitter", id.as_u64()))
            .flex()
            .map(|this| {
                if row {
                    this.flex_row()
                } else {
                    this.flex_col()
                }
            })
            .size_full()
            .min_w_0()
            .min_h_0()
            // The TSX sets the body's cursor for the whole drag.
            .when(dragging, |this| {
                if row {
                    this.cursor_col_resize()
                } else {
                    this.cursor_row_resize()
                }
            })
            .on_drag_move(window.listener_for(
                &state,
                move |s, event: &DragMoveEvent<SplitDrag>, _, cx| {
                    if event.drag(cx).0 != id {
                        return;
                    }
                    s.drag_to(event.event.position, event.bounds);
                    cx.notify();
                },
            ))
            .on_mouse_up(
                MouseButton::Left,
                window.listener_for(&state, |s, _, _, cx| s.end_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                window.listener_for(&state, |s, _, _, cx| s.end_drag(cx)),
            )
            .on_prepaint({
                let state = state.clone();
                move |bounds, _, cx| state.update(cx, |s, _| s.bounds = bounds)
            })
            .children(self.first.map(|content| pane(Fixed::First, content)))
            .children(separator)
            .children(self.second.map(|content| pane(Fixed::Second, content)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> SplitterOptions {
        // App.tsx: the sources column.
        SplitterOptions::new(Direction::Row, Fixed::First, 228., "sources")
            .min(160.)
            .max(420.)
            .min_other(640.)
    }

    #[test]
    fn a_size_is_kept_between_min_max_and_the_room_of_the_other_pane() {
        let o = sources();
        assert_eq!(o.clamp(300., 1440.), 300.);
        assert_eq!(o.clamp(100., 1440.), 160.);
        assert_eq!(o.clamp(900., 1440.), 420.);
        // 900 wide: the other pane keeps 640, so 260 at most.
        assert_eq!(o.clamp(300., 900.), 260.);
        // Too small for both: min wins, as Math.max(min, ...) does.
        assert_eq!(o.clamp(300., 700.), 160.);
    }

    #[test]
    fn stored_sizes_read_as_number_does() {
        assert_eq!(parse_stored(Some("300")), Some(300.));
        assert_eq!(parse_stored(Some(" 312.5 ")), Some(312.5));
        assert_eq!(parse_stored(Some("0")), None);
        assert_eq!(parse_stored(Some("-5")), None);
        assert_eq!(parse_stored(Some("abc")), None);
        assert_eq!(parse_stored(Some("")), None);
        assert_eq!(parse_stored(None), None);
    }

    #[test]
    fn the_name_in_ui_prefs() {
        assert_eq!(sources().pref_name(), "split.sources");
    }
}
