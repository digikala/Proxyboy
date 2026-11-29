//! `useLeaveGuard` of `src/features/rules/useLeaveGuard.ts`, for any screen that holds
//! unsaved edits: while they are there, whatever would leave the screen waits, and the
//! screen shows Save, Discard, Stay (`unsaved_bar`). `RuleEditor` holds one; a screen
//! that is not a rule screen (Connect) can hold one too.

use std::rc::Rc;

use gpui::{App, Context, Entity};

use crate::model::ui::{LeaveGuard, Proceed, Ui};

pub struct UnsavedGuard {
    ui: Entity<Ui>,
    /// Whether the `Ui` guard is this one's (while dirty).
    held: bool,
    /// What waits for the unsaved edits to be settled.
    waiting: Option<Proceed>,
}

impl UnsavedGuard {
    pub fn new(ui: Entity<Ui>) -> Self {
        Self {
            ui,
            held: false,
            waiting: None,
        }
    }

    /// Holds the `Ui` leave guard exactly while `dirty` (the effect on `[dirty]`). What
    /// would leave is parked in the guard `field` gives of the view, and the view is
    /// notified.
    pub fn set_dirty<V: 'static>(
        &mut self,
        dirty: bool,
        field: fn(&mut V) -> &mut UnsavedGuard,
        cx: &mut Context<V>,
    ) {
        if dirty == self.held {
            return;
        }
        self.held = dirty;
        let guard: Option<LeaveGuard> = dirty.then(|| {
            let this = cx.weak_entity();
            Rc::new(move |proceed: Proceed, cx: &mut App| {
                let _ = this.update(cx, |view, cx| {
                    field(view).waiting = Some(proceed);
                    cx.notify();
                });
            }) as LeaveGuard
        });
        self.ui.update(cx, |ui, cx| ui.set_leave_guard(guard, cx));
    }

    /// Something waits: show Save, Discard, Stay.
    pub fn pending(&self) -> bool {
        self.waiting.is_some()
    }

    /// Parks `act` until the edits are settled (`setWaiting(() => act)`).
    pub fn wait(&mut self, act: Proceed) {
        self.waiting = Some(act);
    }

    /// Takes what waits, leaving nothing pending.
    pub fn take(&mut self) -> Option<Proceed> {
        self.waiting.take()
    }

    /// `settle`: once the edits are saved or dropped, `true` lets what waits go on;
    /// `false` stays.
    // For a screen that is not a rule screen (Connect has its own so far).
    #[allow(dead_code)]
    pub fn settle(&mut self, leave: bool, cx: &mut App) {
        let act = self.waiting.take();
        if leave {
            if let Some(act) = act {
                act(cx);
            }
        }
    }

    /// The view is going: it lets go of the `Ui` guard if it holds it.
    pub fn release(&mut self, cx: &mut App) {
        if self.held {
            self.held = false;
            self.ui.update(cx, |ui, cx| ui.set_leave_guard(None, cx));
        }
    }
}
