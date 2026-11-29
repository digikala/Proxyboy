//! What the web UI kept in `localStorage`, saved as `ui-prefs.json` in the data folder.
//! Ported from `src/lib/storage.ts`: the same names under the same `proxyboy.` prefix, so
//! what `src/store/ui.ts` stores (theme, pins and their order and sort, layout, column
//! widths and visibility, splitter sizes, find-row state) carries over as it was.
//!
//! The file is one JSON object of string values: `{"proxyboy.theme": "dark"}`. Like
//! localStorage it is a convenience: a missing, damaged or unwritable file never stops the
//! app, it only means nothing is remembered.
//!
//! The one module of the crate that touches the file system besides the engine bridge.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui::{App, BorrowAppContext as _, Global};
use proxyboy_host::files::{load_json, save_json};

const PREFIX: &str = "proxyboy.";

/// The name of the file in the data folder.
pub const FILE_NAME: &str = "ui-prefs.json";

/// Loaded once in main and set as a gpui global, as localStorage is there for the whole
/// page (ARCHITECTURE.md §10).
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

    /// Storage that is not there: reads give None, writes do nothing.
    #[cfg(test)]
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
        // Settings are a convenience; the app works without saving them.
        let _ = save_json(path, &self.values);
    }
}

impl Global for Prefs {}

/// `readStored`: the value under `name`, or None without the global (a test window).
pub fn read_stored(cx: &App, name: &str) -> Option<String> {
    cx.try_global::<Prefs>()?.read(name)
}

/// `writeStored`: does nothing without the global.
pub fn write_stored(cx: &mut App, name: &str, value: &str) {
    if cx.has_global::<Prefs>() {
        cx.update_global::<Prefs, _>(|prefs, _| prefs.write(name, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    "proxyboy-prefs-{}-{}",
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
}
