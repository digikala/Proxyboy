//! `ContextMenu` of `src/components/ContextMenu.tsx`: a menu at the pointer, kept inside
//! the window, closed by a press outside it, Escape, the window losing focus or being
//! resized, or choosing an item (which closes it first, then does what it says).
//!
//! Hand-rendered rather than gpui-component's `PopupMenu`: that one's rows, separators
//! and surface are its own (rem-sized rows, a 2px separator, a ring for a border), while
//! these are ContextMenu.tsx's, and the TSX menu has nothing `PopupMenu` would add (no
//! submenus, no arrow keys).
//!
//! The menu does not take the keyboard focus: what had it keeps it, so the table's keys
//! still reach the table, and Escape is caught for the whole window while the menu is
//! open, as the TSX listens on `window`.
//!
//! The owner keeps `Option<Entity<ContextMenu>>`, opens one with `ContextMenu::open` on a
//! right-click, renders it as a child, and clears it on its `DismissEvent` (if it is
//! still the one it holds: a right-click elsewhere opens the next menu before the old
//! one reports that it closed).

// Nothing opens a menu until the flow table, sources and top bar do (WP7 on).
#![allow(dead_code)]

use std::rc::Rc;

use gpui::{
    anchored, deferred, div, prelude::*, px, App, Context, DismissEvent, Entity, EventEmitter,
    Pixels, Point, Role, SharedString, Subscription, Toggled, WeakEntity, Window,
};

use crate::theme::ActiveTokens as _;
use crate::widgets::{drop_shadow, icon, kbd::kbd};

/// The menu's `z-50`: above dialogs (gpui-base draws them at 10 and up), below the
/// toast (`widgets::toast`).
const PRIORITY: usize = 50;

pub type OnSelect = Rc<dyn Fn(&mut Window, &mut App)>;

pub enum MenuItem {
    Item(MenuEntry),
    Separator,
}

pub struct MenuEntry {
    label: SharedString,
    on_select: OnSelect,
    disabled: bool,
    danger: bool,
    checked: Option<bool>,
    toggle: bool,
    hint: Option<SharedString>,
}

impl MenuEntry {
    pub fn new(
        label: impl Into<SharedString>,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            on_select: Rc::new(on_select),
            disabled: false,
            danger: false,
            checked: None,
            toggle: false,
            hint: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Set on the choices of a group where one is in effect; the chosen one gets a tick.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// With `checked`: the item is switched on and off by itself instead of being one
    /// of a group (`menuitemcheckbox` rather than `menuitemradio`; drawn the same).
    pub fn toggle(mut self) -> Self {
        self.toggle = true;
        self
    }

    /// The key that does the same, shown at the right ("⌘C").
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl From<MenuEntry> for MenuItem {
    fn from(entry: MenuEntry) -> Self {
        MenuItem::Item(entry)
    }
}

pub struct ContextMenu {
    position: Point<Pixels>,
    items: Vec<MenuItem>,
    closed: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for ContextMenu {}

impl ContextMenu {
    /// Opens a menu at `position` (window coordinates, as a mouse event gives them).
    pub fn open(
        position: Point<Pixels>,
        items: Vec<MenuItem>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<ContextMenu> {
        let target = window.window_handle();
        cx.new(|cx| {
            let menu: WeakEntity<ContextMenu> = cx.entity().downgrade();
            let _subscriptions = vec![
                // Escape closes the menu before the window's Esc chain sees it
                // (ARCHITECTURE.md §6, step 1), wherever the focus is.
                cx.intercept_keystrokes(move |event, window, cx| {
                    if event.keystroke.key != "escape" || window.window_handle() != target {
                        return;
                    }
                    let Some(menu) = menu.upgrade() else {
                        return;
                    };
                    if menu.read(cx).closed {
                        return;
                    }
                    menu.update(cx, |menu, cx| menu.dismiss(window, cx));
                    cx.stop_propagation();
                }),
                cx.observe_window_activation(window, |this: &mut Self, window, cx| {
                    if !window.is_window_active() {
                        this.dismiss(window, cx);
                    }
                }),
                cx.observe_window_bounds(window, |this: &mut Self, window, cx| {
                    this.dismiss(window, cx);
                }),
            ];
            ContextMenu {
                position,
                items,
                closed: false,
                _subscriptions,
            }
        })
    }

    /// Shows other items in the open menu, as a menu the TSX renders from the store
    /// follows it (the networks of the top bar's `+1` after a status refresh).
    pub fn set_items(&mut self, items: Vec<MenuItem>, cx: &mut Context<Self>) {
        self.items = items;
        cx.notify();
    }

    fn dismiss(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        cx.emit(DismissEvent);
        cx.notify();
    }
}

impl Render for ContextMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        if self.closed {
            return div().into_any_element();
        }
        // A menu with choices keeps a column for the tick, so its labels line up.
        let has_choices = self
            .items
            .iter()
            .any(|item| matches!(item, MenuItem::Item(entry) if entry.checked.is_some()));

        let rows = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| match item {
                // `mx-1.5 my-1 h-px bg-line`
                MenuItem::Separator => div()
                    .mx(px(6.))
                    .my(px(4.))
                    .h(px(1.))
                    .bg(t.line)
                    .into_any_element(),
                MenuItem::Item(entry) => {
                    let enabled = !entry.disabled;
                    let color = if entry.danger { t.err } else { t.fg };
                    let on_select = entry.on_select.clone();
                    // `flex h-[26px] w-full items-center gap-1.5 rounded-[5px] px-2.5
                    // text-left whitespace-nowrap hover:bg-select disabled:opacity-40`,
                    // `text-err` when it is dangerous.
                    // `menuitem`, or `menuitemradio` / `menuitemcheckbox` (`toggle`) with
                    // `aria-checked` for a choice.
                    let role = match (entry.checked, entry.toggle) {
                        (None, _) => Role::MenuItem,
                        (Some(_), false) => Role::MenuItemRadio,
                        (Some(_), true) => Role::MenuItemCheckBox,
                    };
                    div()
                        .id(index)
                        .role(role)
                        .aria_label(entry.label.clone())
                        .when_some(entry.checked, |this, checked| {
                            this.aria_toggled(if checked {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                        })
                        .flex()
                        .h(px(26.))
                        .w_full()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(5.))
                        .px(px(10.))
                        .whitespace_nowrap()
                        .text_color(color)
                        .when(!enabled, |this| this.opacity(0.4))
                        .when(enabled, |this| {
                            this.hover(|s| s.bg(t.select)).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.dismiss(window, cx);
                                    on_select(window, cx);
                                },
                            ))
                        })
                        .when(has_choices, |this| {
                            // `flex w-3.5 shrink-0 justify-center`, `<Check size={13} />`
                            this.child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .w(px(14.))
                                    .justify_center()
                                    .when(entry.checked == Some(true), |this| {
                                        this.child(icon("check", px(13.), color))
                                    }),
                            )
                        })
                        .child(div().flex_1().child(entry.label.clone()))
                        .when_some(entry.hint.as_deref(), |this, hint| {
                            // `<Kbd bare className="pl-4">`
                            this.child(kbd(hint).bare().pl(px(16.)))
                        })
                        .into_any_element()
                }
            });

        // `fixed z-50 min-w-[190px] rounded-lg border border-strong bg-menu p-1
        // text-[12px] shadow-drop`, kept 4px inside the window.
        deferred(
            anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(4.))
                .child(
                    div()
                        .id("context-menu")
                        .role(Role::Menu)
                        .on_mouse_down_out(
                            cx.listener(|this, _, window, cx| this.dismiss(window, cx)),
                        )
                        .occlude()
                        .flex()
                        .flex_col()
                        .min_w(px(190.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.strong)
                        .bg(t.menu)
                        .p(px(4.))
                        .text_size(px(12.))
                        .shadow(drop_shadow(&t))
                        .children(rows),
                ),
        )
        .with_priority(PRIORITY)
        .into_any_element()
    }
}
