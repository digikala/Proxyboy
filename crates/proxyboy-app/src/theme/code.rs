//! The code editor's colours. Ported from `src/lib/codeTheme.ts`, which built a
//! CodeMirror theme from the app's tokens. Here the same decisions are data: which token
//! each part of the editor and each syntax role takes. The code view (WP10) paints them
//! with gpui-component's editor. Syntax follows the same few rules as the JSON tree: keys
//! muted, strings in the text colour, numbers, booleans, null and keywords in wire,
//! comments faint.

use std::sync::Arc;

use gpui_component::highlighter::HighlightTheme;
use serde_json::{json, Map, Value};

use super::{palettes::Palette, ThemeBase, ThemeId};

/// The tokens the editor draws from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeToken {
    Fg,
    Faint,
    Muted,
    Wire,
    Err,
}

impl CodeToken {
    pub fn colour(self, p: &Palette) -> u32 {
        match self {
            CodeToken::Fg => p.fg,
            CodeToken::Faint => p.faint,
            CodeToken::Muted => p.muted,
            CodeToken::Wire => p.wire,
            CodeToken::Err => p.err,
        }
    }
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
/// the JSON language's own rule set, which sits on top of the general one: every property
/// name is a key, and the brackets and commas step back.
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

/// The editor's own parts (`chrome`), as 0xRRGGBBAA colours of the theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeColors {
    /// Dark or light only decides what the editor falls back to where these are silent.
    pub base: ThemeBase,
    pub text: u32,
    pub background: u32,
    pub caret: u32,
    pub selection: u32,
    /// The line the cursor is on, once the editor has the cursor: a viewer has no line to
    /// point at, so it is transparent until focused.
    pub active_line_focused: u32,
    pub gutter_text: u32,
    pub active_gutter_text_focused: u32,
    pub fold_background: u32,
    pub fold_border: u32,
    pub fold_text: u32,
    pub bracket_match_background: u32,
    pub bracket_match_outline: u32,
    pub selection_match: u32,
    pub search_match: u32,
    pub search_match_selected: u32,
    pub search_match_selected_text: u32,
    pub panel_background: u32,
    pub panel_text: u32,
    pub panel_line: u32,
    pub field_background: u32,
    pub field_border: u32,
    pub button_background: u32,
    pub tooltip_background: u32,
    pub tooltip_border: u32,
    pub completion_selected: u32,
    pub completion_detail: u32,
}

pub fn code_colors(theme: ThemeId) -> CodeColors {
    let info = theme.info();
    let p = super::palette(theme);
    CodeColors {
        base: info.base,
        text: p.fg,
        background: 0x00000000,
        caret: p.fg,
        selection: p.wire_bg,
        active_line_focused: p.hover,
        gutter_text: p.faint,
        active_gutter_text_focused: p.muted,
        fold_background: p.raised,
        fold_border: p.strong,
        fold_text: p.muted,
        bracket_match_background: p.tint,
        bracket_match_outline: p.strong,
        selection_match: p.tint,
        search_match: p.mark_dim,
        search_match_selected: p.mark,
        search_match_selected_text: p.on_mark,
        panel_background: p.panel,
        panel_text: p.fg,
        panel_line: p.line,
        field_background: p.field,
        field_border: p.strong,
        button_background: p.raised,
        tooltip_background: p.menu,
        tooltip_border: p.strong,
        completion_selected: p.select,
        completion_detail: p.faint,
    }
}

/// The capture names of gpui-component's tree-sitter queries (JSON, HTML, JavaScript)
/// and tree-sitter-xml's, by the CodeMirror tag they stand for. One theme serves every
/// language, so JSON's own rules (every property name a key, brackets and commas muted)
/// hold in the others too.
const CAPTURES: [(&str, Option<SyntaxTag>); 20] = [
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

fn hex(colour: u32) -> Value {
    Value::String(format!("#{colour:08x}"))
}

/// The component theme's highlight theme for `theme`: the syntax colours of
/// `syntax_token` by capture name, and the gutter and active line of `code_colors`.
pub fn highlight_theme(theme: ThemeId) -> Arc<HighlightTheme> {
    let p = super::palette(theme);
    let c = code_colors(theme);
    let mut syntax = Map::new();
    for (name, tag) in CAPTURES {
        let colour = tag
            .and_then(|tag| syntax_token(tag, true))
            .map_or(c.text, |token| token.colour(p));
        syntax.insert(name.to_string(), json!({ "color": hex(colour) }));
    }
    let theme = json!({
        "name": "Proxyboy",
        "style": {
            // `.cm-gutters` and the editor are transparent: the view takes the colour of
            // what it sits on.
            "editor.background": hex(c.background),
            "editor.gutter.background": hex(c.background),
            "editor.foreground": hex(c.text),
            "editor.active_line.background": hex(c.active_line_focused),
            "editor.line_number": hex(c.gutter_text),
            "editor.active_line_number": hex(c.active_gutter_text_focused),
            "syntax": syntax,
        },
    });
    Arc::new(serde_json::from_value(theme).expect("a valid highlight theme"))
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
        // The general rules still apply in JSON.
        assert_eq!(syntax_token(SyntaxTag::Number, true), Some(CodeToken::Wire));
    }

    #[test]
    fn the_highlight_theme_colours_captures_as_the_json_tree() {
        use gpui::Hsla;
        for info in &THEMES {
            let theme = highlight_theme(info.id);
            let colour = |name: &str| theme.style(name).and_then(|s| s.color);
            let token = |v: u32| Some(Hsla::from(gpui::rgba(v)));
            assert_eq!(
                colour("property"),
                token(crate::theme::palette(info.id).muted)
            );
            assert_eq!(colour("string"), token(crate::theme::palette(info.id).fg));
            assert_eq!(colour("number"), token(crate::theme::palette(info.id).wire));
            assert_eq!(
                colour("constant.builtin"),
                token(crate::theme::palette(info.id).wire)
            );
            assert_eq!(
                colour("comment"),
                token(crate::theme::palette(info.id).faint)
            );
            assert_eq!(
                colour("punctuation"),
                token(crate::theme::palette(info.id).muted)
            );
        }
    }

    #[test]
    fn colours_come_from_the_palette_of_each_theme() {
        for info in &THEMES {
            let c = code_colors(info.id);
            assert_eq!(c.base, info.base);
            assert_eq!(c.text, crate::theme::palette(info.id).fg);
            assert_eq!(c.search_match_selected, crate::theme::palette(info.id).mark);
            assert_eq!(
                CodeToken::Wire.colour(crate::theme::palette(info.id)),
                crate::theme::palette(info.id).wire
            );
        }
    }
}
