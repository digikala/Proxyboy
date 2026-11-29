//! The pieces of `src/components/ui.tsx`, one module per component, plus the window's
//! small shared parts: `Splitter.tsx` (splitter), the toast of `src/App.tsx` (toast), and
//! the `title=` tooltips of the web UI (tooltip). The context menu is a view
//! (`views::context_menu`).
//!
//! Sizes and colours are the Tailwind classes of the TSX, read from `cx.tokens()`; each
//! widget names the classes it stands for. gpui-component draws the switch, the text
//! field, the select and the dialog; everything else is a plain `div`, as ARCHITECTURE.md
//! §7 decides.
//!
//! `gallery` shows every widget in every state:
//! `cargo run -p proxyboy-gpui --example gallery`.

// Nothing in the app renders the widgets until the frame does (WP7 on).
#![allow(dead_code)]

pub mod button;
pub mod caption;
pub mod card;
pub mod checkbox;
pub mod dialog;
pub mod empty_state;
pub mod field;
pub mod filter_chip;
pub mod gallery;
pub mod icon_button;
pub mod kbd;
pub mod level_badge;
pub mod live_chip;
pub mod reveal;
pub mod rule_list;
pub mod segmented;
pub mod select;
pub mod splitter;
pub mod status_color;
pub mod switch;
pub mod tabs;
pub mod tag;
pub mod text_input;
pub mod toast;
pub mod tooltip;

use gpui::{point, px, svg, BoxShadow, Hsla, Pixels, Styled as _, Svg};

use crate::theme::Tokens;

/// `shadow-drop` of index.css: the drop under the command bar, menus, the dialog and the
/// toast (`0 24px 80px`), and in High contrast a 1px ring around them.
pub fn drop_shadow(t: &Tokens) -> Vec<BoxShadow> {
    let color = |hex: u32| Hsla::from(gpui::rgba(hex));
    let mut shadows = Vec::with_capacity(2);
    if let Some(ring) = t.shadow_drop.ring {
        shadows.push(BoxShadow {
            color: color(ring),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: false,
        });
    }
    shadows.push(BoxShadow {
        color: color(t.shadow_drop.color),
        offset: point(px(0.), px(24.)),
        blur_radius: px(80.),
        spread_radius: px(0.),
        inset: false,
    });
    shadows
}

/// index.css `:focus-visible`: a 2px wire outline drawn 1px inside the edge. gpui has
/// no outline, so it is an inset ring, which does not move the content.
pub fn focus_ring(t: &Tokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: t.wire,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(2.),
        inset: true,
    }]
}

/// A lucide icon (`lucide-react` in the web UI) at `size`, in `color`. An svg does not
/// take its colour from the text around it, so the colour is always given.
pub fn icon(name: &str, size: Pixels, color: Hsla) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(size)
        .flex_none()
        .text_color(color)
}
