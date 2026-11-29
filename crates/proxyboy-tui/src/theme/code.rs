//! The code view's colours. Ported from `crates/proxyboy-app/src/theme/code.rs`, which
//! came from `src/lib/codeTheme.ts`. The decisions are the same data: which token each
//! syntax role takes. Syntax follows the same few rules as the JSON tree: keys muted,
//! strings in the text colour, numbers, booleans, null and keywords in wire, comments
//! faint. The code view (WP8) asks `CodeTheme::style(capture)` for each
//! tree-sitter-highlight capture; one theme serves every language, so JSON's own rules
//! (every property name a key, brackets and commas muted) hold in the others too.

use ratatui::style::{Modifier, Style};

use super::Theme;

/// The tokens the editor draws from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeToken {
    Fg,
    Faint,
    Muted,
    Wire,
    Err,
}

/// The highlight tags `syntax` and `jsonSyntax` of codeTheme.ts style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntaxTag {
    Comment,
    String,
    SpecialString,
    AttributeValue,
    Number,
    Bool,
    Null,
    Atom,
    Keyword,
    SelfValue,
    TagName,
    Regexp,
    Escape,
    /// `t.definition(t.propertyName)`: the key of an object literal.
    DefinitionPropertyName,
    AttributeName,
    AngleBracket,
    ProcessingInstruction,
    DocumentMeta,
    Invalid,
    /// `t.propertyName` as such: only JSON styles it.
    PropertyName,
    SquareBracket,
    Brace,
    Separator,
}

/// The token a tag is drawn in; None leaves it in the editor's text colour. `json` is
/// the JSON language's own rule set, which sits on top of the general one.
pub fn syntax_token(tag: SyntaxTag, json: bool) -> Option<CodeToken> {
    use SyntaxTag::*;
    if json {
        if let PropertyName | SquareBracket | Brace | Separator = tag {
            return Some(CodeToken::Muted);
        }
    }
    match tag {
        Comment => Some(CodeToken::Faint),
        String | SpecialString | AttributeValue => Some(CodeToken::Fg),
        Number | Bool | Null | Atom | Keyword | SelfValue | TagName | Regexp | Escape => {
            Some(CodeToken::Wire)
        }
        DefinitionPropertyName | AttributeName => Some(CodeToken::Muted),
        AngleBracket | ProcessingInstruction | DocumentMeta => Some(CodeToken::Faint),
        Invalid => Some(CodeToken::Err),
        PropertyName | SquareBracket | Brace | Separator => None,
    }
}

/// The capture names of the tree-sitter queries the app registers (JSON, HTML,
/// JavaScript, XML), by the CodeMirror tag they stand for. The list is the app's
/// `CAPTURES`; the code view resolves a dotted capture to its longest listed prefix
/// (`constant.builtin` to `constant`), as tree-sitter-highlight does.
pub const CAPTURES: [(&str, Option<SyntaxTag>); 20] = [
    ("comment", Some(SyntaxTag::Comment)),
    ("comment.doc", Some(SyntaxTag::Comment)),
    ("string", Some(SyntaxTag::String)),
    ("string.special", Some(SyntaxTag::SpecialString)),
    ("string.special.symbol", Some(SyntaxTag::SpecialString)),
    ("string.escape", Some(SyntaxTag::Escape)),
    ("string.regex", Some(SyntaxTag::Regexp)),
    ("number", Some(SyntaxTag::Number)),
    ("boolean", Some(SyntaxTag::Bool)),
    // `null` is `constant.builtin`, which falls back to this.
    ("constant", Some(SyntaxTag::Null)),
    ("keyword", Some(SyntaxTag::Keyword)),
    ("variable.special", Some(SyntaxTag::SelfValue)),
    ("tag", Some(SyntaxTag::TagName)),
    ("tag.doctype", Some(SyntaxTag::DocumentMeta)),
    ("preproc", Some(SyntaxTag::ProcessingInstruction)),
    ("attribute", Some(SyntaxTag::AttributeName)),
    ("property", Some(SyntaxTag::PropertyName)),
    // JSON's brackets and commas are plain `punctuation`; HTML's `<` and `>` are
    // brackets.
    ("punctuation", Some(SyntaxTag::Separator)),
    ("punctuation.bracket", Some(SyntaxTag::AngleBracket)),
    // Unstyled; without a rule of its own it would fall back to `punctuation`.
    ("punctuation.delimiter", None),
];

/// The code view's styles for one theme: the syntax colours by capture name and the
/// editor's own parts that have a place in a terminal (`code_colors` of the app, less
/// the panel, tooltip and completion chrome gpui-component drew).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeTheme {
    /// Plain text and whatever no capture names.
    pub text: Style,
    /// Line numbers, and the number of the line the cursor is on.
    pub gutter: Style,
    pub active_gutter: Style,
    /// The line the cursor is on, once the view has the cursor.
    pub active_line: Style,
    pub selection: Style,
    /// A fold marker (`…` with the hidden line count).
    pub fold: Style,
    /// The bracket matching the one at the cursor.
    pub bracket_match: Style,
    /// Other occurrences of the selected text.
    pub selection_match: Style,
    /// Find: every match, and the current one.
    pub search_match: Style,
    pub search_match_selected: Style,
    syntax: Vec<(&'static str, Style)>,
}

impl CodeTheme {
    pub fn for_theme(t: &Theme) -> Self {
        let token = |token: CodeToken| match token {
            CodeToken::Fg => t.fg,
            CodeToken::Faint => t.faint,
            CodeToken::Muted => t.muted,
            CodeToken::Wire => t.wire,
            CodeToken::Err => t.err,
        };
        let syntax = CAPTURES
            .iter()
            .map(|(name, tag)| {
                let colour = tag
                    .and_then(|tag| syntax_token(tag, true))
                    .map_or(t.fg, token);
                (*name, Style::new().fg(colour))
            })
            .collect();
        Self {
            text: Style::new().fg(t.fg),
            gutter: Style::new().fg(t.faint),
            active_gutter: Style::new().fg(t.muted),
            active_line: Style::new().bg(t.hover),
            selection: Style::new().bg(t.wire_bg),
            fold: Style::new().fg(t.muted).bg(t.raised),
            bracket_match: Style::new().bg(t.tint).add_modifier(Modifier::BOLD),
            selection_match: Style::new().bg(t.tint),
            search_match: Style::new().fg(t.fg).bg(t.mark_dim),
            search_match_selected: Style::new().fg(t.on_mark).bg(t.mark),
            syntax,
        }
    }

    /// The style of a capture, by its longest listed prefix (`constant.builtin` is
    /// `constant`); the text style for one nothing lists.
    pub fn style(&self, capture: &str) -> Style {
        let mut name = capture;
        loop {
            if let Some((_, style)) = self.syntax.iter().find(|(n, _)| *n == name) {
                return *style;
            }
            match name.rfind('.') {
                Some(dot) => name = &name[..dot],
                None => return self.text,
            }
        }
    }

    /// Every capture name the theme styles, in the order of `CAPTURES`, for the code
    /// view to hand tree-sitter-highlight.
    pub fn capture_names(&self) -> Vec<&'static str> {
        self.syntax.iter().map(|(name, _)| *name).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::THEMES;

    #[test]
    fn syntax_follows_the_few_rules_of_the_json_tree() {
        assert_eq!(
            syntax_token(SyntaxTag::Comment, false),
            Some(CodeToken::Faint)
        );
        assert_eq!(syntax_token(SyntaxTag::String, false), Some(CodeToken::Fg));
        for tag in [
            SyntaxTag::Number,
            SyntaxTag::Bool,
            SyntaxTag::Null,
            SyntaxTag::Keyword,
        ] {
            assert_eq!(syntax_token(tag, false), Some(CodeToken::Wire));
        }
        assert_eq!(
            syntax_token(SyntaxTag::DefinitionPropertyName, false),
            Some(CodeToken::Muted)
        );
        assert_eq!(
            syntax_token(SyntaxTag::Invalid, false),
            Some(CodeToken::Err)
        );
    }

    #[test]
    fn in_json_every_property_name_is_a_key_and_the_brackets_step_back() {
        for tag in [
            SyntaxTag::PropertyName,
            SyntaxTag::SquareBracket,
            SyntaxTag::Brace,
            SyntaxTag::Separator,
        ] {
            assert_eq!(syntax_token(tag, true), Some(CodeToken::Muted));
            assert_eq!(syntax_token(tag, false), None);
        }
        assert_eq!(syntax_token(SyntaxTag::Number, true), Some(CodeToken::Wire));
    }

    #[test]
    fn the_code_theme_colours_captures_as_the_json_tree() {
        for info in &THEMES {
            let t = Theme::of(info.id);
            let code = CodeTheme::for_theme(&t);
            assert_eq!(code.style("property").fg, Some(t.muted));
            assert_eq!(code.style("string").fg, Some(t.fg));
            assert_eq!(code.style("number").fg, Some(t.wire));
            assert_eq!(code.style("constant.builtin").fg, Some(t.wire));
            assert_eq!(code.style("comment").fg, Some(t.faint));
            assert_eq!(code.style("punctuation").fg, Some(t.muted));
            // Unstyled on purpose: the text colour, not punctuation's.
            assert_eq!(code.style("punctuation.delimiter").fg, Some(t.fg));
            assert_eq!(code.style("nothing.here").fg, Some(t.fg));
            assert_eq!(code.search_match_selected.bg, Some(t.mark));
        }
    }
}
