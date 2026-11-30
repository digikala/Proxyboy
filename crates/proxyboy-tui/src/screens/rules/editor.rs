//! `useRuleEditor` of the app's `crates/proxyboy-app/src/screens/rules/editor.rs`: which
//! rule is shown, its draft, and what saving, discarding and leaving do. Edits stay in
//! the draft until Save; the switches in the list apply at once.
//!
//! The hook's effects run in `sync`, after every message (`screens::rules::refresh`):
//! the rules may have changed (a save, an agent), a tool may have been asked for, the
//! editor itself may have changed. Saves are optimistic, as `AppModel::save_rules`: the
//! rules change in the model at once and `HostRequest::SaveRulesTagged` goes out; the
//! answer (`answered`) carries the tag, so the draft's own save is told apart from the
//! list's and from a command's. A failed save is reported by the model, which reads the
//! rules back; until they are back the editor counts the save as still under way, so the
//! draft keeps its edits, as the app's rollback does.

use proxyboy_core::rules::matcher::Matcher;
use proxyboy_core::Rules;
use proxyboy_logic::format::new_id;
use proxyboy_logic::tools::has_name;

use super::matcher_fields;
use super::specs::RuleSpec;
use crate::model::app::AppModel;
use crate::model::flows::Flows;
use crate::model::frame::FrameState;
use crate::model::rules::{
    same_but_switch, Choice, Parked, RuleBase, RuleEditor, RuleStats, RuleStop, Saving, Then,
};
use crate::model::ui::{Leave, Ui};
use crate::model::{Focus, ScreenPart};
use crate::msg::HostRequest;

/// The parts of the model the editor works on, borrowed beside it.
pub struct Env<'a> {
    pub app: &'a mut AppModel,
    pub ui: &'a mut Ui,
    pub requests: &'a mut Vec<HostRequest>,
    pub next_tag: &'a mut u64,
    pub focus: &'a mut Focus,
    pub frame: &'a mut FrameState,
    pub flows: &'a Flows,
    pub stats: &'a mut RuleStats,
    pub dirty: &'a mut bool,
    pub now: u64,
}

impl Env<'_> {
    pub fn toast(&mut self, message: impl Into<String>) {
        *self.dirty |= self.ui.show_toast(message, self.now);
    }
}

/// The tool's rules as saved.
pub fn list<'a, T: RuleBase>(spec: &RuleSpec<T>, app: &'a AppModel) -> &'a [T] {
    app.rules.as_ref().map_or(&[], |rules| (spec.list)(rules))
}

pub fn tool_enabled<T: RuleBase>(spec: &RuleSpec<T>, app: &AppModel) -> bool {
    app.rules.as_ref().is_none_or(|rules| (spec.enabled)(rules))
}

pub fn dirty<T: RuleBase>(e: &RuleEditor<T>, spec: &RuleSpec<T>, app: &AppModel) -> bool {
    e.dirty(list(spec, app))
}

fn saved<T: RuleBase>(e: &RuleEditor<T>, spec: &RuleSpec<T>, app: &AppModel) -> Option<T> {
    e.saved(list(spec, app))
}

// ---------------------------------------------------------------------------- showing

/// Shows a rule as it is saved, or a new one, or nothing. Asks nothing.
fn show<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    rule: Option<T>,
    fresh: bool,
) {
    e.is_new = rule.is_some() && fresh;
    e.draft = rule;
    // What `extra_dirty` covered belonged to the rule shown before.
    e.extra_dirty = false;
    e.parked = None;
    *env.dirty |= env.ui.settle_leave(false);
    e.seen_saved = saved(e, spec, env.app);
    e.shown += 1;
    e.renaming = None;
    e.scroll = 0;
    e.rail_cursor = 0;
    e.list_reveal = true;
    *env.dirty = true;
}

/// The rule called `wanted`, else the first, else none.
fn pick<T: RuleBase>(spec: &RuleSpec<T>, app: &AppModel, wanted: Option<&str>) -> Option<T> {
    let rules = list(spec, app);
    wanted
        .and_then(|id| rules.iter().find(|rule| rule.id() == id))
        .or_else(|| rules.first())
        .cloned()
}

/// The effects of `useRuleEditor`, in their order, then what the scaffold's views follow:
/// the remembered rule, the leave guard, the fields, the name field, the unsaved bar.
pub fn sync<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    if env.app.rules.is_some() {
        take_request(e, spec, env);
        open(e, spec, env);
        follow_saved(e, spec, env);
    }
    // The rules read back after a failed save have been followed: that save is over.
    if e.rolled_back {
        e.writing = e.writing.saturating_sub(e.rolling_back);
        e.rolling_back = 0;
        e.rolled_back = false;
    }
    // Remembered for the next visit, and for the summary in the command field.
    let shown = e.selected().map(String::from);
    if e.remembered.as_ref() != Some(&shown) {
        e.remembered = Some(shown.clone());
        *env.dirty |= env.ui.select_rule(spec.tool, shown);
    }
    // While there are unsaved edits, leaving the screen waits for the unsaved bar.
    let is_dirty = dirty(e, spec, env.app);
    if is_dirty != e.held {
        e.held = is_dirty;
        *env.dirty |= env.ui.set_leave_guard(is_dirty);
    }
    // A leave parked since the last sync takes the guard's one slot.
    let leave = env.ui.pending_leave().is_some();
    if leave && !e.saw_leave {
        e.parked = None;
    }
    e.saw_leave = leave;
    // The fields show the draft.
    if let (Some(get), Some(draft)) = (spec.matcher.as_ref().map(|m| m.get), e.draft.as_ref()) {
        let matcher: Matcher = get(draft).clone();
        matcher_fields::show(e, &matcher);
    }
    // `Title` is keyed by the rule: shown another, the field closes and what was typed
    // goes. Leaving the field otherwise keeps the name.
    if e.renaming.is_some() && e.renaming.as_deref() != e.draft.as_ref().map(|d| d.id()) {
        e.renaming = None;
        *env.dirty = true;
    }
    if e.renaming.is_some() && *env.focus != Focus::Screen(ScreenPart::Rule(RuleStop::Title)) {
        keep_name(e);
        *env.dirty = true;
    }
    // The unsaved bar takes the focus to its Save as it appears.
    let pending = e.pending(leave);
    if pending && !e.bar_shown {
        *env.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Unsaved(Choice::Save)));
        *env.dirty = true;
    }
    if pending != e.bar_shown {
        e.bar_shown = pending;
        *env.dirty = true;
    }
}

/// What the screen was asked to show as it opened, or while it is open. Whoever asked
/// went through the leave guard, so unsaved edits are already settled.
fn take_request<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    if env
        .ui
        .tool_request
        .as_ref()
        .is_none_or(|request| request.tool != spec.tool)
    {
        return;
    }
    let Some(request) = env.ui.take_tool_request() else {
        return;
    };
    if let Some(rule) = request.draft.as_ref().and_then(spec.draft) {
        show(e, spec, env, Some(rule), true);
    } else if request.rule_id.is_some() || !e.opened {
        // A request that names no rule shows the one from last time; once the screen is
        // open, it keeps the one shown.
        let wanted = request
            .rule_id
            .clone()
            .or_else(|| env.ui.tool_selection.get(&spec.tool).cloned());
        let rule = pick(spec, env.app, wanted.as_deref());
        show(e, spec, env, rule, false);
    }
    e.opened = true;
    e.request = Some(request);
    *env.dirty = true;
}

/// With no request: the rule shown last time, or the first.
fn open<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    if e.opened {
        return;
    }
    e.opened = true;
    let remembered = env.ui.tool_selection.get(&spec.tool).cloned();
    let rule = pick(spec, env.app, remembered.as_deref());
    show(e, spec, env, rule, false);
}

/// The saved rule changed under the editor (an agent, the switch in the list, a save).
/// Without unsaved edits the draft follows; with them, only the switch does.
fn follow_saved<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    let now = saved(e, spec, env.app);
    if now == e.seen_saved {
        return;
    }
    // While a save of this editor's own is under way (its optimistic change, or the
    // rollback when it failed), unsaved edits are those against what is saved now.
    let was_dirty = if e.writing > 0 {
        e.dirty_against(now.as_ref())
    } else {
        e.dirty_against(e.seen_saved.as_ref())
    };
    e.seen_saved = now.clone();
    *env.dirty = true;
    if e.is_new || e.draft.is_none() {
        return;
    }
    match now {
        // Deleted elsewhere. Unsaved edits are kept as a new rule; otherwise move on.
        None if was_dirty => e.is_new = true,
        None => {
            let first = list(spec, env.app).first().cloned();
            show(e, spec, env, first, false);
        }
        Some(saved) => {
            if let Some(draft) = &mut e.draft {
                if !was_dirty || same_but_switch(draft, &saved) {
                    *draft = saved;
                } else {
                    draft.set_enabled(saved.enabled());
                }
            }
        }
    }
}

// ------------------------------------------------------------------- what the screen does

/// Runs `parked` now, or once the unsaved edits are settled.
fn guarded<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env, parked: Parked) {
    if dirty(e, spec, env.app) {
        e.parked = Some(parked);
        *env.dirty |= env.ui.settle_leave(false);
        e.saw_leave = false;
        *env.dirty = true;
    } else {
        run(e, spec, env, parked);
    }
}

fn run<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env, parked: Parked) {
    match parked {
        Parked::Select(id) => {
            // Read when it runs: the list may have changed while the bar was up.
            let rule = list(spec, env.app).iter().find(|r| r.id() == id).cloned();
            show(e, spec, env, rule, false);
        }
        Parked::Create => {
            let rule = (spec.create)(env.app);
            show(e, spec, env, Some(rule), true);
        }
        Parked::Duplicate => duplicate_now(e, spec, env),
    }
}

/// Shows another rule. With unsaved edits, asks first.
pub fn select<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env, id: &str) {
    if !e.is_new && e.draft.as_ref().is_some_and(|draft| draft.id() == id) {
        return;
    }
    guarded(e, spec, env, Parked::Select(id.to_string()));
}

/// Starts a new rule. With unsaved edits, asks first.
pub fn create<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    guarded(e, spec, env, Parked::Create);
}

/// Saves a copy of the rule right after it and shows the copy.
pub fn duplicate<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    guarded(e, spec, env, Parked::Duplicate);
}

fn duplicate_now<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    let Some(saved) = saved(e, spec, env.app) else {
        return;
    };
    let mut copy = saved.clone();
    copy.set_id(new_id());
    if has_name(saved.name()) {
        copy.set_name(format!("{} copy", saved.name()));
    }
    let after = saved.id().to_string();
    let shown = copy.clone();
    let list = save_list(e, spec, env, move |mut now| {
        let at = now
            .iter()
            .position(|other| other.id() == after)
            .map_or(0, |at| at + 1);
        now.insert(at, copy);
        now
    });
    let shown = list.into_iter().find(|other| other.id() == shown.id());
    show(e, spec, env, shown.or(Some(saved)), false);
}

/// Deletes the rule at once (the app asks nothing); a new one is just dropped.
pub fn remove<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    if e.draft.is_none() {
        return;
    }
    let saved = match saved(e, spec, env.app) {
        Some(saved) if !e.is_new => saved,
        _ => {
            let first = list(spec, env.app).first().cloned();
            return show(e, spec, env, first, false);
        }
    };
    let at = list(spec, env.app)
        .iter()
        .position(|other| other.id() == saved.id())
        .unwrap_or(0);
    let id = saved.id().to_string();
    let list = save_list(e, spec, env, move |now| {
        now.into_iter().filter(|other| other.id() != id).collect()
    });
    let next = list.get(at.min(list.len().saturating_sub(1))).cloned();
    show(e, spec, env, next, false);
}

/// A rule's own switch, from the list: applies at once, also with other edits unsaved.
pub fn toggle<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    id: &str,
    on: bool,
) {
    let id = id.to_string();
    save_list(e, spec, env, move |now| {
        now.into_iter()
            .map(|mut other| {
                if other.id() == id {
                    other.set_enabled(on);
                }
                other
            })
            .collect()
    });
}

/// Saves the tool's own switch at once.
pub fn set_tool_enabled<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    on: bool,
) {
    let Some(mut rules) = env.app.rules.clone() else {
        return;
    };
    (spec.with_enabled)(&mut rules, on);
    write(e, env, rules, None, None);
}

/// Saves the tool's list as `change` makes it of the list as the model has it now (an
/// agent may have changed it meanwhile); the list after.
fn save_list<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    change: impl FnOnce(Vec<T>) -> Vec<T>,
) -> Vec<T> {
    let Some(mut rules) = env.app.rules.clone() else {
        return Vec::new();
    };
    let list = change(list(spec, env.app).to_vec());
    (spec.with_list)(&mut rules, list.clone());
    write(e, env, rules, None, None);
    list
}

/// Saves the rules: the model shows them at once, the host is asked with a tag of this
/// editor's, counted in `writing` until it answers.
fn write<T: RuleBase>(
    e: &mut RuleEditor<T>,
    env: &mut Env,
    rules: Rules,
    rule: Option<T>,
    then: Option<Then>,
) {
    *env.next_tag += 1;
    let tag = *env.next_tag;
    *env.dirty |= env.app.set_rules(rules.clone());
    env.requests.push(HostRequest::SaveRulesTagged(rules, tag));
    e.writing += 1;
    e.saving.push(Saving { tag, rule, then });
}

/// Saves the draft; `then` goes on once it is saved. False when it cannot be saved as it
/// is (a toast says why) or there is nothing to save.
pub fn save<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    then: Option<Then>,
) -> bool {
    let Some(draft) = e.draft.clone() else {
        return false;
    };
    if let Some(problem) = (spec.validate)(&draft, env.app) {
        env.toast(problem);
        return false;
    }
    // A mock's managed file is written first; the save goes on when it is (WP12).
    let then = match crate::screens::mock::park_save(e, env, &draft, then) {
        Ok(()) => return true,
        Err(then) => then,
    };
    let rule = (spec.prepare)(draft);
    let Some(mut rules) = env.app.rules.clone() else {
        return false;
    };
    let mut now = list(spec, env.app).to_vec();
    match now.iter_mut().find(|other| other.id() == rule.id()) {
        Some(other) => {
            let enabled = other.enabled();
            *other = rule.clone();
            other.set_enabled(enabled);
        }
        None => now.push(rule.clone()),
    }
    (spec.with_list)(&mut rules, now);
    write(e, env, rules, Some(rule), then);
    true
}

/// The host answered a save of this editor's.
pub fn answered<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    tag: u64,
    ok: bool,
) {
    let Some(at) = e.saving.iter().position(|s| s.tag == tag) else {
        return;
    };
    let saving = e.saving.remove(at);
    if !ok {
        // Still under way until the rules read back have been followed.
        e.rolling_back += 1;
        return;
    }
    e.writing = e.writing.saturating_sub(1);
    let Some(rule) = saving.rule else {
        return;
    };
    let stored = list(spec, env.app)
        .iter()
        .find(|other| other.id() == rule.id())
        .filter(|stored| same_but_switch(*stored, &rule))
        .cloned();
    // An agent changed it meanwhile: the draft follows what is saved, nothing goes on.
    let Some(stored) = stored else {
        return;
    };
    e.draft = Some(stored.clone());
    e.is_new = false;
    e.seen_saved = Some(stored);
    *env.dirty = true;
    match saving.then {
        Some(Then::Parked(parked)) => run(e, spec, env, parked),
        Some(Then::Leave(leave)) => replay(e, env, *leave),
        None => {}
    }
}

/// The rules were read back after a save failed.
pub fn read_back<T: RuleBase>(e: &mut RuleEditor<T>) {
    if e.rolling_back > 0 {
        e.rolled_back = true;
    }
}

/// Lets a parked leave go on: the edits are settled.
fn replay<T: RuleBase>(e: &mut RuleEditor<T>, env: &mut Env, leave: Leave) {
    e.held = false;
    *env.dirty |= env.ui.set_leave_guard(false);
    *env.dirty |= match leave {
        Leave::View(view) => env.ui.set_view(view),
        Leave::Tool { tool, target } => env.ui.open_tool_view(tool, target),
        Leave::Connect(part) => env.ui.open_connect(part),
        Leave::Scope(scope) => env.ui.set_scope(scope),
        Leave::Flow(id) => env.ui.open_flow(id),
    };
}

/// Puts the draft back as it is saved; a new rule is dropped.
// The tools' panels of WP12–WP15 call this, as the app's do.
#[allow(dead_code)]
pub fn discard<T: RuleBase>(e: &mut RuleEditor<T>, spec: &RuleSpec<T>, env: &mut Env) {
    match saved(e, spec, env.app) {
        Some(saved) if !e.is_new => show(e, spec, env, Some(saved), false),
        _ => {
            let first = list(spec, env.app).first().cloned();
            show(e, spec, env, first, false);
        }
    }
}

/// The answer of the unsaved bar.
pub fn resolve<T: RuleBase>(
    e: &mut RuleEditor<T>,
    spec: &RuleSpec<T>,
    env: &mut Env,
    choice: Choice,
) {
    let then = e.parked.take().map(Then::Parked).or_else(|| {
        env.ui
            .pending_leave()
            .map(|leave| Then::Leave(Box::new(leave.clone())))
    });
    *env.dirty |= env.ui.settle_leave(false);
    e.saw_leave = false;
    *env.dirty = true;
    let Some(then) = then.filter(|_| choice != Choice::Stay) else {
        return;
    };
    match choice {
        Choice::Discard => {
            // What was waiting decides what is shown next; when it leaves the screen,
            // nothing needs showing.
            let saved = saved(e, spec, env.app);
            e.draft = saved.clone();
            e.is_new = false;
            e.extra_dirty = false;
            e.seen_saved = saved;
            e.shown += 1;
            e.renaming = None;
            match then {
                Then::Parked(parked) => run(e, spec, env, parked),
                Then::Leave(leave) => replay(e, env, *leave),
            }
        }
        _ => {
            save(e, spec, env, Some(then));
        }
    }
}

/// Changes the draft. Nothing is saved.
pub fn edit<T: RuleBase>(e: &mut RuleEditor<T>, env: &mut Env, patch: impl FnOnce(&mut T)) {
    if let Some(draft) = &mut e.draft {
        patch(draft);
        *env.dirty = true;
    }
}

// --------------------------------------------------------------------------- the title

/// The title turns into a field holding the name.
pub fn rename<T: RuleBase>(e: &mut RuleEditor<T>) {
    let Some(rule) = &e.draft else {
        return;
    };
    let text = if has_name(rule.name()) {
        rule.name().to_string()
    } else {
        String::new()
    };
    e.renaming = Some(rule.id().to_string());
    e.name.set_text(text);
    e.name.focused = true;
}

/// Enter, or leaving the field: the name is kept. No name is saved as "Untitled", as
/// rules always have been.
pub fn keep_name<T: RuleBase>(e: &mut RuleEditor<T>) {
    if e.renaming.take().is_none() {
        return;
    }
    let typed = e.name.text().trim().to_string();
    let name = if typed.is_empty() {
        "Untitled".to_string()
    } else {
        typed
    };
    if let Some(draft) = &mut e.draft {
        if draft.name() != name {
            draft.set_name(name);
        }
    }
}
