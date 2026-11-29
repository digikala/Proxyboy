//! `ui-prefs.json` in the data folder, shared with the app. Ported from
//! `crates/proxyboy-app/src/prefs.rs` (and the saved theme choice of
//! `proxyboy-app/src/theme/choice.rs`) without the gpui global: the `Model` owns one
//! `Prefs` and hands it to what reads or writes a value.
//!
//! The file is one JSON object of string values under the `proxyboy.` prefix, the same
//! names with the same meaning as the app's: `theme`, `pinnedHosts`, `pinnedSort`,
//! `pinnedOrder`, `layout`, `flowColumns`, `split.<name>` (pixels) … Like localStorage
//! it is a convenience: a missing, damaged or unwritable file never stops the command,
//! it only means nothing is remembered.
//!
//! What only the terminal needs goes under `tui.`: the splitter sizes in columns
//! (`tui.split.<name>`), so the app's pixel sizes under `split.<name>` stay as they are.
//! They are read with the rest of the file and written back untouched, never used.

// WP5 reads the layout and the splitters; WP4 the theme; WP7 the pins.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use proxyboy_host::files::{load_json, save_json};
use proxyboy_logic::theme::{theme_choice_from_saved, ThemeChoice, STORAGE_NAME};

const PREFIX: &str = "proxyboy.";
/// The prefix, after `proxyboy.`, of what only the terminal stores.
const TUI_PREFIX: &str = "tui.";

/// The name of the file in the data folder.
pub const FILE_NAME: &str = "ui-prefs.json";

pub struct Prefs {
    /// None is "no storage at all" (`storage: null`): nothing is read or written.
    path: Option<PathBuf>,
    values: BTreeMap<String, String>,
}

impl Prefs {
    /// Reads `ui-prefs.json` from the data folder; defaults when it cannot be read.
    pub fn load(data_dir: &Path) -> Prefs {
        let path = data_dir.join(FILE_NAME);
        let values = load_json(&path);
        Prefs {
            path: Some(path),
            values,
        }
    }

    /// Storage that is not there: reads give None, writes do nothing. Tests and the
    /// widget gallery run on it.
    pub fn unavailable() -> Prefs {
        Prefs {
            path: None,
            values: BTreeMap::new(),
        }
    }

    /// The stored value, or None when nothing is stored or storage is unavailable.
    pub fn read(&self, name: &str) -> Option<String> {
        self.path.as_ref()?;
        self.values.get(&format!("{PREFIX}{name}")).cloned()
    }

    /// Stores a value under its key. Does nothing when storage is unavailable; a file that
    /// cannot be written is not an error, the value is kept for this run.
    pub fn write(&mut self, name: &str, value: &str) {
        let Some(path) = &self.path else {
            return;
        };
        self.values
            .insert(format!("{PREFIX}{name}"), value.to_string());
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Settings are a convenience; the command works without saving them.
        let _ = save_json(path, &self.values);
    }

    /// A terminal-only value: `name` under `tui.`.
    pub fn read_tui(&self, name: &str) -> Option<String> {
        self.read(&format!("{TUI_PREFIX}{name}"))
    }

    pub fn write_tui(&mut self, name: &str, value: &str) {
        self.write(&format!("{TUI_PREFIX}{name}"), value);
    }

    /// A splitter's size in columns (or rows), saved by the terminal under
    /// `tui.split.<name>`. The app's `split.<name>` is pixels and is not read here.
    pub fn splitter(&self, name: &str) -> Option<u16> {
        let value = self.read_tui(&format!("split.{name}"))?;
        let value: u16 = value.trim().parse().ok()?;
        (value > 0).then_some(value)
    }

    pub fn set_splitter(&mut self, name: &str, size: u16) {
        self.write_tui(&format!("split.{name}"), &size.to_string());
    }

    /// The saved theme choice. Nothing saved, or something that is not a choice, means the
    /// system's theme (`currentThemeChoice`).
    pub fn theme_choice(&self) -> ThemeChoice {
        theme_choice_from_saved(self.read(STORAGE_NAME).as_deref())
    }

    /// Remembers the choice (the saving half of `applyThemeChoice`).
    pub fn save_theme_choice(&mut self, choice: ThemeChoice) {
        self.write(STORAGE_NAME, choice.key());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_logic::theme::ThemeId;

    fn dir(initial: &[(&str, &str)]) -> tempdir::Dir {
        let dir = tempdir::Dir::new();
        if !initial.is_empty() {
            let map: BTreeMap<&str, &str> = initial.iter().copied().collect();
            std::fs::write(
                dir.path().join(FILE_NAME),
                serde_json::to_vec(&map).expect("json"),
            )
            .expect("write");
        }
        dir
    }

    /// A scratch folder removed on drop; the crate has no `tempfile` dependency.
    mod tempdir {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU32, Ordering};

        pub struct Dir(PathBuf);

        impl Dir {
            pub fn new() -> Dir {
                static N: AtomicU32 = AtomicU32::new(0);
                let path = std::env::temp_dir().join(format!(
                    "proxyboy-tui-prefs-{}-{}",
                    std::process::id(),
                    N.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir_all(&path).expect("create");
                Dir(path)
            }

            pub fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn reads_the_value_under_its_key() {
        let d = dir(&[("proxyboy.theme", "dark")]);
        assert_eq!(Prefs::load(d.path()).read("theme"), Some("dark".into()));
    }

    #[test]
    fn gives_none_when_nothing_is_stored() {
        let d = dir(&[]);
        assert_eq!(Prefs::load(d.path()).read("theme"), None);
    }

    #[test]
    fn writes_under_the_proxyboy_prefix() {
        let d = dir(&[]);
        let mut prefs = Prefs::load(d.path());
        prefs.write("theme", "dark");
        let saved: BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(d.path().join(FILE_NAME)).expect("file"))
                .expect("json");
        assert_eq!(saved.keys().collect::<Vec<_>>(), ["proxyboy.theme"]);
        // And a new run reads it back.
        assert_eq!(Prefs::load(d.path()).read("theme"), Some("dark".into()));
    }

    #[test]
    fn survives_a_storage_that_fails() {
        // The data folder is a file: it cannot be read from or written to.
        let d = dir(&[]);
        let blocked = d.path().join("blocked");
        std::fs::write(&blocked, "x").expect("write");
        let mut prefs = Prefs::load(&blocked);
        assert_eq!(prefs.read("theme"), None);
        prefs.write("theme", "dark");
        // A damaged file reads as empty.
        std::fs::write(d.path().join(FILE_NAME), "{not json").expect("write");
        assert_eq!(Prefs::load(d.path()).read("theme"), None);
    }

    #[test]
    fn survives_no_storage_at_all() {
        let mut prefs = Prefs::unavailable();
        assert_eq!(prefs.read("theme"), None);
        prefs.write("theme", "dark");
        assert_eq!(prefs.read("theme"), None);
    }

    #[test]
    fn keeps_the_other_keys_when_one_is_written() {
        let d = dir(&[("proxyboy.layout", "bottom")]);
        let mut prefs = Prefs::load(d.path());
        prefs.write("theme", "tide");
        let again = Prefs::load(d.path());
        assert_eq!(again.read("layout"), Some("bottom".into()));
        assert_eq!(again.read("theme"), Some("tide".into()));
    }

    #[test]
    fn the_terminal_splitters_live_beside_the_apps_pixels() {
        let d = dir(&[("proxyboy.split.sources", "228")]);
        let mut prefs = Prefs::load(d.path());
        // The app's pixels are not a column count.
        assert_eq!(prefs.splitter("sources"), None);
        prefs.set_splitter("sources", 24);
        assert_eq!(prefs.splitter("sources"), Some(24));
        let again = Prefs::load(d.path());
        assert_eq!(again.read("tui.split.sources"), Some("24".into()));
        // The app's value is still there, untouched.
        assert_eq!(again.read("split.sources"), Some("228".into()));
        prefs.write_tui("split.inspector", "0");
        assert_eq!(prefs.splitter("inspector"), None);
    }

    #[test]
    fn the_saved_choice_round_trips_and_defaults_to_system() {
        let mut prefs = Prefs::unavailable();
        assert_eq!(prefs.theme_choice(), ThemeChoice::System);
        prefs.save_theme_choice(ThemeChoice::Theme(ThemeId::Tide));
        // No storage: nothing is remembered.
        assert_eq!(prefs.theme_choice(), ThemeChoice::System);
    }

    #[test]
    fn the_saved_choice_is_read_from_the_file() {
        let d = dir(&[]);
        let mut prefs = Prefs::load(d.path());
        assert_eq!(prefs.theme_choice(), ThemeChoice::System);
        prefs.save_theme_choice(ThemeChoice::Theme(ThemeId::Tide));
        assert_eq!(
            Prefs::load(d.path()).theme_choice(),
            ThemeChoice::Theme(ThemeId::Tide)
        );
        prefs.write("theme", "sepia");
        assert_eq!(Prefs::load(d.path()).theme_choice(), ThemeChoice::System);
    }
}
