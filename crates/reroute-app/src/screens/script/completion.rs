//! Completions in the script editor: `reroute_logic::script_completion` behind
//! gpui-component's `CompletionProvider`. The menu is the component's: Up and Down move,
//! Enter accepts, Esc closes; Tab accepts here too (`menu_keys`), and Ctrl+Space
//! asks without typing. Only the script editor has a provider; every other code view
//! stays as it was.
//!
//! The component inserts an item's text and leaves the caret after it; it has no snippets.
//! So the caret is put where the user types next by the screen, on the edit that inserted
//! an item it offered: between the quotes of `get("")`, between the parentheses of
//! `log()`, on the empty line of a handler.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{prelude::*, Action, App, Context, Div, Entity, KeyBinding, Subscription, Task, Window};
use gpui_component::input::{
    CompletionProvider, EditorState, Enter, Escape, InputEditsEvent, MoveDown, MoveUp, Rope,
    RopeExt as _, ShowCompletions,
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, TextEdit,
};
use reroute_logic::script_completion::{complete, Item};

use crate::views::code_view::FocusNext;

/// The key context of the box around the script editor; Ctrl+Space works inside it.
pub const CONTEXT: &str = "ScriptEditor";

/// The menu is wider than the component's 320px: the details are sentences.
const MENU_WIDTH: f32 = 520.;

/// Ctrl+Space: ask for completions at the caret, in the script editor only.
pub fn bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new(
        "ctrl-space",
        ShowCompletions,
        Some("ScriptEditor > Input"),
    )]
}

/// The provider, and what it offered last: the edit that inserts one of those is an
/// accepted item.
#[derive(Default)]
pub struct ScriptCompletions {
    offered: Rc<RefCell<Vec<Item>>>,
}

impl ScriptCompletions {
    /// The menu's items for `text` with the caret at the byte `offset`.
    pub fn items(&self, text: &Rope, offset: usize) -> Vec<CompletionItem> {
        let source = text.to_string();
        let completion = complete(&source, offset);
        let word = source[completion.replace.clone()].to_string();
        let range = lsp_types::Range {
            start: text.offset_to_position(completion.replace.start),
            end: text.offset_to_position(completion.replace.end),
        };
        let items = completion
            .items
            .iter()
            .map(|item| CompletionItem {
                label: item.label.to_string(),
                detail: Some(item.detail.to_string()),
                // `context.sharedState`: drawn struck through.
                deprecated: Some(item.detail.starts_with("deprecated")),
                // The menu paints as many characters of the label as this is long: the
                // word typed, which every label here starts with.
                filter_text: Some(word.clone()),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range,
                    new_text: item.insert.to_string(),
                })),
                ..CompletionItem::default()
            })
            .collect();
        *self.offered.borrow_mut() = completion.items;
        items
    }
}

impl CompletionProvider for ScriptCompletions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<gpui::Result<CompletionResponse>> {
        Task::ready(Ok(CompletionResponse::Array(self.items(text, offset))))
    }

    /// A character of a name, or the dot before a member.
    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        let mut chars = new_text.chars();
        matches!(
            (chars.next(), chars.next()),
            (Some(c), None) if c.is_alphanumeric() || matches!(c, '_' | '$' | '.')
        )
    }
}

/// Where the caret goes in an inserted item, as a byte offset into `insert`: between the
/// quotes of the first `""`, between the parentheses of `()` unless the call takes
/// nothing (its detail starts with `clear()`), after the indent of a body's first line.
/// None leaves it after the text.
pub fn caret_in(item: &Item) -> Option<usize> {
    let insert = item.insert;
    if let Some(at) = insert.find("\"\"") {
        return Some(at + 1);
    }
    if let Some(at) = insert.find("()") {
        let takes_nothing = item.detail.starts_with(&format!("{}()", item.label));
        return (!takes_nothing).then_some(at + 1);
    }
    let at = insert.find("{\n")? + 2;
    let indent = insert[at..].len() - insert[at..].trim_start_matches(' ').len();
    Some(at + indent)
}

/// Give `editor` the provider, and put the caret into an item it accepts.
pub fn attach<V: 'static>(editor: &Entity<EditorState>, cx: &mut Context<V>) -> Subscription {
    let provider = Rc::new(ScriptCompletions::default());
    let offered = provider.offered.clone();
    editor.update(cx, |state, _| {
        let lsp = state.lsp_mut();
        lsp.completion_provider = Some(provider);
        lsp.completion_menu.max_width = gpui::px(MENU_WIDTH);
    });
    cx.subscribe(editor, move |_, editor, event: &InputEditsEvent, cx| {
        let [(edit, text)] = event.edits() else {
            return;
        };
        let inserted = edit.start_byte..edit.new_end_byte;
        // A keystroke inserts a character, or two with its closing pair; an item more.
        if inserted.len() <= 2 {
            return;
        }
        let text = text.to_string();
        let Some(inserted) = text.get(inserted) else {
            return;
        };
        let caret = offered
            .borrow()
            .iter()
            .find(|item| item.insert == inserted)
            .and_then(caret_in);
        let Some(caret) = caret else {
            return;
        };
        let at = edit.start_byte + caret;
        editor.update(cx, |state, cx| {
            if state.cursor() == edit.new_end_byte {
                state.set_selected_range(at..at, cx);
            }
        });
    })
}

/// The menu's keys, taken before the editor sees them. The component's menu handles
/// Enter, Esc, Up and Down but lets the keystroke go on (`cx.propagate()`), so Enter
/// would also type a newline after the item. Here a key the open menu handled stops, so
/// nothing else acts on it; Tab (the code view's `FocusNext`) is Enter. With
/// the menu closed they all pass, and Tab leaves the editor as before.
pub fn menu_keys(element: Div, editor: &Entity<EditorState>) -> Div {
    element
        .capture_action(route(editor, |action: &Enter| {
            (!action.secondary).then(|| action.boxed_clone())
        }))
        .capture_action(route(editor, |_: &FocusNext| {
            Some(Box::new(Enter {
                secondary: false,
                shift: false,
            }))
        }))
        .capture_action(route(editor, |action: &Escape| Some(action.boxed_clone())))
        .capture_action(route(editor, |action: &MoveUp| Some(action.boxed_clone())))
        .capture_action(route(editor, |action: &MoveDown| {
            Some(action.boxed_clone())
        }))
}

fn route<A: Action>(
    editor: &Entity<EditorState>,
    to_menu: impl Fn(&A) -> Option<Box<dyn Action>> + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let editor = editor.clone();
    move |action, window, cx| {
        let Some(action) = to_menu(action) else {
            return;
        };
        let handled = editor.update(cx, |state, cx| {
            state.completion_menu_state().open && state.route_overlay_action(action, window, cx)
        });
        if handled {
            cx.stop_propagation();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use lsp_types::Position;

    fn edit(item: &CompletionItem) -> (lsp_types::Range, &str) {
        match item.text_edit.as_ref().expect("an edit") {
            CompletionTextEdit::Edit(edit) => (edit.range, edit.new_text.as_str()),
            CompletionTextEdit::InsertAndReplace(_) => panic!("a plain edit"),
        }
    }

    #[test]
    fn the_items_replace_the_word_before_the_caret() {
        let provider = ScriptCompletions::default();
        let text = Rope::from("const a = 1;\n  reroute.sto\nreturn request;");
        let caret = "const a = 1;\n  reroute.sto".len();
        let items = provider.items(&text, caret);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "store");
        assert_eq!(
            items[0].detail.as_deref(),
            Some("get · set · update · increment · delete · keys · clear")
        );
        assert_eq!(items[0].filter_text.as_deref(), Some("sto"));
        assert_eq!(items[0].deprecated, Some(false));
        let (range, new_text) = edit(&items[0]);
        assert_eq!(range.start, Position::new(1, 10));
        assert_eq!(range.end, Position::new(1, 13));
        assert_eq!(new_text, "store");

        // Right after a dot the word is empty: the edit inserts at the caret.
        let text = Rope::from("reroute.store.");
        let items = provider.items(&text, text.len());
        assert_eq!(items[0].label, "get");
        let (range, new_text) = edit(&items[0]);
        assert_eq!(
            (range.start, range.end),
            (Position::new(0, 14), Position::new(0, 14))
        );
        assert_eq!(new_text, "get(\"\")");
        assert_eq!(provider.offered.borrow().len(), 7);
    }

    #[test]
    fn shared_state_is_deprecated_and_strings_offer_nothing() {
        let provider = ScriptCompletions::default();
        let text = Rope::from("context.sh");
        let items = provider.items(&text, text.len());
        assert_eq!(items[0].label, "sharedState");
        assert_eq!(items[0].deprecated, Some(true));
        let text = Rope::from("const s = \"reroute.");
        assert!(provider.items(&text, text.len()).is_empty());
    }

    #[test]
    fn the_caret_goes_where_the_user_types_next() {
        let at = |text: &str| {
            let completion = complete(text, text.len());
            let item = completion.items[0].clone();
            caret_in(&item).map(|caret| (item.insert, caret))
        };
        let (insert, caret) = at("reroute.store.ge").unwrap();
        assert_eq!(&insert[..caret], "get(\"");
        let (insert, caret) = at("reroute.store.se").unwrap();
        assert_eq!(&insert[..caret], "set(\"");
        let (insert, caret) = at("console.lo").unwrap();
        assert_eq!(&insert[..caret], "log(");
        // `clear()` takes nothing: the caret stays after it.
        assert_eq!(at("reroute.store.cl"), None);
        let (insert, caret) = at("onResp").unwrap();
        assert!(insert[..caret].ends_with("{\n  "));
        assert!(insert[caret..].starts_with("\n  return response;"));
        // A plain name: after it.
        assert_eq!(at("request.me"), None);
    }

    #[gpui::test]
    fn names_and_dots_trigger_the_menu(cx: &mut TestAppContext) {
        let provider = ScriptCompletions::default();
        cx.update(|cx| {
            for typed in ["a", "Z", "_", "$", ".", "7"] {
                assert!(provider.is_completion_trigger(0, typed, cx), "{typed}");
            }
            for typed in [" ", "(", "\"", "\n", ";", "ab", ""] {
                assert!(!provider.is_completion_trigger(0, typed, cx), "{typed:?}");
            }
        });
    }
}
