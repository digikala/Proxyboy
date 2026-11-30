//! What the Store panel of the Scripting screen keeps (0.1.1, `.claude/store-plan`
//! WP4): whether it is open, the store's entries as last listed, the row the keyboard is
//! on, the value being edited and the clearing being asked about. The panel's drawing
//! and keys are `screens/script/store.rs`; how values read is
//! `reroute_logic::store_parts`, shared with the window.
//!
//! The panel belongs to the screen, not to the rule shown, so it stays open with no
//! script at all and across another script being shown.

use reroute_core::KvEntry;

use crate::widgets::editor::Editor;

/// Where a click lands on the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreHit {
    /// The panel, for the focus and the wheel.
    Panel,
    /// A row, by its place in `entries`.
    Row(usize),
    /// The header's Clear all.
    Clear,
    /// The value's editor.
    Editor,
    /// The editor's Save and Cancel.
    Save,
    Cancel,
}

/// The value of one key in the multi-line editor.
#[derive(Clone, Debug)]
pub struct StoreEdit {
    pub key: String,
    pub editor: Editor,
    /// The text the editor opened with, to tell an edit from none.
    pub original: String,
    /// Why the value was not saved: not JSON, or the store refused it.
    pub error: Option<String>,
    /// Sent to the store, not answered yet.
    pub saving: bool,
}

#[derive(Debug, Default)]
pub struct StoreState {
    pub open: bool,
    /// None until the first list arrives.
    pub entries: Option<Vec<KvEntry>>,
    /// Moves whenever `entries` changes, for what is worked out from them (the command
    /// bar's key suggestions).
    pub version: u64,
    /// The clock the list was read at (ms since the epoch) and the tick it arrived on:
    /// the relative times count on from there.
    pub listed_at: (u64, u64),
    /// The row the keyboard is on, and the first row on screen.
    pub cursor: usize,
    pub offset: usize,
    /// Bring the cursor into view at the next draw (the keyboard moved it); the wheel
    /// scrolls freely otherwise.
    pub reveal: bool,
    /// A list asked for and not answered; another is wanted after it (`stale`).
    pub asking: bool,
    pub stale: bool,
    /// `store <key>`: the key to put the cursor on once it is listed.
    pub want: Option<String>,
    pub edit: Option<StoreEdit>,
}

impl StoreState {
    pub fn entries(&self) -> &[KvEntry] {
        self.entries.as_deref().unwrap_or(&[])
    }

    pub fn len(&self) -> usize {
        self.entries().len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    /// The entry the keyboard is on.
    pub fn current(&self) -> Option<&KvEntry> {
        self.entries().get(self.cursor)
    }

    /// The clock now, from the list's and the ticks since (100 ms each).
    pub fn now(&self, ticks: u64) -> u64 {
        let (at, tick) = self.listed_at;
        at + ticks.saturating_sub(tick) * crate::model::TICK_MS
    }

    /// A fresh list: the cursor stays on its key where it can, else on the row it was at;
    /// a key asked for by `store <key>` wins.
    pub fn take(&mut self, entries: Vec<KvEntry>, now: u64, tick: u64) {
        let key = self
            .want
            .take()
            .or_else(|| self.current().map(|entry| entry.key.clone()));
        self.cursor = key
            .and_then(|key| entries.iter().position(|entry| entry.key == key))
            .unwrap_or(self.cursor)
            .min(entries.len().saturating_sub(1));
        self.entries = Some(entries);
        self.version += 1;
        self.listed_at = (now, tick);
    }

    /// Moves the cursor to `to`, within the list.
    pub fn move_to(&mut self, to: usize) {
        self.cursor = to.min(self.len().saturating_sub(1));
    }
}
