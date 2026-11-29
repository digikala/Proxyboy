//! `MockFileCard` of `src/features/mock/MockFileCard.tsx`: a mock's file, what it holds,
//! in the code editor, with how the engine will read it.

use gpui::{div, prelude::*, px, AnyElement, App, Entity, MouseButton, Role, SharedString, Window};

use crate::actions::Save;
use crate::assets;
use crate::theme::ActiveTokens as _;
use crate::views::code_view::CodeView;
use crate::widgets::button::{button, ButtonSize, ButtonVariant};
use crate::widgets::card::card;
use crate::widgets::focus_ring;
use crate::widgets::reveal::stop;
use crate::widgets::segmented::{segmented, SegmentedOption};
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::drafts::extension_for;
use proxyboy_logic::format::BodyLanguage;
use proxyboy_logic::http_message::{detect_format, MessageFormat};
use proxyboy_logic::mock_text::{json_check, JsonCheck};
use proxyboy_logic::platform::keys;

/// What the file holds, as the "File holds" choice says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Body,
    Message,
}

/// How the engine reads the text: a full message only when it starts with "HTTP/".
pub fn holds(content: &str) -> Holds {
    if detect_format(content) == MessageFormat::Body {
        Holds::Body
    } else {
        Holds::Message
    }
}

/// The editor's language for the text: the message, else JSON or plain text.
pub fn language(content: &str) -> BodyLanguage {
    if detect_format(content) != MessageFormat::Body {
        BodyLanguage::Http
    } else if extension_for(content) == "json" {
        BodyLanguage::Json
    } else {
        BodyLanguage::Text
    }
}

type Handler<A> = Box<dyn Fn(A, &mut Window, &mut App)>;

/// The props of MockFileCard.tsx. `on_change` stands for `onChange !== null` (the file
/// is editable); its text comes from the code editor, so here it only takes the
/// "File holds" and Format changes.
pub struct FileCard {
    /// What the card is headed with: the file's name.
    pub name: SharedString,
    pub content: String,
    /// Null for a file chosen with Choose…: it is shown, not edited.
    pub on_change: Option<Handler<String>>,
    /// The text is as it is on disk.
    pub saved: bool,
    /// Why the file could not be read, if it could not.
    pub load_error: Option<String>,
    /// Makes a chosen file an editor-managed copy.
    pub on_copy_in: Handler<()>,
    pub on_save: Handler<()>,
    pub on_toast: Handler<&'static str>,
    pub code: Entity<CodeView>,
}

pub fn file_card(props: FileCard, window: &Window, cx: &App) -> AnyElement {
    let t = cx.tokens().clone();
    let FileCard {
        name,
        content,
        on_change,
        saved,
        load_error,
        on_copy_in,
        on_save,
        on_toast,
        code,
    } = props;
    let editable = on_change.is_some();
    let format = detect_format(&content);
    let holds_now = holds(&content);
    let json = json_check(&content);
    let on_change = on_change.map(std::rc::Rc::new);

    // `flex flex-wrap items-center gap-3 border-b border-line px-3 py-2 text-[12px]`
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .border_b_1()
        .border_color(t.line)
        .px(px(12.))
        .py(px(8.))
        .text_size(px(12.))
        .child(
            div()
                .id("mock-file-name")
                .min_w_0()
                .truncate()
                .font_family(assets::MONO)
                .tooltip(tooltip(name.clone()))
                .child(name),
        )
        .child(
            div()
                .ml_auto()
                .debug_selector(|| "mock-holds".into())
                .child(
                    segmented(
                        "mock-file-holds",
                        vec![
                            SegmentedOption::new(Holds::Body, "Body only").disabled(!editable),
                            SegmentedOption::new(Holds::Message, "Status, headers and body")
                                .disabled(!editable),
                        ],
                        holds_now,
                        "File holds",
                    )
                    .small(true)
                    .on_change({
                        let (on_change, content) = (on_change.clone(), content.clone());
                        move |next, window, cx| {
                            let Some(on_change) = &on_change else {
                                return;
                            };
                            if *next == holds_now {
                                return;
                            }
                            on_change(
                                match next {
                                    Holds::Message => {
                                        proxyboy_logic::mock_text::with_head(&content)
                                    }
                                    Holds::Body => {
                                        proxyboy_logic::mock_text::without_head(&content)
                                    }
                                },
                                window,
                                cx,
                            );
                        }
                    }),
                ),
        );

    // `flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-3 py-2
    // text-[12px] text-muted`
    let own = (!editable).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(4.))
            .border_b_1()
            .border_color(t.line)
            .px(px(12.))
            .py(px(8.))
            .text_size(px(12.))
            .text_color(t.muted)
            .child(
                div()
                    .min_w_0()
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .flex_basis(px(240.))
                    .child("A file of your own: edit it in your own editor. Changes apply to the next request."),
            )
            .child(
                div().debug_selector(|| "mock-copy-in".into()).child(
                    button("mock-copy-in")
                        .size(ButtonSize::Sm)
                        .variant(ButtonVariant::Ghost)
                        .on_click(move |_, window, cx| on_copy_in((), window, cx))
                        .child("Copy into the built-in editor"),
                ),
            )
    });

    // `border-b border-line px-3 py-2 font-mono text-[11px] text-err`
    let error = load_error.map(|error| {
        div()
            .border_b_1()
            .border_color(t.line)
            .px(px(12.))
            .py(px(8.))
            .font_family(assets::MONO)
            .text_size(px(11.))
            .text_color(t.err)
            .child(format!("Could not read the file: {error}"))
    });

    // `h-[max(220px,calc(100vh-560px))] py-1`. ⌘S here is the editor's own
    // (onSaveRequest): it saves an editable file, and in a read-only one it does nothing;
    // either way it is kept from the screen's, which would save a second time.
    let height = (window.viewport_size().height - px(560.)).max(px(220.));
    let editor = div()
        .debug_selector(|| "mock-code".into())
        .h(height)
        .py(px(4.))
        .on_action(move |_: &Save, window, cx| {
            if editable {
                on_save((), window, cx)
            }
        })
        .child(code);

    // `flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-line px-3 py-[7px]
    // font-mono text-[11px] text-faint`
    let footer = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(4.))
        .border_t_1()
        .border_color(t.line)
        .px(px(12.))
        .py(px(7.))
        .font_family(assets::MONO)
        .text_size(px(11.))
        .text_color(t.faint)
        .child(if !editable {
            "read-only"
        } else if saved {
            "saved"
        } else {
            "unsaved"
        })
        .when(format == MessageFormat::Invalid, |this| {
            this.child(div().text_color(t.warn).child(
                "the first line is not a status line such as HTTP/1.1 200 OK, so all of it is sent as the body",
            ))
        })
        .when(json == Some(JsonCheck::Ok), |this| {
            this.child("valid JSON body")
        })
        .when_some(
            match json {
                Some(JsonCheck::Error(error)) => Some(error),
                _ => None,
            },
            |this, error| {
                this.child(
                    div()
                        .id("mock-json-error")
                        .min_w_0()
                        .truncate()
                        .text_color(t.warn)
                        .tooltip(tooltip(error.clone()))
                        .child(error),
                )
            },
        )
        .when_some(on_change.filter(|_| editable), |this, on_change| {
            let (muted, fg, ring) = (t.muted, t.fg, focus_ring(&t));
            // `text-muted hover:text-fg hover:underline`
            this.child(
                stop(div()
                    .id("mock-format")
                    .debug_selector(|| "mock-format".into())
                    .role(Role::Button)
                    .text_color(muted)
                    .hover(move |s| s.text_color(fg).underline())
                    .focus_visible(move |s| s.shadow(ring))
                    .tooltip(tooltip("Pretty-print the JSON body"))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        match proxyboy_logic::http_message::format_json_body(&content) {
                            None => {
                                on_toast("The body is not valid JSON, so it was left as it is", window, cx)
                            }
                            Some(formatted) if formatted != content => {
                                on_change(formatted, window, cx)
                            }
                            Some(_) => {}
                        }
                    })
                    .child("Format")),
            )
        })
        .child(div().ml_auto().child(keys(if editable {
            "⌘S save · ⌘F find"
        } else {
            "⌘F find"
        })));

    // `flex flex-col overflow-hidden`
    card(&t)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(header)
        .children(own)
        .children(error)
        .child(editor)
        .child(footer)
        .into_any_element()
}
