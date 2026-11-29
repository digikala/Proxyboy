//! `src/components/CodeView.tsx`: gpui-component's code editor as a read-only viewer by
//! default, an editor when it is made editable. Shared by the inspector's bodies and raw
//! views and by the tool screens' editors.
//!
//! Highlighting: JSON, HTML and JavaScript come from gpui-component's tree-sitter
//! grammars, XML from `tree-sitter-xml` registered here, in the colours of
//! `theme::code` (set as the component theme's highlight theme). The HTTP-message
//! language is `logic::http_message::tokenize`, fed to the editor as its own
//! highlighter (ARCHITECTURE.md Q2, settled in WP10). CSS and plain text have no
//! grammar, as in the web UI.
//!
//! Find: an owner with its own find box (the inspector's panes) drives the editor's
//! search engine through `set_find`; the matches are marked as CodeView.tsx marks them
//! (`mark_dim`, the current one `mark` on `on_mark`), with the editor's own highlight
//! switched off, so they stay marked while the find box has the keyboard. Without an
//! owner the editor's own search panel opens on ⌘F, as CodeMirror's did.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Once;

use gpui::{
    actions, div, prelude::*, px, App, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    Hsla, KeyBinding, KeyBindingContextPredicate, SharedString, Subscription, Window,
};
use gpui_component::highlighter::{LanguageConfig, LanguageRegistry};
use gpui_component::input::{
    Editor, EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputEvent,
    InputHighlighter, InputHighlighterFactory, Rope, TextDecoration, TextDecorationCollection,
};

use gpui_base::input::FoldPlaceholderRenderer;
use gpui_component::input::RopeExt as _;
use gpui_component::Sizable as _;

use crate::actions::Back;
use crate::assets;
use crate::logic::format::BodyLanguage;
use crate::logic::http_message::{tokenize, Token, Tone};
use crate::theme::{ActiveTokens as _, AppTheme, Tokens};

actions!(
    code_view,
    [
        /// ⌘F inside a code pane: its own find box instead of the find row.
        FindInPane
    ]
);

/// The key context of a code view, and of a pane that owns a find box.
pub const CONTEXT: &str = "CodeView";

/// Marking more matches than this would cost more than it tells the reader.
pub const MAX_FIND_MATCHES: usize = 5000;

/// ⌘F in a code view (ARCHITECTURE.md §6): deeper than the window's `Find`, which is
/// bound with `!CodeView`. An editor with its own search panel takes the key first.
pub fn bindings(cx: &App) -> Vec<KeyBinding> {
    let predicate = Some(Rc::new(
        KeyBindingContextPredicate::parse(CONTEXT).expect("a valid key context"),
    ));
    vec![KeyBinding::load(
        "secondary-f",
        Box::new(FindInPane),
        predicate,
        false,
        None,
        cx,
    )
    .expect("a valid keystroke")]
}

/// The name the editor's highlighter knows a language by; CSS and text have none.
fn language_name(language: BodyLanguage) -> &'static str {
    match language {
        BodyLanguage::Json => "json",
        BodyLanguage::Xml => "xml",
        BodyLanguage::Html => "html",
        BodyLanguage::Javascript => "javascript",
        BodyLanguage::Http => "http",
        BodyLanguage::Css | BodyLanguage::Text => "text",
    }
}

/// JSON as gpui-component's query has it, with the key of a pair captured first, so it
/// is painted as a key (`jsonSyntax` of codeTheme.ts), not as a string.
const JSON_HIGHLIGHTS: &str = r#"
(pair key: (string) @property)
(comment) @comment
(string) @string
(escape_sequence) @string.escape
(number) @number
[(true) (false)] @boolean
(null) @constant.builtin
["," ":" "{" "}" "[" "]"] @punctuation
"#;

/// XML is the one grammar of the web UI that gpui-component does not bundle; JSON is
/// registered again for its keys.
fn register_languages() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        LanguageRegistry::singleton().register(
            "json",
            &LanguageConfig::new(
                "json",
                tree_sitter_json::LANGUAGE.into(),
                Vec::new(),
                JSON_HIGHLIGHTS,
                "",
                "",
            ),
        );
        LanguageRegistry::singleton().register(
            "xml",
            &LanguageConfig::new(
                "xml",
                tree_sitter_xml::LANGUAGE_XML.into(),
                Vec::new(),
                tree_sitter_xml::XML_HIGHLIGHT_QUERY,
                "",
                "",
            ),
        );
    });
}

// ---------------------------------------------------------------- the HTTP message

/// The theme colours a token's tone is painted in; replaced when the theme changes.
#[derive(Clone, Copy)]
struct HttpColors {
    wire: Hsla,
    warn: Hsla,
    err: Hsla,
    muted: Hsla,
    fg: Hsla,
}

impl HttpColors {
    fn of(t: &Tokens) -> Self {
        Self {
            wire: t.wire,
            warn: t.warn,
            err: t.err,
            muted: t.muted,
            fg: t.fg,
        }
    }

    fn style(&self, token: &Token) -> HighlightStyle {
        let color = match token.kind.tone() {
            Tone::Wire => self.wire,
            Tone::Warn => self.warn,
            Tone::Err => self.err,
            Tone::Muted => self.muted,
            Tone::Fg => self.fg,
        };
        HighlightStyle {
            color: Some(color),
            font_weight: token.kind.bold().then_some(FontWeight::SEMIBOLD),
            ..Default::default()
        }
    }
}

/// `httpMessage()` of httpMessageLanguage.ts as the editor's highlighter: the message is
/// tokenised again on every change, and the tokens are coloured by their tone.
struct HttpHighlighter {
    tokens: Vec<Token>,
    colors: Rc<Cell<HttpColors>>,
}

impl InputHighlighter for HttpHighlighter {
    fn language(&self) -> SharedString {
        "http".into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.tokens = tokenize(&text.to_string());
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        covering_runs(&self.tokens, range, &self.colors.get())
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Ordered runs that cover `range` exactly: the tokens inside it in their colours, and
/// the text between them unstyled.
fn covering_runs(
    tokens: &[Token],
    range: &Range<usize>,
    colors: &HttpColors,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut runs = Vec::new();
    let mut at = range.start;
    let first = tokens.partition_point(|token| token.range.end <= range.start);
    for token in tokens[first..]
        .iter()
        .take_while(|token| token.range.start < range.end)
    {
        let start = token.range.start.max(at);
        let end = token.range.end.min(range.end);
        if start >= end {
            continue;
        }
        if start > at {
            runs.push((at..start, HighlightStyle::default()));
        }
        runs.push((start..end, colors.style(token)));
        at = end;
    }
    if at < range.end {
        runs.push((at..range.end, HighlightStyle::default()));
    }
    runs
}

fn http_highlighter_factory(colors: Rc<Cell<HttpColors>>) -> InputHighlighterFactory {
    Rc::new(move |language: &str| {
        (language == "http").then(|| {
            Box::new(HttpHighlighter {
                tokens: Vec::new(),
                colors: colors.clone(),
            }) as Box<dyn InputHighlighter>
        })
    })
}

// ---------------------------------------------------------------- the view

/// How a code view is made (the TSX's props that recreate the editor).
#[derive(Clone, Copy, Debug)]
pub struct CodeViewOptions {
    pub language: BodyLanguage,
    /// `onChange` given: the text can be edited, and every change is reported.
    pub editable: bool,
    pub wrap: bool,
    /// `onFindRequest` given: ⌘F goes to the owner's find box (see `FindInPane`), and
    /// the owner drives the matches with `set_find`.
    pub owns_find: bool,
}

impl Default for CodeViewOptions {
    fn default() -> Self {
        Self {
            language: BodyLanguage::Text,
            editable: false,
            wrap: true,
            owns_find: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeViewEvent {
    /// The text was edited (`onChange`).
    Changed(String),
}

/// What the owner's find box asks for: the text, and the match the user is on, which
/// counts freely up and down and is wrapped here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Find {
    query: String,
    index: isize,
}

pub struct CodeView {
    editor: Entity<EditorState>,
    options: CodeViewOptions,
    /// The text last handed in, to leave the editor alone when it has not changed.
    value: String,
    /// The owner's find box: None while it is closed.
    find: Option<Find>,
    /// Matches of the find box, at most `MAX_FIND_MATCHES`, and the one the user is on.
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    /// The match to bring to the middle of the view once the editor has laid out.
    reveal: Option<usize>,
    find_marks: TextDecorationCollection,
    /// The owner's ranges (the Diff screen's differences).
    marks: TextDecorationCollection,
    http_colors: Rc<Cell<HttpColors>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CodeViewEvent> for CodeView {}

impl CodeView {
    pub fn new(options: CodeViewOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        register_languages();
        let http_colors = Rc::new(Cell::new(HttpColors::of(cx.tokens())));
        let editor = Self::build_editor(options, &http_colors, window, cx);
        let (find_marks, marks) = editor.update(cx, |state, cx| {
            (
                state.create_decorations_collection(Vec::new(), cx),
                state.create_decorations_collection(Vec::new(), cx),
            )
        });
        let mut view = Self {
            editor,
            options,
            value: String::new(),
            find: None,
            matches: Vec::new(),
            current: None,
            reveal: None,
            find_marks,
            marks,
            http_colors,
            _subscriptions: Vec::new(),
        };
        view.subscribe(window, cx);
        view
    }

    fn build_editor(
        options: CodeViewOptions,
        http_colors: &Rc<Cell<HttpColors>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let http_colors = http_colors.clone();
        cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language_name(options.language))
                .line_number(true)
                .searchable(!options.owns_find)
                .soft_wrap(options.wrap)
                // codeTheme.ts: a viewer has no line to point at until it has the cursor.
                .active_line_only_when_focused(true);
            if options.language == BodyLanguage::Http {
                state.set_highlighter_factory(http_highlighter_factory(http_colors), cx);
            }
            state.set_readonly(!options.editable, cx);
            state.set_fold_placeholder_renderer(Some(fold_placeholder(cx.tokens())), cx);
            state
        })
    }

    fn subscribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._subscriptions = vec![
            cx.subscribe_in(
                &self.editor,
                window,
                |this, editor, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) && this.options.editable {
                        let text = editor.read(cx).value().to_string();
                        this.value = text.clone();
                        this.refind(cx);
                        cx.emit(CodeViewEvent::Changed(text));
                    }
                },
            ),
            // The find marks and the HTTP colours are the theme's.
            cx.observe_global::<AppTheme>(|this, cx| {
                this.http_colors.set(HttpColors::of(cx.tokens()));
                this.paint_find_marks(cx);
                let placeholder = fold_placeholder(cx.tokens());
                this.editor.update(cx, |state, cx| {
                    state.set_fold_placeholder_renderer(Some(placeholder), cx)
                });
            }),
        ];
    }

    // The editors of the tool screens (WP13 on) read and mark through these.
    #[allow(dead_code)]
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// The text and its language. The editor is left alone when neither changed, so the
    /// cursor of someone typing does not jump.
    pub fn set_content(
        &mut self,
        value: &str,
        language: BodyLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if language != self.options.language {
            let was_http = self.options.language == BodyLanguage::Http;
            self.options.language = language;
            if was_http || language == BodyLanguage::Http {
                // The HTTP highlighter is installed when the editor is made, so a change
                // to or from it makes the editor again.
                self.editor = Self::build_editor(self.options, &self.http_colors, window, cx);
                let (find_marks, marks) = self.editor.update(cx, |state, cx| {
                    (
                        state.create_decorations_collection(Vec::new(), cx),
                        state.create_decorations_collection(Vec::new(), cx),
                    )
                });
                self.find_marks = find_marks;
                self.marks = marks;
                self.subscribe(window, cx);
                self.value.clear();
            } else {
                self.editor.update(cx, |state, cx| {
                    state.set_highlighter(language_name(language), cx)
                });
            }
        }
        let current = self.editor.read(cx).value();
        if current.as_ref() != value {
            let text = value.to_string();
            self.editor
                .update(cx, |state, cx| state.set_value(text, window, cx));
        }
        if self.value != value {
            self.value = value.to_string();
            self.refind(cx);
        }
    }

    /// The owner's find box: None closes it, which takes the marks away.
    pub fn set_find(&mut self, find: Option<(&str, isize)>, cx: &mut Context<Self>) {
        let find = find.map(|(query, index)| Find {
            query: query.to_string(),
            index,
        });
        if find != self.find {
            self.find = find;
            self.refind(cx);
        }
    }

    /// Matches of the find box in the text shown; more than `MAX_FIND_MATCHES` counts as
    /// that many, as CodeView.tsx stops there.
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// The owner's ranges to colour, found in `text`: they apply only while the editor
    /// holds that text (`marks` of CodeView.tsx); older ones follow the edits meanwhile.
    #[allow(dead_code)]
    pub fn set_marks(&mut self, text: &str, marks: Vec<TextDecoration>, cx: &mut Context<Self>) {
        if self.editor.read(cx).value().as_ref() == text {
            self.marks.set(marks, cx);
        }
    }

    #[allow(dead_code)]
    pub fn clear_marks(&mut self, cx: &mut Context<Self>) {
        self.marks.clear(cx);
    }

    /// Runs the find box's query over the text and marks the matches, the one the user
    /// is on brought to the middle of the view. Like CodeView.tsx it stops at
    /// `MAX_FIND_MATCHES` and wraps over those, and leaves the selection alone.
    fn refind(&mut self, cx: &mut Context<Self>) {
        let Some(find) = self.find.clone().filter(|find| !find.query.is_empty()) else {
            self.matches.clear();
            self.current = None;
            self.reveal = None;
            self.find_marks.clear(cx);
            cx.notify();
            return;
        };
        let matches: Vec<Range<usize>> = self.editor.update(cx, |state, cx| {
            state.set_search_query(find.query.clone(), true, cx);
            // The editor's own highlight is the selection colour; the marks are ours.
            state.close_search(cx);
            let ranges = state.search_session().matcher.matched_ranges();
            ranges.iter().take(MAX_FIND_MATCHES).cloned().collect()
        });
        // The owner counts without knowing the total, so wrap here.
        self.current =
            (!matches.is_empty()).then(|| find.index.rem_euclid(matches.len() as isize) as usize);
        self.reveal = self.current.map(|i| matches[i].start);
        self.matches = matches;
        self.paint_find_marks(cx);
        cx.notify();
    }

    fn paint_find_marks(&self, cx: &mut App) {
        let t = cx.tokens().clone();
        let decorations = self
            .matches
            .iter()
            .enumerate()
            .map(|(i, range)| {
                // `.cm-find-match` has `border-radius: 2px`; a text decoration has no
                // corners, so the marks are square.
                let style = if Some(i) == self.current {
                    HighlightStyle {
                        background_color: Some(t.mark),
                        color: Some(t.on_mark),
                        ..Default::default()
                    }
                } else {
                    HighlightStyle {
                        background_color: Some(t.mark_dim),
                        ..Default::default()
                    }
                };
                TextDecoration::new(range.clone(), style)
            })
            .collect();
        self.find_marks.set(decorations, cx);
    }

    /// Escape reaches here when the editor had nothing of its own to close. A code
    /// editor uses Escape itself (App.tsx), so it goes no further.
    fn back(&mut self, _: &Back, _: &mut Window, _: &mut Context<Self>) {}
}

/// Scrolls the editor so the line holding `offset` is in the middle of the view
/// (`EditorView.scrollIntoView(.., { y: 'center' })`), without moving the selection.
fn center_on(state: &mut EditorState, offset: usize, cx: &mut Context<EditorState>) {
    let Some(line_height) = state.line_height() else {
        return;
    };
    let line = state.text().offset_to_point(offset).row;
    let row = state.display_map().buffer_line_to_display_row(line);
    let view = state.input_bounds().size.height;
    // `.cm-content`'s 10px above the first line.
    let top = px(10.) + line_height * row as f32;
    let y = (top - view / 2. + line_height / 2.).max(px(0.));
    state.set_scroll_y_f64(-(f32::from(y) as f64), cx);
}

/// `.cm-foldPlaceholder`: an ellipsis after a folded line, `raised` with a `strong`
/// border and `muted` text.
fn fold_placeholder(t: &Tokens) -> FoldPlaceholderRenderer {
    let (raised, strong, muted) = (t.raised, t.strong, t.muted);
    Rc::new(move |_| {
        div()
            .mx(px(1.))
            .px(px(1.))
            .rounded(px(2.))
            .border_1()
            .border_color(strong)
            .bg(raised)
            .text_color(muted)
            .line_height(px(14.))
            .child("…")
            .into_any_element()
    })
}

impl Render for CodeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // After this frame the editor has laid out the text it was given.
        if let Some(offset) = self.reveal.take() {
            let editor = self.editor.downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = editor.update(cx, |state, cx| center_on(state, offset, cx));
            });
        }
        // `.cm-editor`: 12px mono at a 21px line, on whatever the view sits on.
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::back))
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                Editor::new(&self.editor)
                    .appearance(false)
                    .bordered(false)
                    .readonly(!self.options.editable)
                    // `.cm-content { padding: 10px 0 }`: the large size's vertical padding.
                    .with_size(gpui_component::Size::Large)
                    .size_full()
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .line_height(px(21.)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::http_message::TokenKind;

    fn colors() -> HttpColors {
        let c = |h: f32| gpui::hsla(h, 0.5, 0.5, 1.);
        HttpColors {
            wire: c(0.1),
            warn: c(0.2),
            err: c(0.3),
            muted: c(0.4),
            fg: c(0.5),
        }
    }

    #[test]
    fn runs_cover_the_range_exactly_in_order() {
        let text = "HTTP/1.1 404 Not Found\nx: y\n";
        let tokens = tokenize(text);
        for range in [0..text.len(), 5..14, 9..12, 23..text.len()] {
            let runs = covering_runs(&tokens, &range, &colors());
            assert_eq!(runs.first().unwrap().0.start, range.start);
            assert_eq!(runs.last().unwrap().0.end, range.end);
            for pair in runs.windows(2) {
                assert_eq!(pair[0].0.end, pair[1].0.start);
            }
        }
    }

    #[test]
    fn a_failing_status_is_bold_in_its_tone() {
        let text = "HTTP/1.1 503 Busy\n";
        let tokens = tokenize(text);
        let status = tokens
            .iter()
            .find(|token| token.kind == TokenKind::StatusServerError)
            .expect("a status token");
        let style = colors().style(status);
        assert_eq!(style.color, Some(colors().err));
        assert_eq!(style.font_weight, Some(FontWeight::SEMIBOLD));
        let runs = covering_runs(&tokens, &(0..text.len()), &colors());
        assert!(runs
            .iter()
            .any(|(range, style)| *range == status.range && style.color == Some(colors().err)));
    }

    #[test]
    fn languages_by_the_names_the_highlighter_knows() {
        assert_eq!(language_name(BodyLanguage::Json), "json");
        assert_eq!(language_name(BodyLanguage::Http), "http");
        assert_eq!(language_name(BodyLanguage::Css), "text");
    }
}
