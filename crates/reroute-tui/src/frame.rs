//! The draw entry of the loop: picks the theme the user chose (`system` through
//! `theme::system`, then mapped to 256 colours where the terminal has no true colour)
//! and draws the window's frame (`views::frame`).

use ratatui::Frame;

use crate::model::Model;
use crate::theme::{system_is_dark, Theme};

pub fn draw(f: &mut Frame, model: &mut Model) {
    let theme = Theme::for_choice(model.theme, system_is_dark()).for_terminal();
    crate::views::frame::draw(f, model, &theme);
}
