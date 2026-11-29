//! The theme choice logic of `src/lib/theme.ts` that is not painting: which words are a
//! choice, what is saved, what the command bar and the menu call them. The list itself
//! (`THEMES`) and painting (`applyThemeChoice`, `syncWindowTheme`) are in `mod.rs`.
//! Parsing a saved word is `isThemeChoice`; the DOM parts of theme.ts have no counterpart
//! (`currentTheme` reads `data-theme`, `onSystemThemeChange` listens to a media query:
//! `theme::system_appearance_changed` does that here).

use super::{ThemeBase, ThemeChoice, ThemeId, THEMES};
use crate::prefs::Prefs;

/// The name the choice is saved under (`STORAGE_NAME`).
const STORAGE_NAME: &str = "theme";

impl ThemeChoice {
    /// The id of `THEME_CHOICES`: a theme's id, or "system".
    pub fn key(self) -> &'static str {
        match self {
            ThemeChoice::Theme(id) => id.info().key,
            ThemeChoice::System => "system",
        }
    }
}

/// Every choice in the order the picker offers them: the themes, then "system"
/// (`THEME_CHOICES`).
pub fn theme_choices() -> Vec<ThemeChoice> {
    THEMES
        .iter()
        .map(|t| ThemeChoice::Theme(t.id))
        .chain([ThemeChoice::System])
        .collect()
}

/// `isThemeChoice`: the choice a word names, None for anything else (also for null).
pub fn parse_theme_choice(value: Option<&str>) -> Option<ThemeChoice> {
    let value = value?;
    theme_choices().into_iter().find(|c| c.key() == value)
}

pub fn is_theme_choice(value: Option<&str>) -> bool {
    parse_theme_choice(value).is_some()
}

/// `themeBase`.
pub fn theme_base(theme: ThemeId) -> ThemeBase {
    theme.base()
}

/// The saved choice. Nothing saved, or something that is not a choice, means the system's
/// theme (`currentThemeChoice`).
pub fn current_theme_choice(prefs: &Prefs) -> ThemeChoice {
    parse_theme_choice(prefs.read(STORAGE_NAME).as_deref()).unwrap_or(ThemeChoice::System)
}

/// Remembers the choice (the saving half of `applyThemeChoice`).
pub fn save_theme_choice(prefs: &mut Prefs, choice: ThemeChoice) {
    prefs.write(STORAGE_NAME, choice.key());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_the_themes_then_system() {
        let keys: Vec<_> = theme_choices().iter().map(|c| c.key()).collect();
        assert_eq!(
            keys,
            ["dark", "light", "dim", "contrast", "paper", "tide", "system"]
        );
    }

    #[test]
    fn is_theme_choice_knows_a_theme_or_system() {
        for choice in theme_choices() {
            assert_eq!(parse_theme_choice(Some(choice.key())), Some(choice));
        }
        assert!(!is_theme_choice(None));
        assert!(!is_theme_choice(Some("")));
        assert!(!is_theme_choice(Some("Dark")));
        assert!(!is_theme_choice(Some("sepia")));
    }

    #[test]
    fn the_base_of_each_theme() {
        assert_eq!(theme_base(ThemeId::Dark), ThemeBase::Dark);
        assert_eq!(theme_base(ThemeId::Light), ThemeBase::Light);
        assert_eq!(theme_base(ThemeId::Paper), ThemeBase::Light);
        assert_eq!(theme_base(ThemeId::Contrast), ThemeBase::Dark);
    }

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
