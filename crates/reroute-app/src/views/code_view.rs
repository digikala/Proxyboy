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
    actions, div, prelude::*, px, App, Context, Entity, EventEmitter, Focusable as _, FontWeight,
    HighlightStyle, Hsla, KeyBinding, KeyBindingContextPredicate, SharedString, Subscription,
    Window,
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
use crate::theme::{ActiveTokens as _, AppTheme, Tokens};
use crate::widgets::reveal::reveal;
use reroute_logic::format::BodyLanguage;
use reroute_logic::http_message::{tokenize, Token, Tone};

actions!(
    code_view,
    [
        /// ⌘F inside a code pane: its own find box instead of the find row.
        FindInPane,
        /// Tab in a code view, editable or not: on to the next control, as CodeMirror's
        /// `basicSetup` leaves Tab to the browser.
        FocusNext,
        /// Shift-Tab in a code view: back to the previous control.
        FocusPrevious,
        /// ⌘/ in an editable code view: `toggleComment` of CodeMirror's default keymap.
        ToggleComment
    ]
);

/// The key context of a code view, and of a pane that owns a find box.
pub const CONTEXT: &str = "CodeView";

/// Added to `CONTEXT` on the code view itself, not on a pane around it that owns a find
/// box (whose own field keeps Tab as any field does).
const TEXT: &str = "CodeText";

/// Added on an editable code view, for the keys only an editor has.
pub const EDITABLE: &str = "CodeEditor";

/// The key context of a read-only code view: `CONTEXT` and `TEXT`.
const VIEWER_CONTEXT: &str = "CodeView CodeText";

/// The key context of an editable code view: `CONTEXT`, `TEXT` and `EDITABLE`.
const EDITOR_CONTEXT: &str = "CodeView CodeText CodeEditor";

/// Marking more matches than this would cost more than it tells the reader.
pub const MAX_FIND_MATCHES: usize = 5000;

/// ⌘F in a code view (ARCHITECTURE.md §6): deeper than the window's `Find`, which is
/// bound with `!CodeView`. An editor with its own search panel takes the key first.
///
/// Tab and Shift-Tab (in every code view) and ⌘/ (in an editable one) are bound on the
/// editor's own `Input` context, at the depth of gpui-base's Tab (indent): bound after
/// it, they take precedence there (`Keymap::bindings_for_input`).
pub fn bindings(cx: &App) -> Vec<KeyBinding> {
    let bind = |keys: &str, action: Box<dyn gpui::Action>, context: &str| {
        let predicate = Some(Rc::new(
            KeyBindingContextPredicate::parse(context).expect("a valid key context"),
        ));
        KeyBinding::load(keys, action, predicate, false, None, cx).expect("a valid keystroke")
    };
    let in_view = format!("{TEXT} > Input");
    let in_editor = format!("{EDITABLE} > Input");
    vec![
        bind("secondary-f", Box::new(FindInPane), CONTEXT),
        bind("tab", Box::new(FocusNext), &in_view),
        bind("shift-tab", Box::new(FocusPrevious), &in_view),
        bind("secondary-/", Box::new(ToggleComment), &in_editor),
    ]
}

/// The comment of a language as CodeMirror's language packages give it: JavaScript a
/// line comment, HTML and XML a block one; JSON, CSS (no language loaded), plain text
/// and HTTP messages none, where ⌘/ does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommentTokens {
    Line(&'static str),
    Block(&'static str, &'static str),
}

fn comment_tokens(language: BodyLanguage) -> Option<CommentTokens> {
    match language {
        BodyLanguage::Javascript => Some(CommentTokens::Line("//")),
        BodyLanguage::Html | BodyLanguage::Xml => Some(CommentTokens::Block("<!--", "-->")),
        _ => None,
    }
}

/// One edit of the text: the byte range it replaces and what goes there.
type TextEdit = (Range<usize>, String);

/// The lines a selection touches: from the start of its first line to the end of its last.
/// A selection ending at the start of a line leaves that line out, as CodeMirror does.
fn line_block(text: &str, selection: &Range<usize>) -> Range<usize> {
    let start = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
    let mut end_at = selection.end;
    if selection.end > selection.start && text[..selection.end].ends_with('\n') {
        end_at -= 1;
    }
    let end = text[end_at..].find('\n').map_or(text.len(), |i| end_at + i);
    start..end.max(start)
}

/// `toggleLineComment`: with every non-blank line of the selection commented, the token
/// (and one space after it) goes; otherwise the token and a space go in at the smallest
/// indentation of those lines.
fn toggle_line_comment(text: &str, selection: &Range<usize>, token: &str) -> Vec<TextEdit> {
    let block = line_block(text, selection);
    let mut lines = Vec::new();
    let mut at = block.start;
    for line in text[block.clone()].split('\n') {
        lines.push((at, line));
        at += line.len() + 1;
    }
    let filled: Vec<(usize, &str)> = lines
        .iter()
        .copied()
        .filter(|(_, line)| !line.trim().is_empty())
        .collect();
    // A single blank line takes a comment too.
    let filled = if filled.is_empty() {
        lines[..1].to_vec()
    } else {
        filled
    };
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let commented = filled
        .iter()
        .all(|(_, line)| line[indent(line)..].starts_with(token));
    if commented && !filled.iter().all(|(_, line)| line.trim().is_empty()) {
        filled
            .iter()
            .map(|(start, line)| {
                let from = start + indent(line);
                let rest = &line[indent(line) + token.len()..];
                let len = token.len() + usize::from(rest.starts_with(' '));
                (from..from + len, String::new())
            })
            .collect()
    } else {
        let column = filled
            .iter()
            .map(|(_, line)| indent(line))
            .min()
            .unwrap_or(0);
        filled
            .iter()
            .map(|(start, _)| (start + column..start + column, format!("{token} ")))
            .collect()
    }
}

/// `toggleBlockCommentByLine`: the selection's lines inside one block comment, or out of
/// the one they are in.
fn toggle_block_comment(
    text: &str,
    selection: &Range<usize>,
    open: &str,
    close: &str,
) -> Vec<TextEdit> {
    let block = line_block(text, selection);
    let inner = &text[block.clone()];
    let lead = inner.len() - inner.trim_start().len();
    let trail = inner.len() - inner.trim_end().len();
    let (from, to) = (block.start + lead, block.end - trail);
    if from >= to {
        return Vec::new();
    }
    let body = &text[from..to];
    if body.len() >= open.len() + close.len() && body.starts_with(open) && body.ends_with(close) {
        let open_len = open.len() + usize::from(body[open.len()..].starts_with(' '));
        let before_close = &body[..body.len() - close.len()];
        let close_len =
            close.len() + usize::from(before_close.len() > open_len && before_close.ends_with(' '));
        vec![
            (from..from + open_len, String::new()),
            (to - close_len..to, String::new()),
        ]
    } else {
        vec![
            (from..from, format!("{open} ")),
            (to..to, format!(" {close}")),
        ]
    }
}

/// Where `offset` lands once `edits` (in order, not overlapping) are made; an offset
/// inside a removed range goes to its start, one at an insertion stays before it unless
/// `after` asks to follow it.
fn map_offset(offset: usize, edits: &[TextEdit], after: bool) -> usize {
    let mut shift: isize = 0;
    for (range, text) in edits {
        let grows = text.len() as isize - range.len() as isize;
        if range.end < offset || (range.end == offset && (after || !range.is_empty())) {
            shift += grows;
        } else if range.start < offset {
            shift -= (offset - range.start) as isize;
        }
    }
    (offset as isize + shift).max(0) as usize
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
    /// Escape goes on to the window once the editor has nothing of its own to close,
    /// as from any other field: out of the editor first, then out of the view. Without
    /// it a code editor keeps Escape (App.tsx).
    pub passes_escape: bool,
}

impl Default for CodeViewOptions {
    fn default() -> Self {
        Self {
            language: BodyLanguage::Text,
            editable: false,
            wrap: true,
            owns_find: false,
            passes_escape: false,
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
    /// An editable view's HTTP message colours. An editor is never made again for another
    /// language, which would take the keyboard, the cursor and the undo history from
    /// the user typing (CodeMirror switches the language in place); and only one
    /// highlighter factory can be installed, so HTTP is painted as decorations there.
    http_marks: TextDecorationCollection,
    /// The editor has had its first text: later texts go in as edits that can be undone.
    loaded: bool,
    http_colors: Rc<Cell<HttpColors>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CodeViewEvent> for CodeView {}

impl CodeView {
    pub fn new(options: CodeViewOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        register_languages();
        let http_colors = Rc::new(Cell::new(HttpColors::of(cx.tokens())));
        let editor = Self::build_editor(options, &http_colors, window, cx);
        let [find_marks, marks, http_marks] = Self::collections(&editor, cx);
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
            http_marks,
            loaded: false,
            http_colors,
            _subscriptions: Vec::new(),
        };
        view.subscribe(window, cx);
        view
    }

    fn collections(
        editor: &Entity<EditorState>,
        cx: &mut Context<Self>,
    ) -> [TextDecorationCollection; 3] {
        editor.update(cx, |state, cx| {
            [(); 3].map(|_| state.create_decorations_collection(Vec::new(), cx))
        })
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
            if options.language == BodyLanguage::Http && !options.editable {
                state.set_highlighter_factory(http_highlighter_factory(http_colors), cx);
            }
            state.set_readonly(!options.editable, cx);
            state.set_fold_placeholder_renderer(Some(fold_placeholder(cx.tokens())), cx);
            state
        })
    }

    fn subscribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor_focus = self.editor.focus_handle(cx);
        self._subscriptions = vec![
            cx.on_focus_in(&editor_focus, window, Self::onto_the_editor),
            cx.subscribe_in(
                &self.editor,
                window,
                |this, editor, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) && this.options.editable {
                        let text = editor.read(cx).value().to_string();
                        // The owner's own text, put in by `set_content`, is no edit.
                        if text == this.value {
                            return;
                        }
                        this.value = text.clone();
                        this.refind(cx);
                        this.paint_http(cx);
                        cx.emit(CodeViewEvent::Changed(text));
                    }
                },
            ),
            // The find marks and the HTTP colours are the theme's.
            cx.observe_global::<AppTheme>(|this, cx| {
                this.http_colors.set(HttpColors::of(cx.tokens()));
                this.paint_find_marks(cx);
                this.paint_http(cx);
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
        let language_changed = language != self.options.language;
        if language_changed {
            let was_http = self.options.language == BodyLanguage::Http;
            self.options.language = language;
            if !self.options.editable && (was_http || language == BodyLanguage::Http) {
                // A viewer's HTTP highlighter is installed when the editor is made, so a
                // change to or from it makes the editor again.
                self.editor = Self::build_editor(self.options, &self.http_colors, window, cx);
                let [find_marks, marks, http_marks] = Self::collections(&self.editor, cx);
                self.find_marks = find_marks;
                self.marks = marks;
                self.http_marks = http_marks;
                self.subscribe(window, cx);
                self.value.clear();
                self.loaded = false;
            } else {
                self.editor.update(cx, |state, cx| {
                    state.set_highlighter(language_name(language), cx)
                });
            }
        }
        let changed = self.editor.read(cx).value().as_ref() != value;
        if changed {
            let current = self.editor.read(cx).value().to_string();
            // Read by the change it causes: the owner's text is no edit of the user's.
            self.value = value.to_string();
            if self.options.editable && self.loaded {
                // An ordinary change, as CodeMirror's dispatch is: ⌘Z takes it back, and
                // the cursor and the scroll stay where they were.
                let edit = minimal_edit(&current, value);
                self.editor
                    .update(cx, |state, cx| apply_edits(state, &[edit], window, cx));
            } else {
                let text = value.to_string();
                self.editor
                    .update(cx, |state, cx| state.set_value(text, window, cx));
            }
        }
        self.loaded = true;
        if changed || self.value != value {
            self.value = value.to_string();
            self.refind(cx);
        }
        if changed || language_changed {
            self.paint_http(cx);
        }
    }

    /// An editable HTTP message, coloured as the viewer's highlighter colours it.
    fn paint_http(&self, cx: &mut App) {
        if !(self.options.editable && self.options.language == BodyLanguage::Http) {
            self.http_marks.clear(cx);
            return;
        }
        let colors = self.http_colors.get();
        let marks = tokenize(&self.value)
            .iter()
            .map(|token| TextDecoration::new(token.range.clone(), colors.style(token)))
            .collect();
        self.http_marks.set(marks, cx);
    }

    fn focus_next(&mut self, _: &FocusNext, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(window, cx, Window::focus_next);
    }

    fn focus_previous(&mut self, _: &FocusPrevious, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(window, cx, Window::focus_prev);
    }

    /// One tab stop on, past the editor's own fold buttons: gpui-component draws them as
    /// buttons, which are tab stops, where CodeMirror's fold markers are not focusable.
    fn leave(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        step: fn(&mut Window, &mut App),
    ) {
        let editor = self.editor.focus_handle(cx);
        // Bounded: a window whose only stops are this editor's comes back to it.
        for _ in 0..256 {
            step(window, cx);
            if editor.is_focused(window) || !editor.contains_focused(window, cx) {
                return;
            }
        }
    }

    /// Shift-Tab from the control after the view lands on its last fold button first:
    /// the keyboard goes to the editor instead, as it would in CodeMirror.
    fn onto_the_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.focus_handle(cx);
        if !editor.is_focused(window) && editor.contains_focused(window, cx) {
            window.focus(&editor, cx);
        }
    }

    /// `toggleComment`: a line comment where the language has one, else a block comment
    /// around the lines; nothing in a language without comments.
    fn toggle_comment(&mut self, _: &ToggleComment, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tokens) = comment_tokens(self.options.language) else {
            return;
        };
        self.editor.update(cx, |state, cx| {
            let text = state.value().to_string();
            let selection = state.selected_range();
            let edits = match tokens {
                CommentTokens::Line(token) => toggle_line_comment(&text, &selection, token),
                CommentTokens::Block(open, close) => {
                    toggle_block_comment(&text, &selection, open, close)
                }
            };
            apply_edits(state, &edits, window, cx);
        });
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
    /// editor uses Escape itself (App.tsx), so it goes no further, unless its owner
    /// asked for it (`passes_escape`).
    fn back(&mut self, _: &Back, _: &mut Window, cx: &mut Context<Self>) {
        if self.options.passes_escape {
            cx.propagate();
        }
    }
}

/// The one edit that turns `old` into `new`: what lies between their common start and
/// their common end.
fn minimal_edit(old: &str, new: &str) -> TextEdit {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let room = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    (
        prefix..old.len() - suffix,
        new[prefix..new.len() - suffix].to_string(),
    )
}

/// Makes `edits` (in order, not overlapping) as one change the user can undo, the way
/// typing would, but without what typing adds (closing brackets, completion). The
/// selection follows the edits and the scroll position stays.
fn apply_edits(
    state: &mut EditorState,
    edits: &[TextEdit],
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let (Some(first), Some(last)) = (edits.first(), edits.last()) else {
        return;
    };
    let text = state.value().to_string();
    let span = first.0.start..last.0.end;
    let mut replacement = String::new();
    let mut at = span.start;
    for (range, insert) in edits {
        replacement.push_str(&text[at..range.start]);
        replacement.push_str(insert);
        at = range.end;
    }
    let selection = state.selected_range();
    let reversed = state.is_selection_reversed();
    let scroll = state.scroll_y_f64();
    let after = if selection.is_empty() {
        map_offset(selection.start, edits, false)..map_offset(selection.start, edits, false)
    } else {
        map_offset(selection.start, edits, false)..map_offset(selection.end, edits, true)
    };
    state.set_selected_range(span, cx);
    state.replace(replacement, window, cx);
    state.set_selected_range_with_direction(after, reversed, cx);
    state.set_scroll_y_f64(scroll, cx);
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
            .key_context(if self.options.editable {
                EDITOR_CONTEXT
            } else {
                VIEWER_CONTEXT
            })
            .on_action(cx.listener(Self::back))
            // CodeMirror's `basicSetup` binds no Tab: it leaves a viewer as an editor.
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_previous))
            .when(self.options.editable, |this| {
                this.on_action(cx.listener(Self::toggle_comment))
            })
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(reveal(
                &self.editor.focus_handle(cx),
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
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reroute_logic::http_message::TokenKind;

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

    // ------------------------------------------------------------ comments and edits

    fn apply(text: &str, edits: &[TextEdit]) -> String {
        let mut out = text.to_string();
        for (range, insert) in edits.iter().rev() {
            out.replace_range(range.clone(), insert);
        }
        out
    }

    #[test]
    fn a_line_comment_goes_in_at_the_smallest_indent_and_comes_out_again() {
        let text = "function f() {\n  let a = 1;\n\n    a += 1;\n}\n";
        let start = text.find("  let").unwrap();
        let end = text.find("}\n").unwrap();
        let edits = toggle_line_comment(text, &(start..end), "//");
        let commented = apply(text, &edits);
        assert_eq!(
            commented,
            "function f() {\n  // let a = 1;\n\n  //   a += 1;\n}\n"
        );
        // The same lines again: the comments go, with the space after them.
        let end = commented.find("}\n").unwrap();
        let back = apply(
            &commented,
            &toggle_line_comment(&commented, &(start..end), "//"),
        );
        assert_eq!(back, text);
        // A cursor alone comments its line.
        let at = text.find("let").unwrap();
        assert_eq!(
            apply(text, &toggle_line_comment(text, &(at..at), "//")),
            "function f() {\n  // let a = 1;\n\n    a += 1;\n}\n"
        );
    }

    #[test]
    fn a_block_comment_wraps_the_lines_and_unwraps_them() {
        let text = "<a>\n  <b/>\n</a>\n";
        let at = text.find("<b").unwrap();
        let commented = apply(text, &toggle_block_comment(text, &(at..at), "<!--", "-->"));
        assert_eq!(commented, "<a>\n  <!-- <b/> -->\n</a>\n");
        let at = commented.find("<b").unwrap();
        let back = apply(
            &commented,
            &toggle_block_comment(&commented, &(at..at), "<!--", "-->"),
        );
        assert_eq!(back, text);
    }

    #[test]
    fn languages_without_comments_have_no_tokens() {
        assert_eq!(comment_tokens(BodyLanguage::Json), None);
        assert_eq!(comment_tokens(BodyLanguage::Http), None);
        assert_eq!(
            comment_tokens(BodyLanguage::Javascript),
            Some(CommentTokens::Line("//"))
        );
    }

    #[test]
    fn the_minimal_edit_is_what_differs_between_common_ends() {
        assert_eq!(minimal_edit("abcdef", "abXYef"), (2..4, "XY".to_string()));
        assert_eq!(minimal_edit("aaa", "aaaa"), (3..3, "a".to_string()));
        assert_eq!(minimal_edit("é1", "é2"), (2..3, "2".to_string()));
        assert_eq!(minimal_edit("same", "same"), (4..4, String::new()));
        let edits = [(2..4, "XYZ".to_string())];
        assert_eq!(map_offset(1, &edits, false), 1);
        assert_eq!(map_offset(3, &edits, false), 2);
        assert_eq!(map_offset(5, &edits, false), 6);
        let insert = [(2..2, "// ".to_string())];
        assert_eq!(map_offset(2, &insert, false), 2);
        assert_eq!(map_offset(2, &insert, true), 5);
    }

    // ------------------------------------------------------------ the editable view

    use gpui::{FocusHandle, TestAppContext, VisualTestContext};

    struct Harness {
        before: FocusHandle,
        after: FocusHandle,
        code: Entity<CodeView>,
        /// Escapes that reached the window.
        backs: usize,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .on_action(cx.listener(|this, _: &Back, _, _| this.backs += 1))
                .size_full()
                .flex()
                .flex_col()
                .child(div().id("before").track_focus(&self.before).h(px(20.)))
                .child(
                    div()
                        .debug_selector(|| "code".into())
                        .h(px(300.))
                        .child(self.code.clone()),
                )
                .child(div().id("after").track_focus(&self.after).h(px(20.)))
        }
    }

    fn view<'a>(
        cx: &'a mut TestAppContext,
        options: CodeViewOptions,
        text: &str,
    ) -> (Entity<Harness>, Entity<CodeView>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let text = text.to_string();
        // Under gpui-component's Root, as main.rs opens the window: Tab is bound there.
        let mut made = None;
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let code = cx.new(|cx| CodeView::new(options, window, cx));
            code.update(cx, |code, cx| {
                code.set_content(&text, options.language, window, cx)
            });
            let harness = cx.new(|cx| Harness {
                before: cx.focus_handle().tab_stop(true),
                after: cx.focus_handle().tab_stop(true),
                code,
                backs: 0,
            });
            made = Some(harness.clone());
            gpui_component::Root::new(harness, window, cx)
        });
        let harness = made.expect("made with the window");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let code = harness.read_with(cx, |harness, _| harness.code.clone());
        (harness, code, cx)
    }

    fn editable(language: BodyLanguage) -> CodeViewOptions {
        CodeViewOptions {
            language,
            editable: true,
            wrap: false,
            owns_find: false,
            passes_escape: false,
        }
    }

    fn value(code: &Entity<CodeView>, cx: &mut VisualTestContext) -> String {
        code.read_with(cx, |code, cx| code.editor.read(cx).value().to_string())
    }

    fn focus_editor(code: &Entity<CodeView>, cx: &mut VisualTestContext) {
        code.update_in(cx, |code, window, cx| {
            let handle = code.editor.focus_handle(cx);
            window.focus(&handle, cx);
        });
        cx.run_until_parked();
    }

    fn editor_focused(code: &Entity<CodeView>, cx: &mut VisualTestContext) -> bool {
        code.update_in(cx, |code, window, cx| {
            code.editor.focus_handle(cx).is_focused(window)
        })
    }

    #[gpui::test]
    fn the_language_turns_to_http_and_back_under_the_user_typing(cx: &mut TestAppContext) {
        let (_, code, cx) = view(cx, editable(BodyLanguage::Json), "{}");
        let editor = code.read_with(cx, |code, _| code.editor.entity_id());
        let heard: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let log = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(&code, move |_, event: &CodeViewEvent, _| {
                let CodeViewEvent::Changed(text) = event;
                log.borrow_mut().push(text.clone());
            })
            .detach()
        });
        focus_editor(&code, cx);
        code.update(cx, |code, cx| {
            code.editor
                .update(cx, |state, cx| state.set_selected_range(0..2, cx))
        });

        // Typing turns the text into an HTTP message; the owner says so, as the mock's
        // file card does from its detection.
        cx.simulate_input("HTTP/1.1 200 OK\n\n");
        let text = value(&code, cx);
        code.update_in(cx, |code, window, cx| {
            code.set_content(&text, BodyLanguage::Http, window, cx)
        });
        cx.run_until_parked();
        assert!(code.read_with(cx, |code, cx| !code.http_marks.get_ranges(cx).is_empty()));
        cx.simulate_input("x");
        // And back to JSON.
        let text = value(&code, cx);
        code.update_in(cx, |code, window, cx| {
            code.set_content(&text, BodyLanguage::Json, window, cx)
        });
        cx.run_until_parked();
        cx.simulate_input("y");
        cx.run_until_parked();

        assert_eq!(
            code.read_with(cx, |code, _| code.editor.entity_id()),
            editor
        );
        assert!(editor_focused(&code, cx));
        assert_eq!(value(&code, cx), "HTTP/1.1 200 OK\n\nxy");
        // The owner's calls are not edits of the user's.
        assert_eq!(
            heard.borrow().last().map(String::as_str),
            Some("HTTP/1.1 200 OK\n\nxy")
        );
        // The HTTP colours went with the language.
        assert!(code.read_with(cx, |code, cx| code.http_marks.get_ranges(cx).is_empty()));

        cx.simulate_keystrokes("cmd-z");
        cx.run_until_parked();
        assert_ne!(value(&code, cx), "HTTP/1.1 200 OK\n\nxy");
        for _ in 0..10 {
            cx.simulate_keystrokes("cmd-z");
        }
        cx.run_until_parked();
        assert_eq!(value(&code, cx), "{}");
    }

    #[gpui::test]
    fn a_new_text_from_the_owner_can_be_undone_and_keeps_the_cursor(cx: &mut TestAppContext) {
        let text = "line 1\nline 2\nline 3\n";
        let (_, code, cx) = view(cx, editable(BodyLanguage::Text), text);
        focus_editor(&code, cx);
        // First text: nothing to undo.
        cx.simulate_keystrokes("cmd-z");
        cx.run_until_parked();
        assert_eq!(value(&code, cx), text);

        code.update(cx, |code, cx| {
            code.editor
                .update(cx, |state, cx| state.set_selected_range(18..18, cx))
        });
        // The owner puts in a new text (Discard, Format, a rule changed elsewhere).
        code.update_in(cx, |code, window, cx| {
            code.set_content("LINE 1\nline 2\nline 3\n", BodyLanguage::Text, window, cx)
        });
        cx.run_until_parked();
        assert_eq!(value(&code, cx), "LINE 1\nline 2\nline 3\n");
        let cursor = code.read_with(cx, |code, cx| code.editor.read(cx).selected_range());
        assert_eq!(cursor, 18..18);

        cx.simulate_keystrokes("cmd-z");
        cx.run_until_parked();
        assert_eq!(value(&code, cx), text);
    }

    #[gpui::test]
    fn tab_leaves_an_editor_and_toggle_comment_works(cx: &mut TestAppContext) {
        let (harness, code, cx) = view(cx, editable(BodyLanguage::Javascript), "a\n");
        focus_editor(&code, cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(value(&code, cx), "a\n");
        assert!(harness.update_in(cx, |harness, window, _| harness.after.is_focused(window)));

        focus_editor(&code, cx);
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        assert_eq!(value(&code, cx), "a\n");
        assert!(harness.update_in(cx, |harness, window, _| harness.before.is_focused(window)));

        // ⌘/ comments the line, and again takes the comment away; one ⌘Z each.
        focus_editor(&code, cx);
        cx.simulate_keystrokes("cmd-/");
        cx.run_until_parked();
        assert_eq!(value(&code, cx), "// a\n");
        cx.simulate_keystrokes("cmd-/");
        cx.run_until_parked();
        assert_eq!(value(&code, cx), "a\n");
        cx.simulate_keystrokes("cmd-z");
        cx.run_until_parked();
        assert_eq!(value(&code, cx), "// a\n");
    }

    #[gpui::test]
    fn a_viewer_is_made_again_for_http_as_before(cx: &mut TestAppContext) {
        let (_, code, cx) = view(cx, CodeViewOptions::default(), "{}");
        let before = code.read_with(cx, |code, _| code.editor.entity_id());
        code.update_in(cx, |code, window, cx| {
            code.set_content("HTTP/1.1 200 OK\n\n", BodyLanguage::Http, window, cx)
        });
        cx.run_until_parked();
        assert_ne!(
            code.read_with(cx, |code, _| code.editor.entity_id()),
            before
        );
        assert_eq!(value(&code, cx), "HTTP/1.1 200 OK\n\n");
    }

    fn focused(harness: &Entity<Harness>, cx: &mut VisualTestContext) -> [bool; 2] {
        harness.update_in(cx, |harness, window, _| {
            [
                harness.before.is_focused(window),
                harness.after.is_focused(window),
            ]
        })
    }

    /// One view per test: the keys are bound once per app, as in main.rs.
    #[gpui::test]
    fn tab_leaves_a_viewer_and_escape_stays_in_it(cx: &mut TestAppContext) {
        a_viewer_lets_tab_go_and_keeps_escape(cx, CodeViewOptions::default());
    }

    #[gpui::test]
    fn tab_leaves_a_viewer_whose_owner_has_a_find_box(cx: &mut TestAppContext) {
        a_viewer_lets_tab_go_and_keeps_escape(
            cx,
            CodeViewOptions {
                owns_find: true,
                ..Default::default()
            },
        );
    }

    /// JSON folds: the fold button of the line with the cursor is drawn, and it is a
    /// gpui-component button, a tab stop of its own.
    #[gpui::test]
    fn tab_passes_the_fold_buttons_of_a_viewer(cx: &mut TestAppContext) {
        a_viewer_lets_tab_go_and_keeps_escape(
            cx,
            CodeViewOptions {
                language: BodyLanguage::Json,
                owns_find: true,
                ..Default::default()
            },
        );
    }

    fn a_viewer_lets_tab_go_and_keeps_escape(cx: &mut TestAppContext, options: CodeViewOptions) {
        let text = "{\n  \"a\": 1\n}";
        let (harness, code, cx) = view(cx, options, text);
        focus_editor(&code, cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(focused(&harness, cx), [false, true]);

        // And back: onto the editor, not onto a fold button.
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        assert!(editor_focused(&code, cx));

        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        assert_eq!(focused(&harness, cx), [true, false]);
        assert_eq!(value(&code, cx), text);

        // App.tsx: "A code editor uses Escape itself", a viewer as an editor.
        focus_editor(&code, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(editor_focused(&code, cx));
        assert_eq!(harness.read_with(cx, |harness, _| harness.backs), 0);
    }

    #[gpui::test]
    fn escape_stays_in_an_editor_too(cx: &mut TestAppContext) {
        let (harness, code, cx) = view(cx, editable(BodyLanguage::Text), "a");
        focus_editor(&code, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(editor_focused(&code, cx));
        assert_eq!(harness.read_with(cx, |harness, _| harness.backs), 0);
    }

    #[gpui::test]
    fn escape_goes_on_to_the_window_when_the_owner_asks(cx: &mut TestAppContext) {
        let options = CodeViewOptions {
            passes_escape: true,
            ..editable(BodyLanguage::Text)
        };
        let (harness, code, cx) = view(cx, options, "a");
        focus_editor(&code, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(harness.read_with(cx, |harness, _| harness.backs), 1);
    }
}
