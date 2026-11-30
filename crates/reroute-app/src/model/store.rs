//! The script store's change signal on the gpui side. Scripts write to the store inside
//! the engine, so the window cannot know from its own calls when it changed: the bridge
//! follows the store's signal (`Core::keep_store_saved`) and moves `version` here. The
//! Store panel observes it and reads the store again. New in 0.1.1; no TypeScript
//! original.

use gpui::{App, AppContext as _, Context, Entity, Global};

#[derive(Default)]
pub struct StoreChanges {
    /// Moves on every change of the store.
    pub version: u64,
}

impl StoreChanges {
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        self.version += 1;
        cx.notify();
    }
}

/// The one `StoreChanges` of the app, as a global so the panel finds it wherever it is
/// made.
pub struct StoreSignal(pub Entity<StoreChanges>);

impl Global for StoreSignal {}

/// Makes the signal once, before any window.
pub fn init(cx: &mut App) -> Entity<StoreChanges> {
    if let Some(signal) = cx.try_global::<StoreSignal>() {
        return signal.0.clone();
    }
    let changes = cx.new(|_| StoreChanges::default());
    cx.set_global(StoreSignal(changes.clone()));
    changes
}

/// The signal, when the app has one (a test may not).
pub fn signal(cx: &App) -> Option<Entity<StoreChanges>> {
    cx.try_global::<StoreSignal>()
        .map(|signal| signal.0.clone())
}
