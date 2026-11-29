//! `MatcherFields` of `src/features/rules/MatcherFields.tsx`: which requests a rule
//! takes. Method, URL, how the URL is read, and whether what lies below the path counts
//! too. Under them, how many of the captured flows it takes right now, and a field to try
//! one more URL against it.
//!
//! The fields edit the matcher of the editor's draft, which `get` and `set` reach: the
//! fields are controlled, as in React, and show the draft again when it changes.

use gpui::{
    div, font, prelude::*, px, AnyElement, App, Context, ElementId, Entity, Focusable as _, Pixels,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::select::{SelectEvent, SelectState};
use proxyboy_core::rules::matcher::{MatchMode, Matcher};

use super::editor::RuleEditor;
use super::RuleBase;
use crate::assets;
use crate::theme::ActiveTokens as _;
use crate::widgets::caption::caption;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field::field;
use crate::widgets::select::{select, select_state, Options, SelectOption};
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::filters::matches_url;

const METHODS: [&str; 8] = [
    "ANY", "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS",
];

/// `MODES`: how the URL is read, its label, and the hint on the select.
const MODES: [(MatchMode, &str, &str, &str); 3] = [
    (
        MatchMode::Wildcard,
        "wildcard",
        "Wildcard",
        "* is any text, ? is one character.",
    ),
    (
        MatchMode::Regex,
        "regex",
        "Regex",
        "A regular expression, tested against the whole URL.",
    ),
    (
        MatchMode::Exact,
        "exact",
        "Exact URL",
        "The URL has to be identical, query included.",
    ),
];

fn mode_of(mode: MatchMode) -> (MatchMode, &'static str, &'static str, &'static str) {
    MODES
        .into_iter()
        .find(|(m, ..)| *m == mode)
        .unwrap_or(MODES[0])
}

/// The methods, and the rule's own when it is none of them.
fn method_options(method: &str) -> Options {
    let mut options: Options = METHODS
        .iter()
        .map(|m| SelectOption::new(*m, if *m == "ANY" { "Any" } else { m }))
        .collect();
    if !METHODS.contains(&method) {
        options.push(SelectOption::new(method.to_string(), method.to_string()));
    }
    options
}

fn mode_options() -> Options {
    MODES
        .iter()
        .map(|(_, id, label, _)| SelectOption::new(*id, *label))
        .collect()
}

/// A native select is as wide as its longest option: the option in the field's 12px
/// mono, `px-2` and the border, and the caret (16px after a 4px gap).
fn select_width<'a>(labels: impl Iterator<Item = &'a str>, window: &Window) -> Pixels {
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font(assets::MONO));
    let advance = text_system
        .advance(font_id, px(12.), '0')
        .map_or(px(7.2), |size| size.width);
    let chars = labels.map(|label| label.chars().count()).max().unwrap_or(0);
    advance * chars as f32 + px(8. * 2. + 2. + 4. + 16. + 2.)
}

/// The fields' own state, kept while they are on screen.
struct MatcherState<T: RuleBase> {
    editor: Entity<RuleEditor<T>>,
    get: fn(&T) -> &Matcher,
    url: Entity<InputState>,
    method: Entity<SelectState<Options>>,
    /// The method the method options were made for, when it is none of `METHODS`.
    custom: Option<String>,
    mode: Entity<SelectState<Options>>,
    sample: Entity<InputState>,
    /// The match count, and the counts' generation and the matcher it is of.
    counted: Option<(u64, Matcher, (usize, usize))>,
    _subscriptions: Vec<Subscription>,
}

impl<T: RuleBase> MatcherState<T> {
    fn new(
        editor: Entity<RuleEditor<T>>,
        get: fn(&T) -> &Matcher,
        set: fn(&mut T, Matcher),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let matcher = editor.read(cx).draft().map(|d| get(d).clone());
        let method_now = matcher.as_ref().map_or("ANY", |m| m.method.as_str());
        let mode_now = mode_of(matcher.as_ref().map_or(MatchMode::Wildcard, |m| m.mode)).1;
        let url = cx.new(|cx| input_state("https://api.example.com/v1/users*", window, cx));
        let method = cx.new(|cx| select_state(method_options(method_now), method_now, window, cx));
        let mode = cx.new(|cx| select_state(mode_options(), mode_now, window, cx));
        let sample = cx.new(|cx| input_state("Test your rule: paste a URL", window, cx));

        let change = move |editor: &Entity<RuleEditor<T>>,
                           patch: Box<dyn FnOnce(&mut Matcher)>,
                           cx: &mut App| {
            editor.update(cx, |editor, cx| {
                editor.edit(
                    |rule| {
                        let mut matcher = get(rule).clone();
                        patch(&mut matcher);
                        set(rule, matcher);
                    },
                    cx,
                )
            });
        };
        let _subscriptions = vec![
            cx.observe_in(&editor, window, |this, _, window, cx| this.show(window, cx)),
            cx.subscribe(&url, move |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let url = input.read(cx).value().to_string();
                    change(&this.editor, Box::new(move |m| m.url = url), cx);
                }
            }),
            cx.subscribe(&method, move |this, _, event: &SelectEvent<Options>, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    let method = value.to_string();
                    change(&this.editor, Box::new(move |m| m.method = method), cx);
                }
            }),
            cx.subscribe(&mode, move |this, _, event: &SelectEvent<Options>, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    if let Some((mode, ..)) = MODES.iter().find(|(_, id, ..)| *id == value.as_ref())
                    {
                        let mode = *mode;
                        change(&this.editor, Box::new(move |m| m.mode = mode), cx);
                    }
                }
            }),
            cx.subscribe(&sample, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            editor,
            get,
            url,
            method,
            custom: None,
            mode,
            sample,
            counted: None,
            _subscriptions,
        };
        this.show(window, cx);
        this
    }

    /// The fields show the draft's matcher.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(matcher) = self.editor.read(cx).draft().map(|d| (self.get)(d).clone()) else {
            return;
        };
        if self.url.read(cx).value() != matcher.url {
            self.url
                .update(cx, |url, cx| url.set_value(matcher.url.clone(), window, cx));
        }
        let custom = (!METHODS.contains(&matcher.method.as_str())).then(|| matcher.method.clone());
        if custom != self.custom {
            self.custom = custom;
            self.method.update(cx, |select, cx| {
                select.set_items(method_options(&matcher.method), window, cx)
            });
        }
        if self.method.read(cx).selected_value().map(|v| v.as_ref())
            != Some(matcher.method.as_str())
        {
            let value = SharedString::from(matcher.method.clone());
            self.method.update(cx, |select, cx| {
                select.set_selected_value(&value, window, cx)
            });
        }
        let mode = mode_of(matcher.mode).1;
        if self.mode.read(cx).selected_value().map(|v| v.as_ref()) != Some(mode) {
            let value = SharedString::from(mode);
            self.mode.update(cx, |select, cx| {
                select.set_selected_value(&value, window, cx)
            });
        }
        cx.notify();
    }
}

#[derive(IntoElement)]
pub struct MatcherFields<T: RuleBase> {
    id: ElementId,
    editor: Entity<RuleEditor<T>>,
    get: fn(&T) -> &Matcher,
    set: fn(&mut T, Matcher),
    caption: Option<SharedString>,
    extra: Vec<AnyElement>,
    hint: Option<AnyElement>,
}

/// The matcher of the editor's draft, which `get` and `set` reach (`|rule| &rule.matcher`,
/// `|rule, matcher| rule.matcher = matcher`). Render it only while there is a draft.
pub fn matcher_fields<T: RuleBase>(
    id: impl Into<ElementId>,
    editor: &Entity<RuleEditor<T>>,
    get: fn(&T) -> &Matcher,
    set: fn(&mut T, Matcher),
) -> MatcherFields<T> {
    MatcherFields {
        id: id.into(),
        editor: editor.clone(),
        get,
        set,
        caption: Some("When a request matches".into()),
        extra: Vec::new(),
        hint: None,
    }
}

impl<T: RuleBase> MatcherFields<T> {
    /// The caption over the fields; None for none.
    pub fn caption(mut self, caption: Option<&'static str>) -> Self {
        self.caption = caption.map(SharedString::from);
        self
    }

    /// More controls on the first row, after Match.
    // Scripting's ticks (WP16).
    #[allow(dead_code)]
    pub fn extra(mut self, extra: impl IntoElement) -> Self {
        self.extra.push(extra.into_any_element());
        self
    }

    /// Under the fields: a line about what this tool does with the match, or a control of
    /// its own.
    pub fn hint(mut self, hint: impl IntoElement) -> Self {
        self.hint = Some(hint.into_any_element());
        self
    }
}

impl<T: RuleBase> RenderOnce for MatcherFields<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let (editor, get, set) = (self.editor.clone(), self.get, self.set);
        let state = window.use_keyed_state(self.id.clone(), cx, move |window, cx| {
            MatcherState::new(editor, get, set, window, cx)
        });
        let Some(matcher) = self.editor.read(cx).draft().map(|d| get(d).clone()) else {
            return div().into_any_element();
        };

        // `useMatchCount`, again only when the counts or the matcher changed.
        let stats = self.editor.read(cx).stats().clone();
        let generation = stats.read(cx).generation();
        let known = state
            .read(cx)
            .counted
            .as_ref()
            .filter(|(at, of, _)| *at == generation && *of == matcher)
            .map(|(_, _, counted)| *counted);
        let (count, total) = known.unwrap_or_else(|| {
            let counted = stats.read(cx).match_count(&matcher, cx);
            state.update(cx, |state, _| {
                state.counted = Some((generation, matcher.clone(), counted))
            });
            counted
        });

        let (url, method, mode, sample) = {
            let state = state.read(cx);
            (
                state.url.clone(),
                state.method.clone(),
                state.mode.clone(),
                state.sample.clone(),
            )
        };
        let sample_text = sample.read(cx).value().trim().to_string();
        let sample_matches = (!sample_text.is_empty()).then(|| {
            matches_url(
                matcher.url.trim(),
                matcher.mode,
                matcher.include_subpaths,
                &sample_text,
            )
        });
        let (_, _, _, mode_hint) = mode_of(matcher.mode);
        let method_width = select_width(
            method_options(&matcher.method)
                .iter()
                .map(|option| option.label.as_ref()),
            window,
        );
        let mode_width = select_width(MODES.iter().map(|(_, _, label, _)| *label), window);
        let editor = self.editor.clone();
        let include = matcher.include_subpaths;
        let flows = if total == 1 { "flow" } else { "flows" };

        // `<fieldset className="flex min-w-0 flex-col gap-2.5">`
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(10.))
            .when_some(self.caption, |this, text| {
                // `<legend className="pb-2">`
                this.child(div().pb(px(8.)).child(caption(text)))
            })
            .child(
                // `flex flex-wrap items-end gap-2.5`
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(10.))
                    .child(
                        field("matcher-method", "Method")
                            .focus(method.focus_handle(cx))
                            .child(select(&method, false, false, cx).w(method_width)),
                    )
                    .child(
                        field("matcher-url", "URL")
                            .focus(url.focus_handle(cx))
                            .flex_grow(1.)
                            .flex_shrink(1.)
                            .flex_basis(px(320.))
                            .child(
                                div()
                                    .w_full()
                                    .debug_selector(|| "matcher-url".into())
                                    .child(text_input(&url, false, false, cx)),
                            ),
                    )
                    .child(
                        field("matcher-mode", "Match")
                            .focus(mode.focus_handle(cx))
                            .child(
                                div()
                                    .id("matcher-mode-select")
                                    .tooltip(tooltip(mode_hint))
                                    .child(select(&mode, false, false, cx).w(mode_width)),
                            ),
                    )
                    .children(self.extra),
            )
            .child(
                // `flex flex-wrap items-center gap-x-[18px] gap-y-2 text-[12px]`
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(18.))
                    .gap_y(px(8.))
                    .text_size(px(12.))
                    .when(matcher.mode != MatchMode::Regex, |this| {
                        let label = "Include everything below this path";
                        this.child(
                            checkbox("matcher-subpaths", include)
                                .aria_label(label)
                                .child(div().text_color(t.muted).child(label))
                                .on_change(move |on, _, cx| {
                                    let on = *on;
                                    editor.update(cx, |editor, cx| {
                                        editor.edit(
                                            |rule| {
                                                let mut matcher = get(rule).clone();
                                                matcher.include_subpaths = on;
                                                set(rule, matcher);
                                            },
                                            cx,
                                        )
                                    })
                                }),
                        )
                    })
                    .child(
                        // `role="status"`: `ml-auto font-mono text-[11px]`, signal when it
                        // takes any
                        div()
                            .ml_auto()
                            .font_family(assets::MONO)
                            .text_size(px(11.))
                            .text_color(if count > 0 { t.signal_fg } else { t.faint })
                            .child(format!("matches {count} of {total} captured {flows}")),
                    ),
            )
            .when_some(self.hint, |this, hint| {
                this.child(div().text_size(px(12.)).text_color(t.muted).child(hint))
            })
            .child(
                // `flex items-center gap-2`
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text_input(&sample, true, false, cx)),
                    )
                    .when_some(sample_matches, |this, matches| {
                        this.child(
                            div()
                                .flex_none()
                                .font_family(assets::MONO)
                                .text_size(px(11.))
                                .text_color(if matches { t.signal_fg } else { t.err })
                                .child(if matches { "matches" } else { "no match" }),
                        )
                    }),
            )
            .into_any_element()
    }
}
