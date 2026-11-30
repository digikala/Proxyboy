//! The picker popup (`widgets::picker`) and who asked for it: Choose… of the Mocks
//! screen, or the command bar's "A file you choose" and "A folder" rows, which in the app
//! open the system's panel and put the path chosen into the line
//! (`answer_with` of `crates/proxyboy-app/src/views/command_bar.rs`).
//!
//! The popup is drawn over everything but the dialog and owns every key while it is
//! open, Ctrl+Q aside. Cancelling leaves things as they were.

use crossterm::event::Event;
use ratatui::layout::Rect;
use ratatui::Frame;

use crate::actions::{self, Action};
use crate::model::frame::FrameState;
use crate::model::Model;
use crate::theme::Theme;
use crate::widgets::picker::{PickKind, Picker};
use crate::widgets::{key, WidgetEvent};

/// Who the path chosen goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickFor {
    /// The Mocks screen's target, of the kind the picker is for.
    Mock,
    /// The command bar's slot at this index.
    CommandBar(usize),
}

#[derive(Clone, Debug)]
pub struct Picking {
    pub picker: Picker,
    pub owner: PickFor,
}

/// Opens the picker for `kind` near the path `near`; when not even the root can be
/// listed nothing opens.
pub fn open(frame: &mut FrameState, kind: PickKind, near: &str, owner: PickFor) {
    frame.picker = Picker::new(kind, near).map(|picker| Picking { picker, owner });
}

pub fn is_open(model: &Model) -> bool {
    model.frame.picker.is_some()
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    if let Some(picking) = model.frame.picker.as_mut() {
        picking.picker.draw(f, area, theme);
    }
}

/// A key or the mouse while the picker is open: all of them are its own, but Ctrl+Q.
pub fn handle(model: &mut Model, event: &Event) {
    if key(event).is_some_and(|key| actions::is(Action::Quit, key)) {
        model.quit = true;
        return;
    }
    let Some(picking) = model.frame.picker.as_mut() else {
        return;
    };
    let answer = picking.picker.handle(event);
    model.dirty |= answer.is_some();
    match answer {
        Some(WidgetEvent::Submitted) => {
            let Some(picking) = model.frame.picker.take() else {
                return;
            };
            let Some(path) = picking.picker.chosen else {
                return;
            };
            match picking.owner {
                PickFor::Mock => super::picked(model, picking.picker.kind, path),
                PickFor::CommandBar(slot) => crate::views::command_bar::picked(model, slot, &path),
            }
        }
        Some(WidgetEvent::Cancelled) => model.frame.picker = None,
        _ => {}
    }
}
