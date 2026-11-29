//! `Kbd` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/kbd.rs`: a
//! key hint. The app writes hints the Mac way (`⌘K`); the terminal shows them as the
//! app does on Windows (`Ctrl+K`, `Alt+`, `Backspace`), through `keys_for` of
//! proxyboy-logic, since Ctrl stands in for ⌘ and Alt for ⌥ (ARCHITECTURE.md D5) and
//! `⌘ ⌥ ⌫` are outside D7's glyphs.

use ratatui::text::Span;

use crate::theme::Theme;
use proxyboy_logic::platform::keys_for;

/// The hint as the terminal writes it: `⌘K` is `Ctrl+K`, `⌥⌘S` is `Ctrl+Alt+S`.
pub fn kbd(hint: &str) -> String {
    keys_for(hint, true)
}

/// `font-mono text-[10px] text-faint`: the hint in faint, in a bracket box unless bare
/// (beside a button's label and in menus).
pub fn kbd_span(hint: &str, bare: bool, theme: &Theme) -> Span<'static> {
    let keys = kbd(hint);
    let text = if bare { keys } else { format!("[{keys}]") };
    Span::styled(text, theme.dim_text())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_hints_are_written_with_ctrl_and_alt() {
        assert_eq!(kbd("⌘K"), "Ctrl+K");
        assert_eq!(kbd("⌥⌘S"), "Ctrl+Alt+S");
        assert_eq!(kbd("⌘⌫"), "Ctrl+Backspace");
        assert_eq!(kbd("Enter"), "Enter");
    }
}
