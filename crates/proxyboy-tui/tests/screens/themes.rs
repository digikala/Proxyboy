//! The six themes over the same capture at 120x40. A text snapshot has no colours, so
//! each snapshot is the text and then the styles: every cell as a letter, each letter
//! a style (fg, bg, modifiers) listed under the grid. A change to a palette or to which
//! token a view paints with shows up here.

use std::collections::HashMap;
use std::fmt::Write as _;

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;

use super::fixture::{json_flow, redact_clock, started, with_flow};
use crate::model::Model;
use crate::theme::{Theme, ThemeId};
use crate::widgets::test::allowed;

/// The letters of the style grid, in the order styles are first met.
const MARKS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!#$%&*+-=?@^~";

fn color(c: Color) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Reset => "-".into(),
        other => format!("{other:?}"),
    }
}

/// The styles of `buffer` as a grid of letters and the legend of the letters.
fn styles(buffer: &Buffer) -> String {
    let area = buffer.area;
    let mut marks: HashMap<(Color, Color, Modifier), char> = HashMap::new();
    let mut legend = Vec::new();
    let mut grid = String::new();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &buffer[(x, y)];
            let style = (cell.fg, cell.bg, cell.modifier);
            let next = marks.len();
            let mark = *marks.entry(style).or_insert_with(|| {
                let mark = MARKS.chars().nth(next).expect("more styles than marks");
                legend.push((mark, style));
                mark
            });
            grid.push(mark);
        }
        grid.push('\n');
    }
    for (mark, (fg, bg, modifier)) in legend {
        let _ = write!(grid, "\n{mark} fg {} bg {}", color(fg), color(bg));
        if !modifier.is_empty() {
            let _ = write!(grid, " {modifier:?}");
        }
    }
    grid
}

/// The frame in `theme`: its text (checked for D7, the clock redacted) and its styles.
fn painted(model: &mut Model, theme: &Theme) -> (String, String) {
    let (w, h) = model.size;
    let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("a test terminal");
    terminal
        .draw(|f| crate::views::frame::draw(f, model, theme))
        .expect("a frame");
    let text = terminal.backend().to_string();
    for ch in text.chars() {
        assert!(
            allowed(ch),
            "glyph {ch:?} (U+{:04X}) is outside D7",
            ch as u32
        );
    }
    (redact_clock(&text), styles(terminal.backend().buffer()))
}

/// Capture at 120x40 with a JSON answer in the inspector: status colours, rule tags, the
/// live rules, the selection and a body.
fn capture() -> Model {
    let (mut model, mut host) = started(120, 40);
    let id = json_flow(&host, &model);
    with_flow(&mut model, &mut host, id);
    model
}

#[test]
fn every_theme_paints_capture() {
    let ids = [
        ThemeId::Dark,
        ThemeId::Light,
        ThemeId::Dim,
        ThemeId::Contrast,
        ThemeId::Paper,
        ThemeId::Tide,
    ];
    let mut text_of_dark = None;
    let mut seen = Vec::new();
    for id in ids {
        let theme = Theme::of(id);
        let mut model = capture();
        let (text, styles) = painted(&mut model, &theme);
        // The words are the same in every theme; only the paint differs.
        match &text_of_dark {
            None => text_of_dark = Some(text.clone()),
            Some(dark) => assert_eq!(&text, dark, "{id:?} changes the text"),
        }
        // The page is the theme's own `bg`, the selected row its `select`.
        for token in [theme.bg, theme.select] {
            assert!(
                styles.contains(&format!("bg {}", color(token))),
                "{id:?}: no cell on {}",
                color(token)
            );
        }
        assert!(!seen.contains(&styles), "{id:?} paints as another theme");
        seen.push(styles.clone());
        insta::assert_snapshot!(
            format!("capture_in_{}", format!("{id:?}").to_lowercase()),
            format!("{text}\n{styles}")
        );
    }
}

#[test]
fn the_signal_is_the_listening_dot_in_every_theme() {
    for id in [
        ThemeId::Dark,
        ThemeId::Light,
        ThemeId::Dim,
        ThemeId::Contrast,
        ThemeId::Paper,
        ThemeId::Tide,
    ] {
        let theme = Theme::of(id);
        let mut model = capture();
        let (w, h) = model.size;
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| crate::views::frame::draw(f, &mut model, &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let dot = (0..w)
            .find(|x| buffer[(*x, 0)].symbol() == "●")
            .expect("the listening dot");
        let fg = buffer[(dot, 0)].fg;
        assert!(
            fg == theme.signal || fg == theme.signal_dot || fg == theme.signal_fg,
            "{id:?}: the dot is {fg:?}"
        );
    }
}
