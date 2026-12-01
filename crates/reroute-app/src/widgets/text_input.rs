//! `TextInput` of `src/components/ui.tsx`, on gpui-component's `Input` (IME, selection,
//! undo and the clipboard come with it). `fieldClass`: `rounded-[5px] border
//! border-strong bg-field font-mono text-fg placeholder:text-faint focus:border-wire
//! focus:outline-none disabled:opacity-50`; `small` is the 24px size of a top bar row.
//!
//! The focused border is the theme's `ring` (wire) and the placeholder its
//! `muted_foreground` (faint), both set in `theme::map_colors`.

use gpui::{px, App, Context, Entity, Focusable as _, SharedString, Styled, Window};
use gpui_component::input::{Input, InputState};
use gpui_component::{Sizable as _, Size};

use super::reveal::{reveal, Reveal};
use crate::assets;
use crate::theme::ActiveTokens as _;

/// The field's state, made once by the view that owns the field. The web UI's
/// `spellCheck={false} autoComplete="off" autoCorrect="off"` are the defaults here.
pub fn input_state(
    placeholder: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> InputState {
    InputState::new(window, cx).placeholder(placeholder)
}

/// The field, styled as `TextInput`: `h-[30px] text-[12px] px-2.5`, or small `h-6
/// text-[11px] px-2`. A scroll container around it brings it into view when the
/// keyboard focuses it (`widgets::reveal`).
pub fn text_input(
    state: &Entity<InputState>,
    small: bool,
    disabled: bool,
    cx: &App,
) -> Reveal<Input> {
    let t = cx.tokens();
    let input = Input::new(state)
        .with_size(if small { Size::Small } else { Size::Medium })
        .disabled(disabled);
    // `Input::h` sets a multi-line editor's height; the frame's is `Styled::h`.
    let input = Styled::h(input, px(if small { 24. } else { 30. }))
        .px(px(if small { 8. } else { 10. }))
        .py(px(0.))
        .rounded(px(5.))
        .border_color(t.strong)
        .bg(t.field)
        .text_color(t.fg)
        .font_family(assets::MONO)
        .text_size(px(if small { 11. } else { 12. }))
        // `disabled:opacity-50`
        .opacity(if disabled { 0.5 } else { 1. });
    reveal(&state.read(cx).focus_handle(cx), input)
}

impl Reveal<Input> {
    /// `aria-label`.
    pub fn aria_label(self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.inner(|input| input.aria_label(label))
    }
}

/// On macOS only: the tests shape real Persian, and CoreText is the shaper they were
/// written against.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use gpui::{
        div, point, px, AppContext as _, IntoElement, Modifiers, MouseButton, ParentElement as _,
        Pixels, Render, TestAppContext, TestDispatcher, VisualTestContext,
    };

    use super::*;

    struct Field {
        input: Entity<InputState>,
    }

    impl Render for Field {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(text_input(&self.input, false, false, cx))
        }
    }

    /// A test's app with the platform's own text system. `#[gpui::test]` gives one that
    /// lays every line out left to right, a glyph per character, where right-to-left
    /// text is like any other.
    fn shaping(test: impl FnOnce(&mut TestAppContext)) {
        let text_system = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
        let mut cx =
            TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text_system);
        test(&mut cx);
        cx.run_until_parked();
        cx.quit();
    }

    /// A focused field holding `text`, the caret before its first character.
    fn field<'a>(
        cx: &'a mut TestAppContext,
        text: &str,
    ) -> (Entity<InputState>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
        });
        let text = text.to_string();
        let mut made = None;
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let input = cx.new(|cx| input_state("", window, cx));
            input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.set_cursor_position(gpui_component::input::Position::new(0, 0), window, cx);
                input.focus(window, cx);
            });
            made = Some(input.clone());
            let field = cx.new(|_| Field { input });
            gpui_component::Root::new(field, window, cx)
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (made.expect("made with the window"), cx)
    }

    /// Where the caret is: its place in the text, and on screen.
    fn caret(input: &Entity<InputState>, cx: &mut VisualTestContext) -> (usize, Pixels) {
        cx.run_until_parked();
        input.read_with(cx, |input, _| {
            let at = input.cursor();
            let bounds = input
                .range_to_bounds(&(at..at))
                .expect("the caret is laid out");
            (at, bounds.origin.x)
        })
    }

    /// Persian reads from the right: its first letter is the rightmost one, so the text
    /// goes on to the left. The arrow keys move the caret the way they point, the caret
    /// is drawn where it is, and the mouse lands on the letter under it. gpui does none
    /// of this as published (vendor/README.md).
    #[test]
    fn the_caret_and_the_mouse_follow_persian_text_as_it_is_shown() {
        shaping(persian_text);
    }

    fn persian_text(cx: &mut TestAppContext) {
        // Four letters of two bytes each.
        let (input, cx) = field(cx, "سلام");
        let (at, start_x) = caret(&input, cx);
        assert_eq!(at, 0);

        // Left goes on through the text, and the caret goes left with it.
        let mut xs = vec![start_x];
        for expected in [2, 4, 6, 8] {
            cx.simulate_keystrokes("left");
            let (at, x) = caret(&input, cx);
            assert_eq!(at, expected);
            assert!(
                x < *xs.last().unwrap(),
                "the caret moved left: {xs:?} then {x:?}"
            );
            xs.push(x);
        }
        let end_x = *xs.last().unwrap();

        // Right comes back, and Shift selects on the way.
        cx.simulate_keystrokes("right");
        assert_eq!(caret(&input, cx), (6, xs[3]));
        cx.simulate_keystrokes("shift-right");
        assert_eq!(input.read_with(cx, |input, _| input.selected_range()), 4..6);

        // A press on the right end of the word is at the start of the text, one on the
        // left end at its end, and a drag from one to the other selects it all.
        let y = input.read_with(cx, |input, _| {
            let bounds = input
                .range_to_bounds(&(0..0))
                .expect("the text is laid out");
            bounds.center().y
        });
        cx.simulate_click(point(start_x - px(1.), y), Modifiers::none());
        assert_eq!(caret(&input, cx).0, 0);
        cx.simulate_click(point(end_x + px(1.), y), Modifiers::none());
        assert_eq!(caret(&input, cx).0, 8);
        cx.simulate_mouse_down(point(start_x, y), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(point(end_x, y), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(point(end_x, y), MouseButton::Left, Modifiers::none());
        assert_eq!(input.read_with(cx, |input, _| input.selected_range()), 0..8);
    }

    /// One Persian letter, alone or between spaces, has no neighbor that shows which
    /// way it reads: the letter itself does. Its start is still on its right.
    #[test]
    fn a_single_persian_letter_starts_on_its_right() {
        shaping(|cx| {
            let (input, cx) = field(cx, "ب");
            let (_, start_x) = caret(&input, cx);
            cx.simulate_keystrokes("right");
            assert_eq!(caret(&input, cx), (0, start_x));
            cx.simulate_keystrokes("left");
            let (at, end_x) = caret(&input, cx);
            assert_eq!(at, 2);
            assert!(end_x < start_x, "{end_x:?} is left of {start_x:?}");
        });
        shaping(|cx| {
            // a(0) space(1) ب(2..4) space(4) c(5)
            let (input, cx) = field(cx, "a ب c");
            let x_at = |at: usize, cx: &mut VisualTestContext| {
                input.read_with(cx, |input, _| {
                    let bounds = input.range_to_bounds(&(at..at)).expect("laid out");
                    bounds.origin.x
                })
            };
            assert!(x_at(2, cx) > x_at(1, cx));
            assert_eq!(x_at(2, cx), x_at(4, cx));
        });
    }

    /// A Persian word inside left-to-right text: the keys still go the way they point,
    /// through the word and out of it, without getting stuck at its ends.
    #[test]
    fn the_arrows_cross_a_persian_word_in_left_to_right_text() {
        shaping(a_persian_word);
    }

    fn a_persian_word(cx: &mut TestAppContext) {
        let (input, cx) = field(cx, "ab سلام cd");
        let mut places = vec![caret(&input, cx)];
        for _ in 0..12 {
            cx.simulate_keystrokes("right");
            let place = caret(&input, cx);
            if place == *places.last().unwrap() {
                break;
            }
            places.push(place);
        }
        // Every caret position of the line was visited once, each right of the last.
        assert!(
            places.windows(2).all(|pair| pair[0].1 < pair[1].1),
            "{places:?}"
        );
        assert_eq!(places.last().unwrap().0, "ab سلام cd".len(), "{places:?}");
        assert!(places.len() >= 10, "{places:?}");
    }
}

/// The patched maths of gpui's line layout (vendor/README.md), on lines made by hand: a
/// glyph every 10px, each with the index of its character in the text.
#[cfg(test)]
mod line_layout_tests {
    use gpui::{point, px, FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun};

    fn glyph_at(x: f32, index: usize) -> ShapedGlyph {
        ShapedGlyph {
            id: GlyphId(0),
            position: point(px(x), px(0.)),
            index,
            is_emoji: false,
        }
    }

    fn make_layout(glyphs: Vec<ShapedGlyph>) -> LineLayout {
        LineLayout {
            font_size: px(16.),
            width: px(100.),
            ascent: px(12.),
            descent: px(4.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            len: 0,
        }
    }

    /// "ab" then three right-to-left characters of two bytes each, as a left-to-right
    /// line shows them: a(0) b(1) then the characters at 6, 4 and 2, last one first.
    fn mixed_layout() -> LineLayout {
        let mut layout = make_layout(vec![
            glyph_at(0., 0),
            glyph_at(10., 1),
            glyph_at(20., 6),
            glyph_at(30., 4),
            glyph_at(40., 2),
        ]);
        layout.width = px(50.);
        layout.len = 8;
        layout
    }

    #[test]
    fn a_caret_in_right_to_left_text_is_where_the_character_starts() {
        let mut layout = make_layout(vec![glyph_at(0., 4), glyph_at(10., 2), glyph_at(20., 0)]);
        layout.width = px(30.);
        layout.len = 6;
        // The text starts at the right and ends at the left.
        let xs: Vec<f32> = [0, 2, 4, 6]
            .iter()
            .map(|&index| layout.x_for_index(index).into())
            .collect();
        assert_eq!(xs, [30., 20., 10., 0.]);

        let layout = mixed_layout();
        let xs: Vec<f32> = [0, 1, 2, 4, 6, 8]
            .iter()
            .map(|&index| layout.x_for_index(index).into())
            .collect();
        assert_eq!(xs, [0., 10., 50., 40., 30., 20.]);
    }

    #[test]
    fn a_press_in_right_to_left_text_lands_on_the_nearest_boundary() {
        let layout = mixed_layout();
        let indices: Vec<usize> = [-5., 2., 8., 12., 22., 28., 33., 44., 48., 60.]
            .iter()
            .map(|&x| layout.closest_index_for_x(px(x)))
            .collect();
        assert_eq!(indices, [0, 0, 1, 1, 8, 6, 6, 4, 2, 2]);
        // Every boundary is where a press on it lands.
        for index in [0, 1, 4, 6, 8] {
            assert_eq!(layout.closest_index_for_x(layout.x_for_index(index)), index);
        }
    }

    #[test]
    fn the_boundary_beside_one_is_the_next_on_screen() {
        let layout = mixed_layout();
        // The characters after "ab" are two bytes each.
        let boundary = |index: usize| index < 2 || index.is_multiple_of(2);
        let walk = |from: usize, left: bool| {
            let mut indices = vec![from];
            loop {
                let at = *indices.last().unwrap();
                let next = layout.index_beside(at, left, boundary).unwrap();
                if next == at {
                    return indices;
                }
                indices.push(next);
            }
        };
        // The carets from left to right are at 0, 1, 8 (x 20), 6, 4 and 2 (x 50).
        assert_eq!(walk(2, true), [2, 4, 6, 8, 1, 0]);
        assert_eq!(walk(0, false), [0, 1, 8, 6, 4, 2]);
        // A ligature of two characters, at 2 and 4, has a caret in its middle.
        let mut ligature = make_layout(vec![glyph_at(0., 6), glyph_at(10., 2), glyph_at(30., 0)]);
        ligature.width = px(40.);
        ligature.len = 8;
        assert_eq!(f32::from(ligature.x_for_index(4)), 20.);
        assert_eq!(
            ligature.index_beside(2, true, |index| index.is_multiple_of(2)),
            Some(4)
        );
        assert_eq!(
            ligature.index_beside(6, false, |index| index.is_multiple_of(2)),
            Some(4)
        );

        // A boundary the owner refuses is stepped over.
        assert_eq!(
            layout.index_beside(2, true, |index| boundary(index) && index != 4),
            Some(6)
        );

        let mut plain = make_layout(vec![glyph_at(0., 0), glyph_at(10., 1)]);
        plain.len = 2;
        assert_eq!(plain.index_beside(1, true, |_| true), None);
    }

    #[test]
    fn left_to_right_text_keeps_its_positions() {
        let mut layout = make_layout(vec![glyph_at(0., 0), glyph_at(10., 1), glyph_at(20., 3)]);
        layout.width = px(30.);
        layout.len = 4;
        let xs: Vec<f32> = (0..=4)
            .map(|index| layout.x_for_index(index).into())
            .collect();
        assert_eq!(xs, [0., 10., 20., 20., 30.]);
        let indices: Vec<usize> = [-1., 4., 6., 14., 16., 24., 26., 99.]
            .iter()
            .map(|&x| layout.closest_index_for_x(px(x)))
            .collect();
        assert_eq!(indices, [0, 0, 1, 1, 3, 3, 4, 4]);
    }
}
