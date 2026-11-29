//! The theme identity of `src/lib/theme.ts`: the list (`THEMES`), what a choice is and
//! which words name one. Pure data, so the command bar, the menu and the terminal UI can
//! read it. Painting (palettes, `applyThemeChoice`, `syncWindowTheme`) and the saved
//! preference live in the front ends; `current_theme_choice` there reads the saved word
//! and hands it to `theme_choice_from_saved`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId {
    Dark,
    Light,
    Dim,
    Contrast,
    Paper,
    Tide,
}

/// Dark or light: all the native window and the editor can be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeBase {
    Dark,
    Light,
}

/// What the user chose: a theme, or plain dark or light as the system has it at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Theme(ThemeId),
    System,
}

pub struct ThemeInfo {
    pub id: ThemeId,
    /// The id of `THEMES` in theme.ts, also the value saved under `theme`.
    pub key: &'static str,
    pub label: &'static str,
    pub base: ThemeBase,
}

/// Every theme, in the order the picker and the command bar offer them.
pub const THEMES: [ThemeInfo; 6] = [
    ThemeInfo {
        id: ThemeId::Dark,
        key: "dark",
        label: "Dark",
        base: ThemeBase::Dark,
    },
    ThemeInfo {
        id: ThemeId::Light,
        key: "light",
        label: "Light",
        base: ThemeBase::Light,
    },
    ThemeInfo {
        id: ThemeId::Dim,
        key: "dim",
        label: "Dim",
        base: ThemeBase::Dark,
    },
    ThemeInfo {
        id: ThemeId::Contrast,
        key: "contrast",
        label: "High contrast",
        base: ThemeBase::Dark,
    },
    ThemeInfo {
        id: ThemeId::Paper,
        key: "paper",
        label: "Paper",
        base: ThemeBase::Light,
    },
    ThemeInfo {
        id: ThemeId::Tide,
        key: "tide",
        label: "Tide",
        base: ThemeBase::Dark,
    },
];

impl ThemeId {
    pub fn info(self) -> &'static ThemeInfo {
        THEMES
            .iter()
            .find(|t| t.id == self)
            .expect("every theme is listed")
    }

    pub fn base(self) -> ThemeBase {
        self.info().base
    }
}

/// The name the choice is saved under (`STORAGE_NAME`).
pub const STORAGE_NAME: &str = "theme";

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

/// The choice for the word saved under `STORAGE_NAME`. Nothing saved, or something that is
/// not a choice, means the system's theme (`currentThemeChoice`).
pub fn theme_choice_from_saved(saved: Option<&str>) -> ThemeChoice {
    parse_theme_choice(saved).unwrap_or(ThemeChoice::System)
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
    fn a_saved_word_that_is_not_a_choice_is_the_system() {
        assert_eq!(theme_choice_from_saved(None), ThemeChoice::System);
        assert_eq!(theme_choice_from_saved(Some("sepia")), ThemeChoice::System);
        assert_eq!(
            theme_choice_from_saved(Some("tide")),
            ThemeChoice::Theme(ThemeId::Tide)
        );
    }
}
