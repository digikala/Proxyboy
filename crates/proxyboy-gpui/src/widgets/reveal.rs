//! What a browser does when the keyboard moves the focus: the scroll container around
//! the focused element scrolls just far enough to show it (`scrollIntoView({ block:
//! 'nearest' })`). gpui gives no bounds for the focused element, so the focusable widgets
//! record their own as they are laid out, and a scroll container that opts in reads them.
//!
//! - A focusable element is wrapped once, where it is built: `reveal(&handle, element)`
//!   when its focus handle is known (a field's state, a view's handle), or
//!   `stop(element)` for a `div().id(..)` that is a plain tab stop (`tabIndex={0}`):
//!   it gets a focus handle kept under its id, and becomes a tab stop.
//! - A scroll container opts in by wrapping its scrolling `div` (the one that
//!   `track_scroll`s): `reveal_scope(id, &scroll, div)`.
//!
//! The container scrolls only when the focus has moved since its last frame and the last
//! input was the keyboard: a click focuses what is already in view, and a field the user
//! scrolled away from stays where it is while it keeps the focus.

use std::cell::RefCell;

use gpui::{
    point, px, AnyElement, App, Bounds, ElementId, FocusHandle, GlobalElementId,
    InspectorElementId, InteractiveElement, Interactivity, IntoElement, LayoutId, ParentElement,
    Pixels, ScrollHandle, StatefulInteractiveElement, StyleRefinement, Styled, WeakFocusHandle,
    Window,
};

/// The scroll offset (gpui's: 0 at the top, negative below) that shows `target` in
/// `viewport` with the least movement; its top first when it is taller than the viewport.
pub fn nearest(
    viewport: Bounds<Pixels>,
    offset: Pixels,
    max: Pixels,
    target: Bounds<Pixels>,
) -> Pixels {
    let above = viewport.top() - target.top();
    let below = target.bottom() - viewport.bottom();
    let y = if above > px(0.) || target.size.height > viewport.size.height {
        offset + above
    } else if below > px(0.) {
        offset - below
    } else {
        offset
    };
    y.clamp(-max.max(px(0.)), px(0.))
}

/// What a scope saw while its content was laid out: the focused element and its bounds.
type Found = Option<(FocusHandle, Bounds<Pixels>)>;

thread_local! {
    /// The scopes being laid out, innermost last. Layout is synchronous and on one
    /// thread, so a stack is all it takes.
    static SCOPES: RefCell<Vec<Found>> = const { RefCell::new(Vec::new()) };
    /// The focused element's bounds at the last layout, wherever it is (for tests).
    #[cfg(test)]
    static LAST: RefCell<Found> = const { RefCell::new(None) };
    /// The handles of the elements painted since `take_painted` (for tests).
    #[cfg(test)]
    static PAINTED: RefCell<Vec<FocusHandle>> = const { RefCell::new(Vec::new()) };
}

/// The focusable elements painted since the last call, in the order they were painted.
#[cfg(test)]
pub fn take_painted() -> Vec<FocusHandle> {
    PAINTED.take()
}

fn record(focus: &FocusHandle, bounds: Bounds<Pixels>) {
    SCOPES.with_borrow_mut(|scopes| {
        if let Some(top) = scopes.last_mut() {
            *top = Some((focus.clone(), bounds));
        }
    });
    #[cfg(test)]
    LAST.with_borrow_mut(|last| *last = Some((focus.clone(), bounds)));
}

/// The bounds of the focused element as it was last laid out, if it is one that records
/// them.
#[cfg(test)]
pub fn focused_bounds(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    let focused = window.focused(cx)?;
    LAST.with_borrow(|last| {
        last.as_ref()
            .filter(|(handle, _)| *handle == focused)
            .map(|(_, bounds)| *bounds)
    })
}

type Attach<E> = Box<dyn FnOnce(E, &mut Window, &mut App) -> (AnyElement, Option<FocusHandle>)>;

/// A focusable element that records its bounds while it has the focus.
pub struct Reveal<E: IntoElement + 'static> {
    element: E,
    attach: Attach<E>,
}

/// `element` shows what `focus` focuses.
pub fn reveal<E: IntoElement + 'static>(focus: &FocusHandle, element: E) -> Reveal<E> {
    let focus = focus.clone();
    Reveal {
        element,
        attach: Box::new(move |element, _, _| (element.into_any_element(), Some(focus))),
    }
}

/// A `div().id(..)` as a tab stop (`tabIndex={0}`), with a focus handle kept under its
/// id for as long as it is shown. In gpui a `tab_index` on the element is ignored once it
/// tracks a handle, so the handle itself is the tab stop.
pub fn stop<E: InteractiveElement + IntoElement + 'static>(element: E) -> Reveal<E> {
    stop_if(true, element)
}

/// `stop`, or nothing focusable while `on` is false (a disabled button).
pub fn stop_if<E: InteractiveElement + IntoElement + 'static>(on: bool, element: E) -> Reveal<E> {
    Reveal {
        element,
        attach: Box::new(move |mut element, window, cx| {
            if !on {
                return (element.into_any_element(), None);
            }
            let id = element
                .interactivity()
                .element_id
                .clone()
                .expect("a tab stop has an id");
            let focus = window
                .use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true))
                .read(cx)
                .clone();
            (element.track_focus(&focus).into_any_element(), Some(focus))
        }),
    }
}

impl<E: IntoElement + 'static> Reveal<E> {
    /// Changes the element inside, for what is not a style (an `aria-label`).
    pub fn inner(mut self, f: impl FnOnce(E) -> E) -> Self {
        self.element = f(self.element);
        self
    }
}

impl<E: IntoElement + Styled + 'static> Styled for Reveal<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl<E: IntoElement + ParentElement + 'static> ParentElement for Reveal<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element.extend(elements);
    }
}

impl<E: IntoElement + InteractiveElement + 'static> InteractiveElement for Reveal<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.element.interactivity()
    }
}

impl<E: IntoElement + StatefulInteractiveElement + 'static> StatefulInteractiveElement
    for Reveal<E>
{
}

impl<E: IntoElement + 'static> IntoElement for Reveal<E> {
    type Element = RevealElement;

    fn into_element(self) -> Self::Element {
        let Reveal { element, attach } = self;
        RevealElement {
            pending: Some(Box::new(move |window, cx| attach(element, window, cx))),
            child: None,
            focus: None,
        }
    }
}

type Pending = Box<dyn FnOnce(&mut Window, &mut App) -> (AnyElement, Option<FocusHandle>)>;

/// Lays out as its child does, and records the child's bounds while it has the focus.
pub struct RevealElement {
    pending: Option<Pending>,
    child: Option<AnyElement>,
    focus: Option<FocusHandle>,
}

impl gpui::Element for RevealElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let pending = self.pending.take().expect("laid out once");
        let (mut child, focus) = pending(window, cx);
        let layout = child.request_layout(window, cx);
        self.child = Some(child);
        self.focus = focus;
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(focus) = self.focus.as_ref().filter(|f| f.is_focused(window)) {
            record(focus, bounds);
        }
        if let Some(child) = &mut self.child {
            child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        #[cfg(test)]
        if let Some(focus) = &self.focus {
            PAINTED.with_borrow_mut(|painted| painted.push(focus.clone()));
        }
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}

/// A scroll container that brings the keyboard's focus into view. `element` is the
/// scrolling `div`, and `scroll` the handle it tracks.
pub fn reveal_scope(
    id: impl Into<ElementId>,
    scroll: &ScrollHandle,
    element: impl IntoElement,
) -> RevealScope {
    RevealScope {
        id: id.into(),
        scroll: scroll.clone(),
        child: element.into_any_element(),
    }
}

pub struct RevealScope {
    id: ElementId,
    scroll: ScrollHandle,
    child: AnyElement,
}

impl gpui::Element for RevealScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        SCOPES.with_borrow_mut(|scopes| scopes.push(None));
        self.child.prepaint(window, cx);
        let found = SCOPES.with_borrow_mut(|scopes| scopes.pop().flatten());
        let focused = window.focused(cx);
        let keyboard = window.last_input_was_keyboard();
        let scroll = self.scroll.clone();
        let Some(id) = id else { return };
        let shown = window.with_element_state::<Option<WeakFocusHandle>, _>(id, |last, window| {
            let moved = last.flatten().and_then(|last| last.upgrade()) != focused;
            let mut shown = None;
            if let Some((handle, target)) = found {
                let viewport = scroll.bounds();
                let mut target = target;
                if moved && keyboard {
                    let offset = scroll.offset();
                    let y = nearest(viewport, offset.y, scroll.max_offset().y, target);
                    if y != offset.y {
                        scroll.set_offset(point(offset.x, y));
                        // Laid out at the old offset this frame; the next one shows it.
                        window.request_animation_frame();
                        target.origin.y += y - offset.y;
                    }
                }
                // What a scope around this one has to show: the part of it in view.
                shown = Some((handle, target.intersect(&viewport)));
            }
            (shown, focused.as_ref().map(FocusHandle::downgrade))
        });
        if let Some((handle, bounds)) = shown {
            SCOPES.with_borrow_mut(|scopes| {
                if let Some(top) = scopes.last_mut() {
                    *top = Some((handle, bounds));
                }
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{size, Bounds};

    #[test]
    fn nearest_scrolls_only_as_far_as_it_takes() {
        let view = Bounds::new(point(px(0.), px(100.)), size(px(300.), px(400.)));
        let b = |y: f32, h: f32| Bounds::new(point(px(0.), px(y)), size(px(10.), px(h)));
        // In view: stays.
        assert_eq!(nearest(view, px(-50.), px(600.), b(200., 100.)), px(-50.));
        // Below: its bottom to the bottom.
        assert_eq!(nearest(view, px(0.), px(600.), b(550., 100.)), px(-150.));
        // Above: its top to the top.
        assert_eq!(nearest(view, px(-300.), px(600.), b(40., 100.)), px(-240.));
    }
}
