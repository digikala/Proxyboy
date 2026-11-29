//! The theme choice logic of `src/lib/theme.ts` that is not painting. The words and the
//! parsing are `proxyboy_logic::theme` (re-exported here); what is left is reading and
//! writing the saved choice, which needs the preferences file. Parsing a saved word is
//! `isThemeChoice`; the DOM parts of theme.ts have no counterpart (`currentTheme` reads
//! `data-theme`, `onSystemThemeChange` listens to a media query:
//! `theme::system_appearance_changed` does that here).

pub use proxyboy_logic::theme::{parse_theme_choice, theme_choice_from_saved, STORAGE_NAME};

use super::ThemeChoice;
use crate::prefs::Prefs;

/// The saved choice. Nothing saved, or something that is not a choice, means the system's
/// theme (`currentThemeChoice`).
pub fn current_theme_choice(prefs: &Prefs) -> ThemeChoice {
    theme_choice_from_saved(prefs.read(STORAGE_NAME).as_deref())
}

/// Remembers the choice (the saving half of `applyThemeChoice`).
pub fn save_theme_choice(prefs: &mut Prefs, choice: ThemeChoice) {
    prefs.write(STORAGE_NAME, choice.key());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeId;

    #[test]
    fn the_saved_choice_round_trips_and_defaults_to_system() {
        let mut prefs = Prefs::unavailable();
        assert_eq!(current_theme_choice(&prefs), ThemeChoice::System);
        save_theme_choice(&mut prefs, ThemeChoice::Theme(ThemeId::Tide));
        // No storage: nothing is remembered.
        assert_eq!(current_theme_choice(&prefs), ThemeChoice::System);
    }

    #[test]
    fn the_saved_choice_is_read_from_the_file() {
        let dir = std::env::temp_dir().join(format!("proxyboy-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut prefs = Prefs::load(&dir);
        assert_eq!(current_theme_choice(&prefs), ThemeChoice::System);
        save_theme_choice(&mut prefs, ThemeChoice::Theme(ThemeId::Tide));
        assert_eq!(
            current_theme_choice(&Prefs::load(&dir)),
            ThemeChoice::Theme(ThemeId::Tide)
        );
        prefs.write("theme", "sepia");
        assert_eq!(
            current_theme_choice(&Prefs::load(&dir)),
            ThemeChoice::System
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
