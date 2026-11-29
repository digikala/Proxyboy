//! Every widget of this module in every state, in a window of its own, for the verifier
//! and the parity reviewer to look at side by side with the web UI. Nothing in the app
//! opens it; run it with
//!
//! ```sh
//! cargo run -p proxyboy-app --example gallery
//! ```
//!
//! (`examples/gallery.rs`, which compiles the theme, the logic and the widgets on their
//! own, so the gallery needs neither the engine nor the data folder.) The row of themes
//! at the top repaints everything, gpui-component's widgets included.
//!
//! For screenshots without a pointer: `PROXYBOY_GALLERY_THEME=<dark|light|dim|contrast|
//! paper|tide|system>` starts in that theme, `PROXYBOY_GALLERY_SCROLL=bottom` scrolled
//! to the end, and `PROXYBOY_GALLERY_SHOW=menu|dialog|toast` (comma-separated, in that order of opening:
//! `dialog,dialog,menu`) with that open.

use std::time::Duration;

use gpui::{
    div, prelude::*, px, size, AnyElement, App, Bounds, Context, DismissEvent, Entity,
    Focusable as _, FontWeight, MouseButton, MouseDownEvent, Pixels, Point, ScrollHandle,
    SharedString, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui_component::input::InputState;
use gpui_component::select::{SelectEvent, SelectState};
use proxyboy_core::TraceLevel;

use super::button::{button, ButtonSize, ButtonVariant};
use super::caption::caption;
use super::card::card;
use super::checkbox::checkbox;
use super::dialog::dialog;
use super::empty_state::empty_state;
use super::field::field;
use super::filter_chip::filter_chip;
use super::icon_button::icon_button;
use super::kbd::kbd;
use super::level_badge::level_badge;
use super::live_chip::{live_chip, Tone};
use super::rule_list::{rule_list, rule_row};
use super::segmented::{segmented, SegmentedOption};
use super::select::{select, select_state, Options, SelectOption};
use super::splitter::{splitter, Direction, Fixed, SplitterOptions, SplitterState};
use super::status_color::status_color;
use super::switch::switch;
use super::tabs::{tabs, TabsVariant};
use super::tag::{tag, TagSize};
use super::text_input::{input_state, text_input};
use super::toast::toast;
use super::tooltip::tooltip;
use crate::assets;
use crate::theme::{self, ActiveTokens as _, AppTheme, ThemeChoice, THEMES};
use crate::views::context_menu::{ContextMenu, MenuEntry, MenuItem};

/// Opens the gallery window. `gpui_component::init`, the fonts and a theme must be set.
pub fn open(cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(900.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Proxyboy widgets".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        if let Some(choice) = crate::theme::choice::parse_theme_choice(
            std::env::var("PROXYBOY_GALLERY_THEME").ok().as_deref(),
        ) {
            theme::apply(choice, cx);
        }
        let gallery = cx.new(|cx| Gallery::new(window, cx));
        let show = std::env::var("PROXYBOY_GALLERY_SHOW").unwrap_or_default();
        let bottom = std::env::var("PROXYBOY_GALLERY_SCROLL").is_ok_and(|v| v == "bottom");
        let view = gallery.clone();
        // After the window has settled: a window manager moving or resizing the new
        // window would close a menu at once, as a resize does.
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                cx.update(|window, cx| {
                    view.update(cx, |g, cx| {
                        if bottom {
                            g.scroll.scroll_to_bottom();
                        }
                        for what in show.split(',') {
                            match what {
                                "menu" => g.open_menu(gpui::point(px(640.), px(420.)), window, cx),
                                "dialog" => g.open_dialog(window, cx),
                                "toast" => g.show_toast(
                                    "Could not reach the proxy engine: connection refused",
                                    cx,
                                ),
                                _ => {}
                            }
                        }
                        cx.notify();
                    });
                })
                .ok();
            })
            .detach();
        cx.new(|cx| gpui_component::Root::new(gallery, window, cx))
    })
    .expect("could not open the gallery window");
    cx.activate(true);
}

pub struct Gallery {
    switches: [bool; 2],
    checks: [bool; 2],
    segment: &'static str,
    small_segment: &'static str,
    tab: &'static str,
    part: &'static str,
    filters: [bool; 2],
    rules_on: bool,
    rules: [bool; 3],
    selected_rule: usize,
    chosen: SharedString,
    input: Entity<InputState>,
    small_input: Entity<InputState>,
    field_input: Entity<InputState>,
    disabled_input: Entity<InputState>,
    select: Entity<SelectState<Options>>,
    small_select: Entity<SelectState<Options>>,
    disabled_select: Entity<SelectState<Options>>,
    outer: Entity<SplitterState>,
    inner: Entity<SplitterState>,
    menu: Option<Entity<ContextMenu>>,
    /// How many dialogs are open, stacked.
    dialogs: usize,
    scroll: ScrollHandle,
    toast: Option<SharedString>,
    toast_timer: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// The `<option>`s of FindRow.tsx's "Where to look" select.
fn fields() -> Options {
    vec![
        SelectOption::new("url", "URL"),
        SelectOption::new("host", "Host"),
        SelectOption::new("path", "Path"),
        SelectOption::new("headers", "Headers"),
        SelectOption::new("body", "Body"),
    ]
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| input_state("api.example.com", window, cx));
        let small_input = cx.new(|cx| input_state("Filter", window, cx));
        let field_input = cx.new(|cx| input_state("", window, cx));
        let disabled_input = cx.new(|cx| input_state("", window, cx).default_value("not editable"));
        let select = cx.new(|cx| select_state(fields(), "url", window, cx));
        let small_select = cx.new(|cx| select_state(fields(), "host", window, cx));
        let disabled_select = cx.new(|cx| select_state(fields(), "path", window, cx));
        let outer = cx.new(|cx| {
            SplitterState::new(
                SplitterOptions::new(Direction::Row, Fixed::First, 228., "gallery-sources")
                    .min(160.)
                    .max(420.)
                    .min_other(300.),
                cx,
            )
        });
        let inner = cx.new(|cx| {
            SplitterState::new(
                SplitterOptions::new(Direction::Column, Fixed::Second, 120., "gallery-inspector")
                    .min(60.)
                    .min_other(60.),
                cx,
            )
        });
        let on_select = |this: &mut Self,
                         _: &Entity<_>,
                         event: &SelectEvent<Options>,
                         _: &mut Window,
                         cx: &mut Context<Self>| {
            let SelectEvent::Confirm(value) = event;
            this.chosen = value.clone().unwrap_or_default();
            cx.notify();
        };
        let _subscriptions = vec![
            cx.subscribe_in(&select, window, on_select),
            cx.subscribe_in(&small_select, window, on_select),
        ];
        Self {
            switches: [true, false],
            checks: [true, false],
            segment: "right",
            small_segment: "all",
            tab: "summary",
            part: "headers",
            filters: [true, false],
            rules_on: true,
            rules: [true, true, false],
            selected_rule: 0,
            chosen: "url".into(),
            input,
            small_input,
            field_input,
            disabled_input,
            select,
            small_select,
            disabled_select,
            outer,
            inner,
            menu: None,
            dialogs: 0,
            scroll: ScrollHandle::new(),
            toast: None,
            toast_timer: None,
            _subscriptions,
        }
    }

    /// ui.ts `showToast`: one at a time, gone after 2600 ms.
    fn show_toast(&mut self, message: &str, cx: &mut Context<Self>) {
        self.toast = Some(message.to_string().into());
        self.toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2600))
                .await;
            this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn open_menu(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let say = move |text: &'static str| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, |g, cx| g.show_toast(text, cx)).ok();
            }
        };
        let items: Vec<MenuItem> = vec![
            MenuEntry::new("Copy URL", say("Copied the URL"))
                .hint("⌘C")
                .into(),
            MenuEntry::new("Copy as cURL", say("Copied as cURL")).into(),
            MenuItem::Separator,
            MenuEntry::new("Right", say("Inspector: right"))
                .checked(true)
                .into(),
            MenuEntry::new("Bottom", say("Inspector: bottom"))
                .checked(false)
                .into(),
            MenuEntry::new("Hidden", say("Inspector: hidden"))
                .checked(false)
                .disabled(true)
                .into(),
            MenuItem::Separator,
            MenuEntry::new("Remove", say("Removed"))
                .danger()
                .hint("⌫")
                .into(),
        ];
        let menu = ContextMenu::open(position, items, window, cx);
        cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, _, cx| {
            if this.menu.as_ref() == Some(menu) {
                this.menu = None;
                cx.notify();
            }
        })
        .detach();
        self.menu = Some(menu);
        cx.notify();
    }

    fn open_dialog(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.dialogs += 1;
        cx.notify();
    }

    /// The open dialogs, the newest on top: a long body that scrolls, a footer, and a
    /// place to right-click (the menu opens above the dialog) or open another.
    fn render_dialogs(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = cx.tokens().clone();
        (0..self.dialogs)
            .map(|layer| {
                let topmost = layer + 1 == self.dialogs;
                dialog(("gallery-dialog", layer), "Software update")
                    .width(if layer == 0 { 420. } else { 360. })
                    .layer(layer, topmost)
                    .on_close({
                        let view = cx.entity().downgrade();
                        move |_, cx| {
                            view.update(cx, |this, cx| {
                                this.dialogs = layer;
                                this.show_toast("Dialog closed", cx);
                            })
                            .ok();
                        }
                    })
                    .footer(
                        div()
                            .flex()
                            .w_full()
                            .gap(px(8.))
                            .justify_end()
                            .child(
                                button(("dialog-another", layer))
                                    .variant(ButtonVariant::Ghost)
                                    .child("Open another")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_dialog(window, cx)
                                    })),
                            )
                            .child(button(("dialog-close", layer)).child("Close").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.dialogs = layer;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .p(px(16.))
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child("Proxyboy 1.1.1 is the latest version.")
                            .child(
                                div()
                                    .id(("dialog-menu-area", layer))
                                    .p(px(10.))
                                    .border_1()
                                    .border_color(t.line)
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                            this.open_menu(event.position, window, cx)
                                        }),
                                    )
                                    .child("Right-click here: the menu opens above the dialog"),
                            )
                            .children(
                                (0..30)
                                    .map(|i| div().child(format!("Line {i} of a long change log"))),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

/// A titled block of the gallery.
fn section(title: &'static str, content: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(caption(title))
        .child(content)
}

fn row() -> gpui::Div {
    div().flex().flex_wrap().items_center().gap(px(10.))
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let choice = cx.global::<AppTheme>().choice;
        let view = cx.entity().downgrade();

        let themes = THEMES
            .iter()
            .map(|info| SegmentedOption::new(ThemeChoice::Theme(info.id), info.label))
            .chain([SegmentedOption::new(ThemeChoice::System, "Match macOS")])
            .collect();

        let buttons = [
            (ButtonVariant::Raised, "Raised"),
            (ButtonVariant::Ghost, "Ghost"),
            (ButtonVariant::Signal, "Signal"),
            (ButtonVariant::Danger, "Danger"),
        ];
        let sizes = [
            (ButtonSize::Md, "md"),
            (ButtonSize::Sm, "sm"),
            (ButtonSize::Xs, "xs"),
        ];

        let page = div()
            .id("gallery")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(22.))
            .p(px(20.))
            .child(section(
                "Theme",
                row().child(segmented("theme", themes, choice, "Theme").small(true).on_change(
                    |choice, _, cx| {
                        theme::apply(*choice, cx);
                    },
                )),
            ))
            .child(section(
                "Button",
                div().flex().flex_col().gap(px(8.)).children(sizes.iter().map(|(size, size_name)| {
                    row()
                        .children(buttons.iter().map(|(variant, name)| {
                            let label = format!("{name} {size_name}");
                            let say = label.clone();
                            let view = view.clone();
                            button(SharedString::from(format!("b-{label}")))
                                .variant(*variant)
                                .size(*size)
                                .title(format!("{label} (tooltip)"))
                                .on_click(move |_, _, cx| {
                                    let say = say.clone();
                                    view.update(cx, |g, cx| g.show_toast(&format!("Clicked {say}"), cx)).ok();
                                })
                                .child(label)
                        }))
                        .child(
                            button(SharedString::from(format!("disabled-{size_name}")))
                                .size(*size)
                                .disabled(true)
                                .child("Disabled"),
                        )
                        .child(
                            button(SharedString::from(format!("kbd-{size_name}")))
                                .size(*size)
                                .h(px(26.))
                                .gap(px(7.))
                                .px(px(9.))
                                .child("New")
                                .child(kbd("⌘N").bare()),
                        )
                })),
            ))
            .child(section(
                "IconButton",
                row()
                    .child(icon_button("ib-x", "x", px(15.), "Close"))
                    .child(icon_button("ib-pause", "pause", px(15.), "Pause").active(true))
                    .child(icon_button("ib-trash", "trash-2", px(15.), "Clear").disabled(true)),
            ))
            .child(section(
                "Switch",
                row()
                    .children((0..2).map(|i| {
                        let view = view.clone();
                        switch(
                            ("switch", i),
                            self.switches[i],
                            format!("Switch {i}"),
                            false,
                            move |on, _, cx| {
                                view.update(cx, |g, cx| {
                                    g.switches[i] = *on;
                                    cx.notify();
                                })
                                .ok();
                            },
                        )
                    }))
                    .child(switch("switch-disabled-on", true, "Disabled on", true, |_, _, _| {}))
                    .child(switch("switch-disabled-off", false, "Disabled off", true, |_, _, _| {})),
            ))
            .child(section(
                "Checkbox",
                row()
                    .children((0..2).map(|i| {
                        let view = view.clone();
                        checkbox(("check", i), self.checks[i])
                            .label(if i == 0 { "Follow new flows" } else { "Show requests" })
                            .title("A checkbox with a label")
                            .on_change(move |on, _, cx| {
                                view.update(cx, |g, cx| {
                                    g.checks[i] = *on;
                                    cx.notify();
                                })
                                .ok();
                            })
                    }))
                    .child(checkbox("check-bare", true))
                    .child(
                        // ThePort.tsx: two spans, the aside muted.
                        checkbox("check-rich", self.checks[0])
                            .aria_label("Only paired devices may use it (everyone else gets a 403)")
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(t.fg)
                                    .child("Only paired devices may use it"),
                            )
                            // The space between the spans, kept as a no-break space.
                            .child(div().child("\u{a0}"))
                            .child(
                                div()
                                    .ml(px(4.))
                                    .text_color(t.muted)
                                    .child("(everyone else gets a 403)"),
                            ),
                    )
                    .child(checkbox("check-disabled", true).label("Disabled").disabled(true))
                    .child(checkbox("check-disabled-off", false).label("Disabled off").disabled(true)),
            ))
            .child(section(
                "Segmented",
                row()
                    .child(
                        segmented(
                            "layout",
                            vec![
                                SegmentedOption::new("right", "Right"),
                                SegmentedOption::new("bottom", "Bottom"),
                                SegmentedOption::new("hidden", "Hidden").disabled(true),
                            ],
                            self.segment,
                            "Where the inspector goes",
                        )
                        .on_change(cx.listener(|this, id: &&'static str, _, cx| {
                            this.segment = id;
                            cx.notify();
                        })),
                    )
                    .child(
                        segmented(
                            "small",
                            vec![
                                SegmentedOption::new("all", "All"),
                                SegmentedOption::new("http", "HTTP"),
                                SegmentedOption::new("ws", "WebSocket"),
                            ],
                            self.small_segment,
                            "Which flows",
                        )
                        .small(true)
                        .on_change(cx.listener(|this, id: &&'static str, _, cx| {
                            this.small_segment = id;
                            cx.notify();
                        })),
                    ),
            ))
            .child(section(
                "TextInput, Select, Field",
                row()
                    .items_start()
                    .child(div().w(px(240.)).child(text_input(&self.input, false, false, cx)))
                    .child(div().w(px(160.)).child(text_input(&self.small_input, true, false, cx)))
                    .child(div().w(px(160.)).child(text_input(&self.disabled_input, false, true, cx)))
                    .child(div().w(px(160.)).child(select(&self.select, false, false, cx)))
                    .child(div().w(px(124.)).child(select(&self.small_select, true, false, cx)))
                    .child(div().w(px(124.)).child(select(&self.disabled_select, true, true, cx)))
                    .child(div().text_size(px(12.)).text_color(t.muted).child(format!("chosen: {}", self.chosen)))
                    .child(
                        field("field-host", "Host")
                            .w(px(240.))
                            .hint("A host, host:port or a URL")
                            .focus(self.field_input.read(cx).focus_handle(cx))
                            .child(text_input(&self.field_input, false, false, cx)),
                    ),
            ))
            .child(section(
                "Tag, Kbd, LiveChip, FilterChip",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        row()
                            .child(tag("mock"))
                            .child(tag("redirect").size(TagSize::S12))
                            .child(tag("script").size(TagSize::S14))
                            .child(kbd("⌘K"))
                            .child(kbd("⌥⌘S"))
                            .child(kbd("⌘⌫").bare()),
                    )
                    .child(
                        row()
                            .child(live_chip("lc-1").verb("mock").text("api.example.com/v1/home"))
                            .child(live_chip("lc-2").verb("expose").text(":3000").tone(Tone::Warn))
                            .child(live_chip("lc-3").verb("expose").text(":80").tone(Tone::Err))
                            .child(live_chip("lc-4").text("on").small(true))
                            .child(
                                div().w(px(220.)).flex().child(
                                    live_chip("lc-6")
                                        .verb("expose")
                                        .text("open · the port answered with a warning that is long")
                                        .tone(Tone::Warn)
                                        .max_w_full(),
                                ),
                            )
                            .child(live_chip("lc-5").verb("redirect").text("click me").title("Open Redirects").on_click({
                                let view = view.clone();
                                move |_, _, cx| {
                                    view.update(cx, |g, cx| g.show_toast("Opened Redirects", cx)).ok();
                                }
                            })),
                    )
                    .child(row().children((0..2).map(|i| {
                        filter_chip(("filter", i), self.filters[i], if i == 0 { "2xx" } else { "4xx" })
                            .title("Responses with this status")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.filters[i] = !this.filters[i];
                                cx.notify();
                            }))
                    }))),
            ))
            .child(section(
                "Tabs",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        tabs(
                            "inspector-tabs",
                            vec![
                                ("summary", "Summary".into()),
                                ("request", "Request".into()),
                                ("response", "Response".into()),
                                ("cookies", "Cookies".into()),
                                ("auth", "Auth".into()),
                            ],
                            self.tab,
                        )
                        .variant(TabsVariant::Underline)
                        .arrows(true)
                        .on_change(cx.listener(|this, id: &&'static str, _, cx| {
                            this.tab = id;
                            cx.notify();
                        })),
                    )
                    .child(
                        tabs(
                            "part-tabs",
                            vec![
                                ("headers", "headers".into()),
                                ("body", "body".into()),
                                ("raw", "raw".into()),
                            ],
                            self.part,
                        )
                        .arrows(true)
                        .on_change(cx.listener(|this, id: &&'static str, _, cx| {
                            this.part = id;
                            cx.notify();
                        })),
                    ),
            ))
            .child(section(
                "Caption, Card, LevelBadge, statusColor, EmptyState",
                row()
                    .items_start()
                    .child(
                        card(&t)
                            .w(px(260.))
                            .p(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(caption("Live rules"))
                            .child(div().w(px(120.)).child(
                                caption("Paired devices and their hosts").truncate(),
                            ))
                            .child(
                                row()
                                    .child(level_badge(TraceLevel::Debug, &t))
                                    .child(level_badge(TraceLevel::Info, &t))
                                    .child(level_badge(TraceLevel::Warn, &t))
                                    .child(level_badge(TraceLevel::Error, &t)),
                            )
                            .child(row().font_family(assets::MONO).text_size(px(12.)).children(
                                [None, Some(101), Some(200), Some(301), Some(404), Some(500)].map(|status| {
                                    let look = status_color(status, &t);
                                    div()
                                        .text_color(look.color)
                                        .font_weight(look.weight)
                                        .child(status.map_or("—".to_string(), |s| s.to_string()))
                                }),
                            )),
                    )
                    .child(
                        card(&t)
                            .w(px(260.))
                            .h(px(110.))
                            .child(empty_state(&t, "No flows yet. Point an app at the proxy.")),
                    ),
            ))
            .child(section(
                "RuleList, RuleRow",
                div()
                    .h(px(260.))
                    .flex()
                    .border_1()
                    .border_color(t.line)
                    .child(
                        rule_list(
                            "Mocks",
                            "Answer requests with a file instead of the server.",
                            self.rules_on,
                        )
                        .on_enabled_change(cx.listener(|this, on: &bool, _, cx| {
                            this.rules_on = *on;
                            cx.notify();
                        }))
                        .on_new({
                            let view = view.clone();
                            move |_, _, cx| {
                                view.update(cx, |g, cx| g.show_toast("New mock", cx)).ok();
                            }
                        })
                        .children((0..3).map(|i| {
                            let (matches, target, count) = [
                                ("GET api.example.com/v1/home", "home.json", "12×"),
                                ("POST api.example.com/v1/login", "login.json", "3×"),
                                ("* cdn.example.com/*.png", "images/", "never"),
                            ][i];
                            rule_row(
                                ("rule", i),
                                format!("Mock {matches}"),
                                self.rules[i],
                                self.selected_rule == i,
                                matches,
                                target,
                            )
                            .count(match i {
                                // ExposeScreen.tsx: "not open" in err, the reason as its title
                                1 => div()
                                    .id("rule-count-1")
                                    .text_color(t.err)
                                    .tooltip(tooltip("Port 3000 is already in use"))
                                    .child("not open")
                                    .into_any_element(),
                                _ => div().child(count).into_any_element(),
                            })
                            .on_toggle(cx.listener(move |this, on: &bool, _, cx| {
                                this.rules[i] = *on;
                                cx.notify();
                            }))
                            .on_select(cx.listener(move |this, _, _, cx| {
                                this.selected_rule = i;
                                cx.notify();
                            }))
                        })),
                    )
                    .child(div().flex_1().bg(t.bg)),
            ))
            .child(section(
                "Splitter (drag or focus with Tab and use the arrows), ContextMenu (right-click), Dialog, Toast",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        row()
                            .child(button("open-dialog").child("Open dialog").on_click(cx.listener(
                                |this, _, window, cx| this.open_dialog(window, cx),
                            )))
                            .child(button("show-toast").variant(ButtonVariant::Ghost).child("Show toast").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.show_toast("Could not reach the proxy engine: connection refused", cx)
                                }),
                            )),
                    )
                    .child(
                        div()
                            .h(px(280.))
                            .flex()
                            .border_1()
                            .border_color(t.line)
                            .child(
                                splitter(&self.outer)
                                    .first(Some(
                                        div()
                                            .size_full()
                                            .bg(t.sidebar)
                                            .p(px(10.))
                                            .text_size(px(12.))
                                            .text_color(t.faint)
                                            .child(format!("sources: {} px", self.outer.read(cx).size())),
                                    ))
                                    .second(Some(
                                        splitter(&self.inner)
                                            .first(Some(
                                                div()
                                                    .id("menu-area")
                                                    .size_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(12.))
                                                    .text_color(t.faint)
                                                    .on_mouse_down(
                                                        MouseButton::Right,
                                                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                                            this.open_menu(event.position, window, cx)
                                                        }),
                                                    )
                                                    .child("Right-click here for the context menu"),
                                            ))
                                            .second(Some(
                                                div()
                                                    .size_full()
                                                    .bg(t.panel)
                                                    .p(px(10.))
                                                    .text_size(px(12.))
                                                    .text_color(t.faint)
                                                    .child(format!("inspector: {} px", self.inner.read(cx).size())),
                                            )),
                                    )),
                            ),
                    ),
            ));

        div()
            .size_full()
            .relative()
            .bg(t.bg)
            .text_color(t.fg)
            .font_family(assets::SANS)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(13.))
            .line_height(gpui::relative(1.35))
            .child(page)
            .children(self.render_dialogs(cx))
            .children(self.menu.clone())
            .when_some(self.toast.clone(), |this, message| {
                this.child(toast(message))
            })
    }
}
