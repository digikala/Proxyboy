//! `TryIt` of `src/features/redirect/TryIt.tsx`: "TRY IT ON A CAPTURED FLOW", one of the
//! flows the rule takes, and the address the engine would send it to. The engine works it
//! out with the code its pipeline uses (`Host::preview_redirect`), so nothing here guesses
//! at it.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    div, font, prelude::*, px, App, Context, Entity, FontWeight, HighlightStyle, Pixels, Role,
    SharedString, StyledText, Subscription, Task, Window,
};
use gpui_component::select::{SelectEvent, SelectState};
use proxyboy_core::rules::matcher::{CompiledMatcher, Matcher};
use proxyboy_core::rules::RedirectRule;
use proxyboy_core::FlowSummary;

use crate::assets;
use crate::bridge;
use crate::model::flows::Flows;
use crate::screens::rules::RuleEditor;
use crate::theme::ActiveTokens as _;
use crate::widgets::caption::caption;
use crate::widgets::select::{select, select_state, Options, SelectOption};
use proxyboy_logic::redirect_parts::{diff_url, normalize_redirect};

/// How many of the matching flows the picker offers: the newest.
const OFFERED: usize = 200;
/// How long the fields must rest before the engine is asked again.
const DEBOUNCE: Duration = Duration::from_millis(200);

/// The engine's answer, and the address it answers for.
struct Preview {
    url: String,
    sent: Result<String, String>,
}

pub struct TryIt {
    editor: Entity<RuleEditor<RedirectRule>>,
    flows: Entity<Flows>,
    /// The flows captured when the rule's counts were last taken (`useSteadyFlows`), and
    /// the counts' generation they are of.
    taken: (u64, Vec<u64>),
    /// The matching flows on offer, newest first, and the generation and matcher they are
    /// of.
    offered: Vec<FlowSummary>,
    offered_for: Option<(u64, Matcher)>,
    /// The flow picked in the select; it is shown while it still matches.
    chosen: Option<u64>,
    pub(super) select: Entity<SelectState<Options>>,
    /// The flows the select's options were made for.
    options_of: Vec<u64>,
    preview: Option<Preview>,
    /// The rule as it would be saved and the flow's address the engine was last asked
    /// about: a change of either asks again.
    asked: Option<(RedirectRule, Option<String>)>,
    /// The question waiting for the fields to rest; dropped, it is not asked.
    asking: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl TryIt {
    pub fn new(
        editor: Entity<RuleEditor<RedirectRule>>,
        flows: Entity<Flows>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let select = cx.new(|cx| select_state(Vec::new(), "", window, cx));
        let stats = editor.read(cx).stats().clone();
        let _subscriptions = vec![
            cx.observe_in(&editor, window, |this, _, window, cx| this.sync(window, cx)),
            cx.observe_in(&stats, window, |this, _, window, cx| this.sync(window, cx)),
            cx.subscribe_in(
                &select,
                window,
                |this, _, event: &SelectEvent<Options>, window, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        if let Ok(id) = value.parse() {
                            this.chosen = Some(id);
                            this.sync(window, cx);
                        }
                    }
                },
            ),
        ];
        let mut this = Self {
            editor,
            flows,
            taken: (u64::MAX, Vec::new()),
            offered: Vec::new(),
            offered_for: None,
            chosen: None,
            select,
            options_of: Vec::new(),
            preview: None,
            asked: None,
            asking: None,
            _subscriptions,
        };
        this.sync(window, cx);
        this
    }

    /// The flow shown: the one chosen while it still matches, otherwise the newest.
    fn flow(&self) -> Option<&FlowSummary> {
        self.offered
            .iter()
            .find(|flow| Some(flow.id) == self.chosen)
            .or_else(|| self.offered.first())
    }

    /// Follows the draft and the captured flows: what is offered, what the select shows,
    /// and what the engine is asked.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rule) = self.editor.read(cx).draft().cloned() else {
            return;
        };
        let generation = self.editor.read(cx).stats().read(cx).generation();
        if self.taken.0 != generation {
            let flows = self.flows.read(cx);
            self.taken = (
                generation,
                flows
                    .order
                    .iter()
                    .copied()
                    .filter(|id| flows.by_id.contains_key(id))
                    .collect(),
            );
        }
        let wanted = Some((generation, rule.matcher.clone()));
        if self.offered_for != wanted {
            self.offered = offered(&rule.matcher, &self.taken.1, self.flows.read(cx));
            self.offered_for = wanted;
        }

        let ids: Vec<u64> = self.offered.iter().map(|flow| flow.id).collect();
        if ids != self.options_of {
            let options = self
                .offered
                .iter()
                .map(|flow| SelectOption::new(flow.id.to_string(), option_label(flow)))
                .collect();
            self.select
                .update(cx, |select, cx| select.set_items(options, window, cx));
            self.options_of = ids;
        }
        let url = self.flow().map(|flow| flow.url.clone());
        if let Some(id) = self
            .flow()
            .map(|flow| SharedString::from(flow.id.to_string()))
        {
            if self.select.read(cx).selected_value() != Some(&id) {
                self.select
                    .update(cx, |select, cx| select.set_selected_value(&id, window, cx));
            }
        }

        // As the draft would be saved: what the preview shows is what Save would give.
        let asking = (normalize_redirect(&rule), url.clone());
        if self.asked.as_ref() != Some(&asking) {
            self.asked = Some(asking.clone());
            let (rule, url) = asking;
            match url {
                None => {
                    self.preview = None;
                    self.asking = None;
                }
                Some(url) => {
                    // An answer to an older question is dropped with its task: the fields
                    // have moved on since.
                    self.asking = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(DEBOUNCE).await;
                        let _ = this.update(cx, |this, cx| {
                            let sent = preview(&rule, &url, cx);
                            this.preview = Some(Preview { url, sent });
                            this.asking = None;
                            cx.notify();
                        });
                    }));
                }
            }
        }
        cx.notify();
    }
}

/// The newest `OFFERED` of `taken` that `matcher` takes, newest first: as the engine
/// decides it, as the match count beside the fields does.
fn offered(matcher: &Matcher, taken: &[u64], flows: &Flows) -> Vec<FlowSummary> {
    if matcher.url.trim().is_empty() {
        return Vec::new();
    }
    let compiled = CompiledMatcher::new(matcher);
    taken
        .iter()
        .rev()
        .filter_map(|id| flows.by_id.get(id))
        .filter(|flow| compiled.matches(&flow.method, &flow.url))
        .take(OFFERED)
        .cloned()
        .collect()
}

/// `#{id} {method} {path}`
fn option_label(flow: &FlowSummary) -> String {
    format!("#{} {} {}", flow.id, flow.method, flow.path)
}

/// Where the engine would send a request for `url`.
fn preview(rule: &RedirectRule, url: &str, cx: &App) -> Result<String, String> {
    // Tests run without the engine.
    #[cfg(test)]
    if !cx.has_global::<bridge::Host>() {
        return proxyboy_core::rules::redirect::preview(rule, url);
    }
    bridge::host(cx).preview_redirect(rule, url)
}

/// A native select is as wide as its longest option, here at most 420px: the option in
/// the field's 12px mono, `px-2` and the border, and the caret.
fn select_width(labels: impl Iterator<Item = usize>, window: &Window) -> Pixels {
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font(assets::MONO));
    let advance = text_system
        .advance(font_id, px(12.), '0')
        .map_or(px(7.2), |size| size.width);
    let chars = labels.max().unwrap_or(0);
    (advance * chars as f32 + px(8. * 2. + 2. + 4. + 16. + 2.)).min(px(420.))
}

/// `sent`, with the parts that differ from `asked` in semibold signal.
fn sent_text(asked: &str, sent: &str, signal: gpui::Hsla) -> StyledText {
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for segment in diff_url(asked, sent) {
        let start = text.len();
        text.push_str(&segment.text);
        if segment.changed {
            highlights.push((
                start..text.len(),
                HighlightStyle {
                    color: Some(signal),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..HighlightStyle::default()
                },
            ));
        }
    }
    StyledText::new(text).with_highlights(highlights)
}

impl Render for TryIt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let flow = self.flow().cloned();
        let shown = self
            .preview
            .as_ref()
            .filter(|preview| flow.as_ref().is_some_and(|flow| flow.url == preview.url));
        let width = select_width(
            self.offered
                .iter()
                .map(|flow| option_label(flow).chars().count()),
            window,
        );

        // `<section aria-label="Try it" className="flex flex-col gap-2">`
        div()
            .id("try-it")
            .role(Role::Region)
            .aria_label("Try it")
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                // `flex flex-wrap items-center gap-2.5`
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(caption("Try it on a captured flow"))
                    .when(flow.is_some(), |this| {
                        this.child(
                            div()
                                .ml_auto()
                                .min_w_0()
                                .max_w_full()
                                .debug_selector(|| "try-it-flow".into())
                                .child(
                                    select(&self.select, false, false, cx)
                                        .accessibility_label("Captured flow")
                                        .w(width)
                                        .h(px(26.)),
                                ),
                        )
                    }),
            )
            .child(match flow {
                Some(flow) => {
                    let sent = match shown.map(|preview| &preview.sent) {
                        None => div().text_color(t.faint).child("…"),
                        Some(Err(error)) => div().text_color(t.err).child(error.clone()),
                        Some(Ok(sent)) => div().child(sent_text(&flow.url, sent, t.signal_fg)),
                    };
                    let row = |label: &'static str, value: gpui::AnyElement| {
                        div()
                            .flex()
                            .gap_x(px(12.))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(64.))
                                    .text_color(t.faint)
                                    .child(label),
                            )
                            .child(div().flex_1().min_w_0().child(value))
                    };
                    // `grid grid-cols-[64px_minmax(0,1fr)] gap-x-3 gap-y-2.5 rounded-lg border
                    // border-line bg-panel p-3.5 font-mono text-[13px]`
                    div()
                        .flex()
                        .flex_col()
                        .gap_y(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.line)
                        .bg(t.panel)
                        .p(px(14.))
                        .font_family(assets::MONO)
                        .text_size(px(13.))
                        .child(row(
                            "asked",
                            div()
                                .text_color(t.muted)
                                .child(flow.url.clone())
                                .into_any_element(),
                        ))
                        .child(row(
                            "sent",
                            sent.id("try-it-sent")
                                .role(Role::Status)
                                .debug_selector(|| "try-it-sent".into())
                                .into_any_element(),
                        ))
                        .into_any_element()
                }
                None => div()
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child("None of the captured flows matches this redirect yet.")
                    .into_any_element(),
            })
    }
}

#[cfg(test)]
impl TryIt {
    /// The answer shown against the flow shown.
    pub(super) fn shown_sent(&self) -> Option<Result<String, String>> {
        let flow = self.flow()?;
        self.preview
            .as_ref()
            .filter(|preview| preview.url == flow.url)
            .map(|preview| preview.sent.clone())
    }
}
