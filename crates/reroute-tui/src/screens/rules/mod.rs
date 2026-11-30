//! The frame the rule tools share (Mocks, Redirects, Scripting, Exposed ports), from
//! `crates/reroute-app/src/screens/rules/` (`mod.rs`, `screen.rs`, `editor.rs`,
//! `guard.rs`, `unsaved_bar.rs`, `matcher_fields.rs`, `last_flows.rs`, `stats.rs`,
//! `specs.rs`; RuleScreen.tsx, useRuleEditor.ts, useLeaveGuard.ts, useRuleStats.ts,
//! LastFlows.tsx, MatcherFields.tsx of the React original).
//!
//! The list of rules on the left; for the rule shown its title, state and actions over
//! the editor (the matcher fields and the tool's own panel), with a rail beside it or,
//! when there is no room, under it. While the draft has unsaved edits, whatever would
//! show another rule or leave the screen (Esc, a view switch, a tool's command, a flow
//! opened from the rail) waits, and the unsaved bar asks: Save, Discard, Stay. Ctrl+N
//! starts a rule and Ctrl+S saves the draft, from anywhere on the screen, through the
//! actions table. Delete deletes at once: the app asks nothing.
//!
//! How a tool's package (WP12 Mocks, WP13 Redirects, WP14 Scripting, WP15 Exposed ports)
//! plugs in: its `RuleSpec` is in `specs`, with the panel and rail it will replace named
//! there as placeholders. Its panel reads the draft from `model.rules.shown`, edits it
//! with `editor::edit`, sets `extra_dirty` for what it edits beyond the rule (a mock's
//! file), resets that when `RuleEditor::shown` moves (`onShow`), and takes what a flow
//! action asked for from `RuleEditor::request`.
//!
//! What differs from the app, and why:
//! - The editor of the tool on screen is made when its view opens and dropped when it
//!   closes, as the app's screen entity is; its effects run after every message.
//! - Moving through the list with the arrows chooses, as in the flow table; with unsaved
//!   edits each move asks first, as a click on another row does in the app.
//! - The tooltips (the title's "Click to name this rule", the mode's hint, a row's switch
//!   label) have no hover to show on.
//! - The rows of the last flows are one line each, not 30 px boxes.

pub mod editor;
pub mod last_flows;
pub mod matcher_fields;
pub mod screen;
pub mod specs;

#[cfg(test)]
mod tests;

use crossterm::event::{Event, KeyEvent, MouseEvent};
use ratatui::layout::Rect;
use ratatui::Frame;

use crate::actions::{Key, BINDINGS};
use crate::model::rules::{RuleStop, RulesState, Shown};
use crate::model::ui::View;
use crate::model::{Focus, Model, ScreenPart};
use crate::msg::HostResult;
use crate::theme::Theme;

/// Runs `$body` with the editor of the tool on screen (`$e`), its spec (`$spec`) and the
/// rest of the model it works on (`$env`); None when no rule screen is shown.
macro_rules! with_editor {
    ($model:expr, |$e:ident, $spec:ident, $env:ident| $body:expr) => {{
        let model: &mut Model = $model;
        let now = model.ticks;
        let Model {
            app,
            ui,
            requests,
            rules,
            focus,
            frame,
            flows,
            dirty,
            ..
        } = model;
        let RulesState {
            shown,
            next_tag,
            stats,
        } = rules;
        #[allow(unused_mut)]
        let mut $env = editor::Env {
            app,
            ui,
            requests,
            next_tag,
            focus,
            frame,
            flows,
            stats,
            dirty,
            now,
        };
        match shown.as_mut() {
            Some(Shown::Mock($e)) => {
                let $spec = &specs::MOCK;
                Some($body)
            }
            Some(Shown::Redirect($e)) => {
                let $spec = &specs::REDIRECT;
                Some($body)
            }
            Some(Shown::Script($e)) => {
                let $spec = &specs::SCRIPT;
                Some($body)
            }
            Some(Shown::Expose($e)) => {
                let $spec = &specs::EXPOSE;
                Some($body)
            }
            None => None,
        }
    }};
}

/// A Ctrl key the window's action table owns (Ctrl+S, Ctrl+N, Ctrl+K, Ctrl+Q …): a field
/// lets it through rather than reading it as an editing key.
pub fn window_key(key: &KeyEvent) -> bool {
    let key = Key::of(key);
    key.mods.contains(crossterm::event::KeyModifiers::CONTROL)
        && BINDINGS.iter().any(|b| b.keys.contains(&key))
}

fn rule_view(model: &Model) -> bool {
    matches!(model.ui.view, View::Rule(_))
}

/// After every message: the editor of the rule view on screen is made (or dropped off
/// one), the counts follow the flows, and the editor's effects run.
pub fn refresh(model: &mut Model) {
    let View::Rule(tool) = model.ui.view else {
        if let Some(shown) = model.rules.shown.take() {
            if held(&shown) {
                model.dirty |= model.ui.set_leave_guard(false);
            }
            model.dirty = true;
        }
        return;
    };
    if model.rules.shown.as_ref().is_none_or(|s| s.tool() != tool) {
        if model.rules.shown.as_ref().is_some_and(held) {
            model.dirty |= model.ui.set_leave_guard(false);
        }
        model.rules.shown = Some(Shown::new(tool));
        model.dirty = true;
    }
    model.dirty |= model.rules.stats.refresh(&model.flows, model.ticks);
    crate::screens::expose::before_sync(model);
    with_editor!(model, |e, spec, env| editor::sync(e, spec, &mut env));
    with_editor!(model, |e, spec, env| if let Some(own) = &spec.tool_panel {
        (own.sync)(e, &mut env)
    });
    // A control that went with the change (Save once saved, the unsaved bar, a deleted
    // rule's Duplicate): the keyboard goes back to the list.
    if matches!(model.focus, Focus::Screen(_)) && !stops(model).contains(&model.focus) {
        model.focus = crate::views::tab_order::home(model.ui.view);
        model.dirty = true;
    }
}

fn held(shown: &Shown) -> bool {
    match shown {
        Shown::Mock(e) => e.held,
        Shown::Redirect(e) => e.held,
        Shown::Script(e) => e.held,
        Shown::Expose(e) => e.held,
    }
}

/// The host's answers the screen waits for: its saves, and the rules read back after
/// one failed. Runs before the model applies the answer.
pub fn answered(model: &mut Model, result: &HostResult) {
    with_editor!(model, |e, spec, env| if let Some(own) = &spec.tool_panel {
        (own.answered)(e, &mut env, result)
    });
    match result {
        HostResult::RulesSavedTagged(tag, saved) => {
            let (tag, ok) = (*tag, saved.is_ok());
            with_editor!(model, |e, spec, env| editor::answered(
                e, spec, &mut env, tag, ok
            ));
        }
        HostResult::Rules(_) => {
            with_editor!(model, |e, _spec, _env| editor::read_back(e));
        }
        _ => {}
    }
}

/// The app's tooltip of the control that has the focus, for the status bar: the Match
/// select's mode, and what a tool's own control says of itself.
pub fn hint(model: &Model) -> Option<String> {
    let Focus::Screen(ScreenPart::Rule(stop)) = model.focus else {
        return None;
    };
    let hint = match stop {
        RuleStop::Mode => {
            let mode = match model.rules.shown.as_ref()? {
                Shown::Mock(e) => e.mode.value(),
                Shown::Redirect(e) => e.mode.value(),
                Shown::Script(e) => e.mode.value(),
                Shown::Expose(e) => e.mode.value(),
            };
            matcher_fields::mode_hint(mode)
        }
        RuleStop::Redirect(stop) => crate::screens::redirect::hint(stop),
        RuleStop::Expose(stop) => crate::screens::expose::hint(stop),
        RuleStop::Script(_) => crate::screens::script::hint(model),
        _ => None,
    };
    hint.map(str::to_string)
}

/// Ctrl+N, the menu's New Rule: the rule screen on screen starts a new rule.
pub fn new_rule(model: &mut Model) {
    if !rule_view(model) || model.ui.dialog.is_some() || model.ui.command_open {
        return;
    }
    with_editor!(model, |e, spec, env| editor::create(e, spec, &mut env));
}

/// Ctrl+S, the menu's Save: the rule screen on screen saves its draft, when it has
/// unsaved edits.
pub fn save(model: &mut Model) {
    if !rule_view(model) || model.ui.dialog.is_some() || model.ui.command_open {
        return;
    }
    // A value of the Store panel being edited is what Ctrl+S saves there.
    if crate::screens::script::store::save(model) {
        return;
    }
    with_editor!(model, |e, spec, env| {
        if editor::dirty(e, spec, env.app) {
            editor::save(e, spec, &mut env, None);
        }
    });
}

/// The status bar's "Ctrl+S save": as the app's hint button, it saves whether or not
/// there are edits (only the key asks for them).
pub fn save_from_hint(model: &mut Model) {
    if !rule_view(model) || model.ui.dialog.is_some() || model.ui.command_open {
        return;
    }
    if crate::screens::script::store::save(model) {
        return;
    }
    with_editor!(model, |e, spec, env| {
        editor::save(e, spec, &mut env, None);
    });
}

/// The screen's tab stops in the order of the page (`views/tab_order.rs` puts them
/// between the bars): the list's header and rows, then the unsaved bar, the title and
/// its actions, the matcher's fields, the tool's panel and the rail.
pub fn stops(model: &Model) -> Vec<Focus> {
    let rule = |stop| Focus::Screen(ScreenPart::Rule(stop));
    let mut stops = vec![
        rule(RuleStop::ToolSwitch),
        rule(RuleStop::New),
        Focus::Screen(ScreenPart::RuleList),
    ];
    let Some(shown) = &model.rules.shown else {
        stops.push(rule(RuleStop::EmptyNew));
        crate::screens::script::store::stops(model, &mut stops);
        return stops;
    };
    match shown {
        Shown::Mock(e) => screen::stops(e, &specs::MOCK, model, &mut stops),
        Shown::Redirect(e) => screen::stops(e, &specs::REDIRECT, model, &mut stops),
        Shown::Script(e) => screen::stops(e, &specs::SCRIPT, model, &mut stops),
        Shown::Expose(e) => screen::stops(e, &specs::EXPOSE, model, &mut stops),
    }
    // Scripting's Store panel, after the scaffold's.
    crate::screens::script::store::stops(model, &mut stops);
    stops
}

/// Whether the focus is in one of the screen's fields: the URL, the sample, a select,
/// the name while it is edited.
pub fn typing(model: &Model) -> bool {
    if crate::screens::script::store::typing(model) {
        return true;
    }
    let Focus::Screen(ScreenPart::Rule(stop)) = model.focus else {
        return false;
    };
    match stop {
        RuleStop::Url | RuleStop::Sample | RuleStop::Method | RuleStop::Mode => true,
        RuleStop::Title => match &model.rules.shown {
            Some(Shown::Mock(e)) => e.renaming.is_some(),
            Some(Shown::Redirect(e)) => e.renaming.is_some(),
            Some(Shown::Script(e)) => e.renaming.is_some(),
            Some(Shown::Expose(e)) => e.renaming.is_some(),
            None => false,
        },
        _ => panel_typing(model, stop),
    }
}

/// Whether a control of the tool's own panel keeps typed keys.
fn panel_typing(model: &Model, stop: RuleStop) -> bool {
    fn of<T: crate::model::rules::RuleBase>(
        e: &crate::model::rules::RuleEditor<T>,
        spec: &specs::RuleSpec<T>,
        stop: RuleStop,
    ) -> bool {
        spec.tool_panel
            .as_ref()
            .is_some_and(|p| (p.typing)(e, stop))
    }
    match &model.rules.shown {
        Some(Shown::Mock(e)) => of(e, &specs::MOCK, stop),
        Some(Shown::Redirect(e)) => of(e, &specs::REDIRECT, stop),
        Some(Shown::Script(e)) => of(e, &specs::SCRIPT, stop),
        Some(Shown::Expose(e)) => of(e, &specs::EXPOSE, stop),
        None => false,
    }
}

/// The left of the status bar on a rule screen.
pub fn status(model: &Model) -> String {
    match model.ui.view {
        View::Rule(crate::model::ui::RuleToolView::Mock) => (specs::MOCK.status)(model),
        View::Rule(crate::model::ui::RuleToolView::Redirect) => (specs::REDIRECT.status)(model),
        View::Rule(crate::model::ui::RuleToolView::Script) => {
            let status = (specs::SCRIPT.status)(model);
            // "12 keys" while the Store panel is open, first so a narrow bar keeps it.
            match crate::screens::script::store::status(model) {
                Some(keys) => format!("{keys} · {status}"),
                None => status,
            }
        }
        View::Rule(crate::model::ui::RuleToolView::Expose) => (specs::EXPOSE.status)(model),
        _ => String::new(),
    }
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    // A view set without a message since (a test, the first frame): the editor is made
    // here, as it would be after the next one.
    let View::Rule(tool) = model.ui.view else {
        return;
    };
    if model.rules.shown.as_ref().is_none_or(|s| s.tool() != tool) {
        refresh(model);
    }
    // Scripting's Store panel takes the right or the bottom of the screen.
    let area = if crate::screens::script::store::shown(model) {
        let (rest, panel, line) = crate::screens::script::store::split(area);
        crate::screens::script::store::draw(f, panel, line, model, theme);
        rest
    } else {
        area
    };
    with_editor!(model, |e, spec, env| screen::draw(
        f, area, e, spec, &mut env, theme
    ));
}

/// A select's open list, over everything else.
pub fn draw_popups(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    if !rule_view(model) {
        return;
    }
    with_editor!(model, |e, _spec, _env| matcher_fields::draw_popups(
        f, area, e, theme
    ));
    with_editor!(model, |e, spec, _env| if let Some(own) = &spec.tool_panel {
        (own.draw_popups)(f, area, e, theme)
    });
}

/// A key while a control of the screen has the focus; false when it is not the
/// control's, so the window's table gets it.
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    if !rule_view(model) {
        return false;
    }
    if model.focus == crate::screens::script::store::FOCUS {
        return crate::screens::script::store::handle_key(model, key, event);
    }
    with_editor!(model, |e, spec, env| screen::handle_key(
        e, spec, &mut env, key, event
    ))
    .unwrap_or(false)
}

/// A click or the wheel on the screen; false when it is not on the screen.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent, event: &Event) -> bool {
    if !rule_view(model) {
        return false;
    }
    if crate::screens::script::store::handle_mouse(model, mouse, event) {
        return true;
    }
    with_editor!(model, |e, spec, env| screen::handle_mouse(
        e, spec, &mut env, mouse, event
    ))
    .unwrap_or(false)
}

/// A bracketed paste into the focused field.
pub fn handle_paste(model: &mut Model, text: &str) {
    if !rule_view(model) || crate::screens::script::store::paste(model, text) {
        return;
    }
    with_editor!(model, |e, spec, env| screen::paste(e, spec, &mut env, text));
}

#[cfg(test)]
pub(crate) mod test {
    //! What other views' tests ask of the rule screen.

    use super::*;
    use crate::model::rules::Choice;
    use crate::model::ui::ToolRequest;

    /// The request the rule screen on view took as it opened, or the one still waiting
    /// for it.
    pub fn request(model: &Model) -> Option<ToolRequest> {
        let taken = match &model.rules.shown {
            Some(Shown::Mock(e)) => e.request.clone(),
            Some(Shown::Redirect(e)) => e.request.clone(),
            Some(Shown::Script(e)) => e.request.clone(),
            Some(Shown::Expose(e)) => e.request.clone(),
            None => None,
        };
        taken.or_else(|| model.ui.tool_request.clone())
    }

    /// Goes back to capture; a draft not saved is dropped by the unsaved bar's Discard.
    pub fn leave(model: &mut Model) {
        model.dirty |= model.ui.set_view(View::Capture);
        if model.ui.pending_leave().is_some() {
            with_editor!(model, |e, spec, env| editor::resolve(
                e,
                spec,
                &mut env,
                Choice::Discard
            ));
        }
        refresh(model);
    }
}
