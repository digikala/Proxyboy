//! `crates/reroute-app/src/views/code_view.rs` (`src/components/CodeView.tsx`) as the
//! inspector uses it: a read-only view of a body or a raw message, with line numbers,
//! soft wrap (the app's `CodeViewOptions` wraps by default and the inspector keeps it)
//! and the matches of the pane's own find box marked, the current one brought to the
//! middle of the view.
//!
//! Own scrolling on `Paragraph` (PLAN.md section 2): the text is kept once with the byte
//! offset of every line; a draw lays out only the rows in view, so a body of megabytes
//! costs what the screen shows. The scroll position is a line and a row inside it (a
//! wrapped line takes several rows).
//!
//! Colours: JSON, HTML, JavaScript and XML through tree-sitter with the grammars and
//! queries of the app's code view (JSON with the app's own query, its keys first; HTML
//! and JavaScript as gpui-component bundles them; XML from `tree-sitter-xml`), painted by
//! `theme::code`. tree-sitter-highlight is not in the lockfile: the query loop it would
//! run is `paint` below, the inner capture over the outer one and the first pattern over
//! later ones, as tree-sitter-highlight resolves them. The HTTP message of the raw views
//! is `reroute_logic::http_message::tokenize`, as in the app. CSS and plain text have no
//! colours, as in the app.
//!
//! A body up to `WHOLE` bytes is highlighted once, whole. A larger one is highlighted
//! around what is in view (`MARGIN` bytes either side), again when the view leaves that
//! window. Measured once on this Mac (release build) with a 5 MB JSON body, 7.7 MB once
//! pretty-printed: the whole text takes 535 ms to parse and query (3.6 s in a debug
//! build), a 64 KB window 4 ms (30 ms); pretty-printing it, done once per flow when the
//! detail arrives, 83 ms. The test `a_5_mb_body_draws_quickly` keeps the draw under
//! 100 ms.
//!
//! Esc in a code view goes nowhere (App.tsx: "a code editor uses Escape itself").

use std::ops::Range;
use std::rc::Rc;
use std::sync::OnceLock;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use tree_sitter::StreamingIterator as _;
use unicode_width::UnicodeWidthChar as _;

use reroute_logic::format::BodyLanguage;
use reroute_logic::http_message::{tokenize, Token, Tone};

use crate::theme::code::CodeTheme;
use crate::theme::Theme;

/// Marking more matches than this would cost more than it tells the reader.
pub const MAX_FIND_MATCHES: usize = 5000;

/// Texts up to this size are highlighted whole, once.
pub const WHOLE: usize = 256 * 1024;

/// Above `WHOLE`, how much is highlighted either side of what is in view.
const MARGIN: usize = 24 * 1024;

/// A tab takes this many columns.
const TAB: usize = 4;

/// The rows the wheel moves.
const WHEEL: isize = 3;

// ---------------------------------------------------------------- grammars

/// JSON as the app registers it: the key of a pair captured first, so it is painted as a
/// key, not as a string.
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

/// gpui-component's `languages/html/highlights.scm`.
const HTML_HIGHLIGHTS: &str = r#"
(tag_name) @tag
(erroneous_end_tag_name) @tag.error
(doctype) @constant
(attribute_name) @attribute
(attribute_value) @string
(comment) @comment

[
  "<"
  ">"
  "</"
  "/>"
] @punctuation.bracket
"#;

/// What gpui-component's `languages/javascript/highlights.scm` has before the grammar's
/// own query (the rest differs only in captures no theme colours).
const JAVASCRIPT_EXTRA: &str = r#"
(shorthand_property_identifier) @property
(shorthand_property_identifier_pattern) @property
(private_property_identifier) @property
"#;

struct Grammar {
    language: tree_sitter::Language,
    query: tree_sitter::Query,
}

fn make(language: tree_sitter::Language, source: &str) -> Option<Grammar> {
    let query = tree_sitter::Query::new(&language, source).ok()?;
    Some(Grammar { language, query })
}

fn grammar(language: BodyLanguage) -> Option<&'static Grammar> {
    static JSON: OnceLock<Option<Grammar>> = OnceLock::new();
    static HTML: OnceLock<Option<Grammar>> = OnceLock::new();
    static JAVASCRIPT: OnceLock<Option<Grammar>> = OnceLock::new();
    static XML: OnceLock<Option<Grammar>> = OnceLock::new();
    match language {
        BodyLanguage::Json => JSON
            .get_or_init(|| make(tree_sitter_json::LANGUAGE.into(), JSON_HIGHLIGHTS))
            .as_ref(),
        BodyLanguage::Html => HTML
            .get_or_init(|| make(tree_sitter_html::LANGUAGE.into(), HTML_HIGHLIGHTS))
            .as_ref(),
        BodyLanguage::Javascript => JAVASCRIPT
            .get_or_init(|| {
                let source = format!(
                    "{JAVASCRIPT_EXTRA}{}",
                    tree_sitter_javascript::HIGHLIGHT_QUERY
                );
                make(tree_sitter_javascript::LANGUAGE.into(), &source)
            })
            .as_ref(),
        BodyLanguage::Xml => XML
            .get_or_init(|| {
                make(
                    tree_sitter_xml::LANGUAGE_XML.into(),
                    tree_sitter_xml::XML_HIGHLIGHT_QUERY,
                )
            })
            .as_ref(),
        BodyLanguage::Css | BodyLanguage::Http | BodyLanguage::Text => None,
    }
}

/// The capture of every byte of `text` (its index in the query plus one, 0 for none).
/// Inner captures paint over outer ones; of two on the same range the first pattern
/// wins, as in tree-sitter-highlight.
fn paint(grammar: &Grammar, text: &str) -> Vec<u8> {
    let mut ids = vec![0u8; text.len()];
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(&grammar.language).is_err() {
        return ids;
    }
    let Some(tree) = parser.parse(text, None) else {
        return ids;
    };
    let mut cursor = tree_sitter::QueryCursor::new();
    let mut found: Vec<(Range<usize>, usize, u8)> = Vec::new();
    let mut matches = cursor.matches(&grammar.query, tree.root_node(), text.as_bytes());
    while let Some(m) = matches.next() {
        for capture in m.captures {
            let range = capture.node.byte_range();
            if range.is_empty() {
                continue;
            }
            let id = u8::try_from(capture.index + 1).unwrap_or(0);
            found.push((range, m.pattern_index, id));
        }
    }
    // Longest first, and of equal ranges the later pattern first: what is painted last
    // wins.
    found.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| b.1.cmp(&a.1)));
    for (range, _, id) in found {
        let end = range.end.min(ids.len());
        if range.start < end {
            ids[range.start..end].fill(id);
        }
    }
    ids
}

/// The syntax style of every byte of `text` in `language`, as the view paints it (the
/// text's own style where nothing is captured); None for a language without colours.
/// The script editor colours its lines with it (WP14).
pub fn syntax_styles(text: &str, language: BodyLanguage, theme: &Theme) -> Option<Vec<Style>> {
    let grammar = grammar(language)?;
    let code = CodeTheme::for_theme(theme);
    let styles: Vec<Style> = grammar
        .query
        .capture_names()
        .iter()
        .map(|name| code.style(name))
        .collect();
    let ids = paint(grammar, text);
    Some(
        ids.into_iter()
            .map(|id| match id {
                0 => code.text,
                id => styles.get(id as usize - 1).copied().unwrap_or(code.text),
            })
            .collect(),
    )
}

/// The colours of `text` in `language` as byte ranges with their styles, the text's own
/// style left out: what the editors paint over their text through `Editor::set_ranges`
/// (a mock's file: the HTTP message's tokens or JSON, as the app's `language` picks).
/// Empty for a language without colours.
pub fn highlight_ranges(
    text: &str,
    language: BodyLanguage,
    theme: &Theme,
) -> Vec<(Range<usize>, Style)> {
    if language == BodyLanguage::Http {
        return tokenize(text)
            .iter()
            .filter(|token| token.range.start < token.range.end && token.range.end <= text.len())
            .map(|token| (token.range.clone(), http_style(token, theme)))
            .collect();
    }
    let Some(styles) = syntax_styles(text, language, theme) else {
        return Vec::new();
    };
    let plain = CodeTheme::for_theme(theme).text;
    let mut out: Vec<(Range<usize>, Style)> = Vec::new();
    let mut run: Option<(usize, Style)> = None;
    for (i, style) in styles
        .iter()
        .copied()
        .enumerate()
        .chain(std::iter::once((styles.len(), plain)))
    {
        // A run ends only on a character boundary and never takes a line break.
        let boundary = i == text.len() || text.is_char_boundary(i);
        let style = if text.as_bytes().get(i) == Some(&b'\n') {
            plain
        } else {
            style
        };
        match run {
            Some((_, s)) if s == style || !boundary => {}
            Some((at, s)) => {
                if s != plain {
                    out.push((at..i, s));
                }
                run = Some((i, style));
            }
            None => run = Some((i, style)),
        }
    }
    out
}

/// What the colours of the text are known for.
#[derive(Clone, Debug, Default)]
enum Colors {
    #[default]
    Unknown,
    /// No colours for this language.
    Plain,
    /// The captures of the bytes of `range`.
    Captures { range: Range<usize>, ids: Vec<u8> },
    /// The HTTP message's tokens, in order.
    Http(Vec<Token>),
}

// ---------------------------------------------------------------- the view

/// What the owner's find box asks for: the text and the match the user is on, which
/// counts freely up and down and is wrapped here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Find {
    query: String,
    index: isize,
}

/// One code view's state, kept in the model; `draw` lays out what is in view.
#[derive(Clone, Debug, Default)]
pub struct CodeView {
    text: Rc<str>,
    language: Option<BodyLanguage>,
    /// The byte offset of each line's start.
    lines: Vec<usize>,
    /// The first line in view and the row of it at the top (a wrapped line has several).
    pub top: usize,
    pub top_row: usize,
    /// The text's columns and the rows of the last draw.
    width: usize,
    height: usize,
    find: Option<Find>,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    /// The match to bring to the middle once the view's size is known.
    reveal: Option<usize>,
    colors: Colors,
    /// Where it was drawn, for the wheel.
    pub area: Rect,
}

impl CodeView {
    /// The text and its language. Nothing changes when neither did, so the scroll stays.
    pub fn set_content(&mut self, text: Rc<str>, language: BodyLanguage) {
        if self.language == Some(language) && (Rc::ptr_eq(&self.text, &text) || self.text == text) {
            return;
        }
        self.text = text;
        self.language = Some(language);
        self.lines = line_starts(&self.text);
        self.top = 0;
        self.top_row = 0;
        self.colors = Colors::Unknown;
        self.refind();
    }

    #[cfg(test)]
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The owner's find box: None closes it, which takes the marks away.
    pub fn set_find(&mut self, find: Option<(&str, isize)>) {
        let find = find.map(|(query, index)| Find {
            query: query.to_string(),
            index,
        });
        if find == self.find {
            return;
        }
        let same_query = match (&find, &self.find) {
            (Some(a), Some(b)) => a.query == b.query,
            _ => false,
        };
        self.find = find;
        if same_query {
            // Only the step: the matches stand.
            self.choose_current();
        } else {
            self.refind();
        }
    }

    /// Matches of the find box in the text; more than `MAX_FIND_MATCHES` counts as that
    /// many.
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// The match the user is on, 0-based, if any.
    #[cfg(test)]
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    fn refind(&mut self) {
        self.matches = match &self.find {
            Some(find) if !find.query.is_empty() => find_all(&self.text, &find.query),
            _ => Vec::new(),
        };
        self.choose_current();
    }

    fn choose_current(&mut self) {
        let count = self.matches.len();
        self.current = match &self.find {
            Some(find) if count > 0 => Some(find.index.rem_euclid(count as isize) as usize),
            _ => None,
        };
        self.reveal = self.current.map(|i| self.matches[i].start);
    }

    // ------------------------------------------------------------ lines and rows

    /// The text of line `i`, without its line break.
    fn line(&self, i: usize) -> (usize, &str) {
        let start = self.lines[i];
        let end = self
            .lines
            .get(i + 1)
            .map_or(self.text.len(), |next| next - 1);
        let mut text = &self.text[start..end.max(start)];
        if let Some(stripped) = text.strip_suffix('\r') {
            text = stripped;
        }
        (start, text)
    }

    /// The line holding byte `offset`.
    fn line_of(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
    }

    /// How many rows line `i` takes at the last width.
    fn rows_of(&self, i: usize) -> usize {
        let (_, text) = self.line(i);
        breaks(text, self.width).len()
    }

    /// Moves the top by `rows` (negative is up), within the text.
    pub fn scroll_by(&mut self, rows: isize) {
        if self.lines.is_empty() {
            return;
        }
        if rows > 0 {
            for _ in 0..rows {
                if self.top_row + 1 < self.rows_of(self.top) {
                    self.top_row += 1;
                } else if self.top + 1 < self.lines.len() {
                    self.top += 1;
                    self.top_row = 0;
                } else {
                    break;
                }
            }
        } else {
            for _ in 0..rows.unsigned_abs() {
                if self.top_row > 0 {
                    self.top_row -= 1;
                } else if self.top > 0 {
                    self.top -= 1;
                    self.top_row = self.rows_of(self.top).saturating_sub(1);
                } else {
                    break;
                }
            }
        }
        self.clamp();
    }

    pub fn scroll_to_top(&mut self) {
        self.top = 0;
        self.top_row = 0;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.top = self.lines.len();
        self.clamp();
    }

    /// Keeps the last row at the bottom at most: no scrolling past the end.
    fn clamp(&mut self) {
        if self.lines.is_empty() {
            self.top = 0;
            self.top_row = 0;
            return;
        }
        let height = self.height.max(1);
        // The highest top that still fills the view, found from the end.
        let mut line = self.lines.len() - 1;
        let mut row = self.rows_of(line);
        let mut left = height;
        loop {
            if row >= left {
                row -= left;
                break;
            }
            left -= row;
            if line == 0 {
                row = 0;
                break;
            }
            line -= 1;
            row = self.rows_of(line);
        }
        if (self.top, self.top_row) > (line, row) {
            self.top = line;
            self.top_row = row;
        }
        if self.top >= self.lines.len() {
            self.top = self.lines.len() - 1;
        }
        let rows = self.rows_of(self.top);
        if self.top_row >= rows {
            self.top_row = rows.saturating_sub(1);
        }
    }

    /// Brings byte `offset` to the middle of the view (`scrollIntoView(.., { y: 'center' })`).
    fn center_on(&mut self, offset: usize) {
        if self.lines.is_empty() {
            return;
        }
        let line = self.line_of(offset);
        let (start, text) = self.line(line);
        let row = breaks(text, self.width)
            .iter()
            .rposition(|r| r.start <= offset.saturating_sub(start))
            .unwrap_or(0);
        // Half a view up from the match's row.
        let (mut top, mut top_row) = (line, row);
        let mut up = self.height / 2;
        while up > 0 {
            if top_row > 0 {
                top_row -= 1;
            } else if top > 0 {
                top -= 1;
                top_row = self.rows_of(top).saturating_sub(1);
            } else {
                break;
            }
            up -= 1;
        }
        self.top = top;
        self.top_row = top_row;
        self.clamp();
    }

    // ------------------------------------------------------------ input

    /// The keys of a viewer: the arrows, the page keys and the vim keys of PLAN.md
    /// decision 3. True when the key was taken.
    pub fn handle_key(&mut self, key: &KeyEvent) -> bool {
        let page = self.height.max(1) as isize;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') if !ctrl => self.scroll_by(1),
            KeyCode::Up | KeyCode::Char('k') if !ctrl => self.scroll_by(-1),
            KeyCode::PageDown => self.scroll_by(page),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::Char('d') if ctrl => self.scroll_by(page / 2),
            KeyCode::Char('u') if ctrl => self.scroll_by(-page / 2),
            KeyCode::Home | KeyCode::Char('g') if !ctrl => self.scroll_to_top(),
            KeyCode::End | KeyCode::Char('G') if !ctrl => self.scroll_to_bottom(),
            _ => return false,
        }
        true
    }

    /// The wheel over the view. True when it was over it.
    pub fn handle_mouse(&mut self, mouse: &MouseEvent) -> bool {
        let at = ratatui::layout::Position::new(mouse.column, mouse.row);
        if !self.area.contains(at) {
            return false;
        }
        match mouse.kind {
            MouseEventKind::ScrollDown => self.scroll_by(WHEEL),
            MouseEventKind::ScrollUp => self.scroll_by(-WHEEL),
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------ drawing

    /// The colours of `range`, worked out if they are not known yet.
    fn ensure_colors(&mut self, range: Range<usize>) {
        let language = self.language.unwrap_or(BodyLanguage::Text);
        match &self.colors {
            Colors::Plain | Colors::Http(_) => return,
            Colors::Captures { range: known, .. }
                if known.start <= range.start && range.end <= known.end =>
            {
                return
            }
            _ => {}
        }
        if language == BodyLanguage::Http {
            self.colors = Colors::Http(tokenize(&self.text));
            return;
        }
        let Some(grammar) = grammar(language) else {
            self.colors = Colors::Plain;
            return;
        };
        let window = if self.text.len() <= WHOLE {
            0..self.text.len()
        } else {
            let start = snap_back(&self.text, range.start.saturating_sub(MARGIN));
            let end = snap_forward(&self.text, (range.end + MARGIN).min(self.text.len()));
            start..end
        };
        let ids = paint(grammar, &self.text[window.clone()]);
        self.colors = Colors::Captures { range: window, ids };
    }

    /// The style of each byte of `range`, from the syntax colours (None: the text style).
    fn byte_styles(
        &self,
        range: Range<usize>,
        styles: &[Style],
        code: &CodeTheme,
        theme: &Theme,
    ) -> Vec<Style> {
        let mut out = vec![code.text; range.len()];
        match &self.colors {
            Colors::Captures { range: known, ids } => {
                for (i, style) in out.iter_mut().enumerate() {
                    let at = range.start + i;
                    if at < known.start || at >= known.end {
                        continue;
                    }
                    let id = ids[at - known.start] as usize;
                    if id > 0 {
                        if let Some(s) = styles.get(id - 1) {
                            *style = *s;
                        }
                    }
                }
            }
            Colors::Http(tokens) => {
                let first = tokens.partition_point(|t| t.range.end <= range.start);
                for token in tokens[first..]
                    .iter()
                    .take_while(|t| t.range.start < range.end)
                {
                    let style = http_style(token, theme);
                    let from = token.range.start.max(range.start) - range.start;
                    let to = token.range.end.min(range.end) - range.start;
                    out[from..to].fill(style);
                }
            }
            Colors::Plain | Colors::Unknown => {}
        }
        // The find box's marks over the colours.
        let first = self.matches.partition_point(|m| m.end <= range.start);
        for (i, m) in self.matches[first..]
            .iter()
            .enumerate()
            .take_while(|(_, m)| m.start < range.end)
        {
            let mark = if self.current == Some(first + i) {
                code.search_match_selected
            } else {
                code.search_match
            };
            let from = m.start.max(range.start) - range.start;
            let to = m.end.min(range.end) - range.start;
            out[from..to].fill(mark);
        }
        out
    }

    pub fn draw(&mut self, f: &mut Frame, area: Rect, theme: &Theme) {
        self.area = area;
        if area.width == 0 || area.height == 0 {
            return;
        }
        let code = CodeTheme::for_theme(theme);
        let digits = self.lines.len().max(1).to_string().len();
        // The gutter: the numbers and a column of air either side.
        let gutter = digits + 2;
        self.width = (area.width as usize).saturating_sub(gutter).max(1);
        self.height = area.height as usize;
        if let Some(offset) = self.reveal.take() {
            self.center_on(offset);
        }
        self.clamp();

        // The rows in view: (line, row range in bytes, first row of its line).
        let mut rows: Vec<(usize, Range<usize>, bool)> = Vec::new();
        let (mut line, mut skip) = (self.top, self.top_row);
        while rows.len() < self.height && line < self.lines.len() {
            let (start, text) = self.line(line);
            for (i, row) in breaks(text, self.width).into_iter().enumerate().skip(skip) {
                if rows.len() == self.height {
                    break;
                }
                rows.push((line, start + row.start..start + row.end, i == 0));
            }
            skip = 0;
            line += 1;
        }
        let visible = match (rows.first(), rows.last()) {
            (Some(first), Some(last)) => first.1.start..last.1.end,
            _ => 0..0,
        };
        self.ensure_colors(visible.clone());
        let styles: Vec<Style> = match (&self.colors, self.language.and_then(grammar)) {
            (Colors::Captures { .. }, Some(grammar)) => grammar
                .query
                .capture_names()
                .iter()
                .map(|name| code.style(name))
                .collect(),
            _ => Vec::new(),
        };
        let bytes = self.byte_styles(visible.clone(), &styles, &code, theme);

        let lines: Vec<Line> = rows
            .iter()
            .map(|(line, range, first)| {
                let number = if *first {
                    format!(" {:>digits$} ", line + 1)
                } else {
                    " ".repeat(gutter)
                };
                let mut spans = vec![Span::styled(number, code.gutter)];
                let text = &self.text[range.clone()];
                let mut run = String::new();
                let mut run_style = code.text;
                let mut column = 0;
                for (i, ch) in text.char_indices() {
                    let style = bytes[range.start - visible.start + i];
                    if style != run_style && !run.is_empty() {
                        spans.push(Span::styled(std::mem::take(&mut run), run_style));
                    }
                    run_style = style;
                    let (shown, w) = shown_char(ch, column);
                    column += w;
                    run.push_str(&shown);
                }
                if !run.is_empty() {
                    spans.push(Span::styled(run, run_style));
                }
                Line::from(spans)
            })
            .collect();
        f.render_widget(Paragraph::new(lines).style(code.text), area);
    }
}

/// The style of an HTTP message's token: its tone's theme colour, as the app paints it.
fn http_style(token: &Token, theme: &Theme) -> Style {
    let colour = match token.kind.tone() {
        Tone::Wire => theme.wire,
        Tone::Warn => theme.warn,
        Tone::Err => theme.err,
        Tone::Muted => theme.muted,
        Tone::Fg => theme.fg,
    };
    let style = Style::new().fg(colour);
    if token.kind.bold() {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    }
}

/// What a character shows as at `column`, and its width: a tab to the next stop, other
/// control characters as a space.
fn shown_char(ch: char, column: usize) -> (String, usize) {
    if ch == '\t' {
        let w = TAB - column % TAB;
        return (" ".repeat(w), w);
    }
    if ch.is_control() {
        return (" ".to_string(), 1);
    }
    (ch.to_string(), ch.width().unwrap_or(0))
}

/// The rows a line takes at `width` columns, as byte ranges of the line: broken by
/// display width wherever the row is full (a code view wraps by character).
fn breaks(text: &str, width: usize) -> Vec<Range<usize>> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = 0;
    let mut column = 0;
    for (i, ch) in text.char_indices() {
        let (_, w) = shown_char(ch, column);
        if used + w > width && used > 0 {
            rows.push(start..i);
            start = i;
            used = 0;
            column = 0;
        }
        let (_, w) = shown_char(ch, column);
        used += w;
        column += w;
    }
    rows.push(start..text.len());
    rows
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(
        text.bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
            .map(|(i, _)| i + 1),
    );
    // A last line break does not start a line of its own unless text follows it.
    if starts.len() > 1 && *starts.last().unwrap_or(&0) == text.len() {
        starts.pop();
    }
    starts
}

/// The start of the line at or after `at`, if there is one before the next `MARGIN`;
/// else the character boundary at `at`.
fn snap_back(text: &str, at: usize) -> usize {
    if at == 0 {
        return 0;
    }
    match text[..at].rfind('\n') {
        Some(nl) if at - nl < MARGIN => nl + 1,
        _ => {
            let mut at = at;
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            at
        }
    }
}

fn snap_forward(text: &str, at: usize) -> usize {
    match text[at..].find('\n') {
        Some(nl) if nl < MARGIN => at + nl,
        _ => {
            let mut at = at;
            while !text.is_char_boundary(at) {
                at += 1;
            }
            at
        }
    }
}

/// Every case-insensitive occurrence of `query`, none overlapping, at most
/// `MAX_FIND_MATCHES` (the editor's search as the app runs it).
fn find_all(text: &str, query: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    if query.is_ascii() {
        let needle = query.as_bytes();
        let hay = text.as_bytes();
        let first = needle[0].to_ascii_lowercase();
        let mut i = 0;
        while i + needle.len() <= hay.len() && found.len() < MAX_FIND_MATCHES {
            if hay[i].to_ascii_lowercase() == first
                && hay[i..i + needle.len()].eq_ignore_ascii_case(needle)
            {
                found.push(i..i + needle.len());
                i += needle.len();
            } else {
                i += 1;
            }
        }
        return found;
    }
    // Lower-casing can change the length of a few characters; then nothing is marked.
    let haystack = text.to_lowercase();
    if haystack.len() != text.len() {
        return found;
    }
    let needle = query.to_lowercase();
    let mut from = 0;
    while let Some(at) = haystack[from..].find(&needle) {
        if found.len() == MAX_FIND_MATCHES {
            break;
        }
        found.push(from + at..from + at + needle.len());
        from += at + needle.len();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};

    fn view(text: &str, language: BodyLanguage) -> CodeView {
        let mut view = CodeView::default();
        view.set_content(Rc::from(text), language);
        view
    }

    #[test]
    fn lines_and_rows_by_display_width() {
        assert_eq!(line_starts("a\nbc\n"), vec![0, 2]);
        assert_eq!(line_starts("a\n\nb"), vec![0, 2, 3]);
        assert_eq!(line_starts(""), vec![0]);
        assert_eq!(breaks("abcdef", 4), vec![0..4, 4..6]);
        assert_eq!(breaks("", 4), vec![0..0]);
        assert_eq!(breaks("日本語", 4), vec![0..6, 6..9]);
        assert_eq!(breaks("\tx", 4), vec![0..1, 1..2]);
    }

    #[test]
    fn find_is_case_insensitive_and_stops_at_the_limit() {
        assert_eq!(find_all("Ab ab AB", "ab"), vec![0..2, 3..5, 6..8]);
        assert_eq!(find_all("aaaa", "aa"), vec![0..2, 2..4]);
        assert_eq!(find_all("Été été", "été"), vec![0..5, 6..11]);
        let many = "x".repeat(MAX_FIND_MATCHES + 10);
        assert_eq!(find_all(&many, "x").len(), MAX_FIND_MATCHES);
    }

    #[test]
    fn the_step_wraps_and_the_current_match_comes_to_the_middle() {
        let text: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let mut v = view(&text, BodyLanguage::Text);
        v.set_find(Some(("line 9", 0)));
        // "line 9" and "line 90".."line 99".
        assert_eq!(v.match_count(), 11);
        v.set_find(Some(("line 9", -1)));
        assert_eq!(v.current(), Some(10));
        let t = theme();
        let _ = render(40, 10, |f| v.draw(f, Rect::new(0, 0, 40, 10), &t));
        // Line 100 ("line 99") cannot sit in the middle: the view stops at the end.
        assert_eq!(v.top, 90);
        v.set_find(Some(("line 9", 0)));
        let _ = render(40, 10, |f| v.draw(f, Rect::new(0, 0, 40, 10), &t));
        assert_eq!(v.top, 4);
    }

    #[test]
    fn scrolling_stops_at_both_ends_and_wrapped_rows_count() {
        let text = format!("{}\nshort\nend", "w".repeat(25));
        let mut v = view(&text, BodyLanguage::Text);
        let t = theme();
        // 10 columns for text: the long line takes three rows.
        let _ = render(14, 2, |f| v.draw(f, Rect::new(0, 0, 14, 2), &t));
        v.scroll_by(1);
        assert_eq!((v.top, v.top_row), (0, 1));
        v.scroll_by(100);
        assert_eq!((v.top, v.top_row), (1, 0));
        v.scroll_by(-100);
        assert_eq!((v.top, v.top_row), (0, 0));
        v.scroll_to_bottom();
        assert_eq!((v.top, v.top_row), (1, 0));
    }

    #[test]
    fn json_keys_strings_and_numbers_take_their_colours() {
        let text = "{\n  \"a\": \"b\",\n  \"n\": 1\n}";
        let mut v = view(text, BodyLanguage::Json);
        let t = theme();
        let mut buffer = None;
        let _ = render(30, 4, |f| {
            v.draw(f, Rect::new(0, 0, 30, 4), &t);
            buffer = Some(f.buffer_mut().clone());
        });
        let buffer = buffer.unwrap();
        // Gutter " 1 " is three columns; line 2 is `  "a": "b",`.
        let key = &buffer[(5, 1)];
        let value = &buffer[(10, 1)];
        let number = &buffer[(10, 2)];
        assert_eq!(key.symbol(), "\"");
        assert_eq!(key.fg, t.muted);
        assert_eq!(value.fg, t.fg);
        assert_eq!(number.symbol(), "1");
        assert_eq!(number.fg, t.wire);
    }

    #[test]
    fn html_xml_and_javascript_have_grammars() {
        for language in [
            BodyLanguage::Json,
            BodyLanguage::Html,
            BodyLanguage::Javascript,
            BodyLanguage::Xml,
        ] {
            assert!(grammar(language).is_some(), "{language:?}");
        }
        assert!(grammar(BodyLanguage::Css).is_none());
        let html = "<p class=\"x\">hi</p>";
        let g = grammar(BodyLanguage::Html).unwrap();
        let ids = paint(g, html);
        let name = |at: usize| g.query.capture_names()[ids[at] as usize - 1];
        assert_eq!(name(1), "tag");
        assert_eq!(name(3), "attribute");
        assert_eq!(name(0), "punctuation.bracket");
    }

    /// A 5 MB JSON body, pretty-printed as the inspector shows it: drawing a screen of it
    /// takes a few tens of milliseconds on the TestBackend, and the find box's search too.
    /// The limit is 500 ms, not 100: a busy CI runner has taken 111 ms for one draw, and
    /// what the test is there to catch, work that grows with the whole body on every
    /// draw, takes seconds.
    #[test]
    fn a_5_mb_body_draws_quickly() {
        let item = "{\"id\": 123456, \"name\": \"a fairly ordinary product name\", \"tags\": [\"x\", \"y\"], \"ok\": true}";
        let mut body = String::from("[");
        while body.len() < 5 * 1024 * 1024 {
            body.push_str(item);
            body.push(',');
        }
        body.push_str(item);
        body.push(']');
        let pretty = reroute_logic::format::pretty_json(&body);
        let mut v = view(&pretty, BodyLanguage::Json);
        let t = theme();
        let started = std::time::Instant::now();
        let _ = render(120, 40, |f| v.draw(f, Rect::new(0, 0, 120, 40), &t));
        let first = started.elapsed();
        v.scroll_by(v.line_count() as isize / 2);
        let started = std::time::Instant::now();
        let _ = render(120, 40, |f| v.draw(f, Rect::new(0, 0, 120, 40), &t));
        let middle = started.elapsed();
        let started = std::time::Instant::now();
        v.set_find(Some(("ordinary", 3)));
        let _ = render(120, 40, |f| v.draw(f, Rect::new(0, 0, 120, 40), &t));
        let found = started.elapsed();
        assert_eq!(v.match_count(), MAX_FIND_MATCHES);
        for (what, took) in [("first", first), ("middle", middle), ("find", found)] {
            assert!(
                took.as_millis() < 500,
                "{what} draw took {} ms",
                took.as_millis()
            );
        }
    }
}
