//! Q1 of ARCHITECTURE.md, decided here: how the `system` theme choice picks dark or
//! light in a terminal.
//!
//! crossterm 0.29 has no query for the terminal's background colour (the OSC 11 reply
//! would have to be read from the input stream by hand, racing the event stream), so
//! the choice reads `COLORFGBG`, the convention rxvt started and iTerm2, Konsole and
//! others follow: `<fg>;<bg>` in the 16-colour palette, with `7` and `15` (white and
//! bright white) meaning a light background. Anything else, including no variable at
//! all, means dark, which is the app's default base too. Terminal.app, kitty, Alacritty
//! and WezTerm do not set it, so on those `system` is dark; `theme light` names a theme
//! outright.

/// Whether the terminal's background is dark, from `COLORFGBG`.
pub fn system_is_dark() -> bool {
    system_is_dark_from(std::env::var("COLORFGBG").ok().as_deref())
}

/// `COLORFGBG` read: the last field is the background's index; 7 and 15 are light.
pub fn system_is_dark_from(colorfgbg: Option<&str>) -> bool {
    let Some(value) = colorfgbg else {
        return true;
    };
    let Some(bg) = value.rsplit(';').next() else {
        return true;
    };
    !matches!(bg.trim().parse::<u8>(), Ok(7) | Ok(15))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorfgbg_names_a_light_background_with_7_or_15() {
        assert!(!system_is_dark_from(Some("0;15")));
        assert!(!system_is_dark_from(Some("0;7")));
        assert!(!system_is_dark_from(Some("0;default;15")));
        assert!(system_is_dark_from(Some("15;0")));
        assert!(system_is_dark_from(Some("7;8")));
        assert!(system_is_dark_from(Some("default;default")));
    }

    #[test]
    fn unset_or_odd_values_mean_dark() {
        assert!(system_is_dark_from(None));
        assert!(system_is_dark_from(Some("")));
        assert!(system_is_dark_from(Some("garbage")));
    }
}
