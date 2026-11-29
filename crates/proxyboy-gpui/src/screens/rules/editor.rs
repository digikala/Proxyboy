//! `useRuleEditor` of `src/features/rules/useRuleEditor.ts`: the state behind a rule
//! tool's screen. Which rule is shown, its draft, and what saving, discarding and leaving
//! do. Edits stay in the draft until Save; the switches in the list apply at once.
//!
//! The hook's options become the editor's: `validate` and `prepare` are set when it is
//! made, `extraDirty` is pushed by the tool (`set_extra_dirty`), and `onShow`, `onSaved`,
//! `onRequest` are its events (`RuleEditorEvent`), which the tool's view subscribes to.
//!
//! The hook's effects run in `sync`, after anything they depend on changed: the rules
//! (`AppModel`), the tool request (`Ui`), or the editor's own state.

use std::rc::Rc;

use gpui::{
    point, px, App, AppContext as _, Bounds, Context, Entity, EventEmitter, Pixels, ScrollHandle,
    Subscription, Task,
};

use super::guard::UnsavedGuard;
use super::stats::RuleStats;
use super::unsaved_bar::Choice;
use super::{RuleBase, RuleToolSpec};
use crate::commands::Stores;
use crate::logic::format::new_id;
use crate::logic::tools::has_name;
use crate::model::app::AppModel;
use crate::model::ui::{ToolDraft, ToolRequest, Ui};
use proxy_core::Rules;

/// What a tool's screen hears from its editor.
// The tools of WP14–17 read the fields; the stand-ins do not.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub enum RuleEditorEvent<T> {
    /// `onShow`: the editor now shows another rule, or the same one as saved (one was
    /// selected, a new one started, edits were discarded). `request` is what a flow action
    /// came with, when that is where the new rule is from. The place to reset whatever
    /// `extra_dirty` covers.
    Shown {
        rule: Option<T>,
        request: Option<ToolDraft>,
    },
    /// `onSaved`: the rule was saved.
    Saved(T),
    /// `onRequest`: the screen was asked to show something (`open_tool_view`), after the
    /// rule it names is shown: for what the request says beyond the rule.
    Request(ToolRequest),
}

/// What saves the rules in place of `AppModel::save_rules`, in tests.
#[cfg(test)]
pub type Saver = Rc<dyn Fn(Rules, &mut App) -> Task<Result<(), String>>>;

/// Why the draft cannot be saved as it is, in a sentence for a toast; None when it can.
pub type Validate<T> = Rc<dyn Fn(&T, &App) -> Option<String>>;
/// Runs before the rule is saved and resolves to the rule to save (a mock writes its file
/// here). An error stops the save and is shown in a toast.
pub type Prepare<T> = Rc<dyn Fn(T, &mut App) -> Task<Result<T, String>>>;

pub struct RuleEditor<T: RuleBase> {
    spec: RuleToolSpec<T>,
    app: Entity<AppModel>,
    ui: Entity<Ui>,
    stats: Entity<RuleStats>,
    /// The rule being edited, with its unsaved edits; None when the tool has no rule and
    /// none was started.
    draft: Option<T>,
    /// The draft has never been saved.
    is_new: bool,
    guard: UnsavedGuard,
    /// Whether a first rule has been shown: the screen opens on the remembered rule, or
    /// the first.
    opened: bool,
    extra_dirty: bool,
    validate: Option<Validate<T>>,
    prepare: Option<Prepare<T>>,
    /// The saved rule the draft was last compared with (`savedJson`), to notice when it
    /// changes under the editor.
    seen_saved: Option<T>,
    scroll: ScrollHandle,
    /// The rule last remembered in `Ui.tool_selection`.
    remembered: Option<Option<String>>,
    /// Saves of this editor's own under way. The rules change under the editor as they
    /// start (optimistically) and, when one fails, again as they are put back: neither is
    /// a change made elsewhere.
    writing: usize,
    /// Tests save through this instead of the engine.
    #[cfg(test)]
    saver: Option<Saver>,
    _subscriptions: Vec<Subscription>,
}

impl<T: RuleBase> EventEmitter<RuleEditorEvent<T>> for RuleEditor<T> {}

/// The scroll offset (gpui's: 0 at the top, negative below) that shows `target` in
/// `viewport` with the least movement.
fn nearest(
    viewport: Bounds<Pixels>,
    offset: Pixels,
    max: Pixels,
    target: Bounds<Pixels>,
) -> Pixels {
    let above = viewport.top() - target.top();
    let below = target.bottom() - viewport.bottom();
    let y = if above > px(0.) || target.size.height > viewport.size.height {
        offset + above
    } else if below > px(0.) {
        offset - below
    } else {
        offset
    };
    y.clamp(-max.max(px(0.)), px(0.))
}

/// The switch in the list applies by itself, so it is no unsaved edit.
pub fn same_but_switch<T: RuleBase>(a: &T, b: &T) -> bool {
    if a.enabled() == b.enabled() {
        return a == b;
    }
    let mut b = b.clone();
    b.set_enabled(a.enabled());
    *a == b
}

impl<T: RuleBase> RuleEditor<T> {
    pub fn new(spec: RuleToolSpec<T>, stores: &Stores, cx: &mut Context<Self>) -> Self {
        let stats = cx.new(|cx| RuleStats::new(stores.flows.clone(), cx));
        let _subscriptions = vec![
            cx.observe(&stores.app, |this, _, cx| this.sync(cx)),
            cx.observe(&stores.ui, |this, _, cx| this.sync(cx)),
            cx.observe(&stats, |_, _, cx| cx.notify()),
            // Gone while holding the guard (left by other means than the guard): let go.
            cx.on_release(|this, cx| this.guard.release(cx)),
        ];
        // After the tool's view has subscribed to the editor, so it hears the first
        // `Shown`.
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |this, cx| this.sync(cx));
        });
        Self {
            spec,
            app: stores.app.clone(),
            ui: stores.ui.clone(),
            stats,
            draft: None,
            is_new: false,
            guard: UnsavedGuard::new(stores.ui.clone()),
            opened: false,
            extra_dirty: false,
            validate: None,
            prepare: None,
            seen_saved: None,
            remembered: None,
            scroll: ScrollHandle::new(),
            writing: 0,
            #[cfg(test)]
            saver: None,
            _subscriptions,
        }
    }

    pub fn validate(mut self, validate: impl Fn(&T, &App) -> Option<String> + 'static) -> Self {
        self.validate = Some(Rc::new(validate));
        self
    }

    #[cfg(test)]
    pub fn save_with(&mut self, saver: Saver) {
        self.saver = Some(saver);
    }

    // The tools of WP14–17 read and call this; the stand-ins do not yet.
    #[allow(dead_code)]
    pub fn prepare(
        mut self,
        prepare: impl Fn(T, &mut App) -> Task<Result<T, String>> + 'static,
    ) -> Self {
        self.prepare = Some(Rc::new(prepare));
        self
    }

    // ------------------------------------------------------------ what it shows

    pub fn spec(&self) -> RuleToolSpec<T> {
        self.spec
    }

    pub fn ui(&self) -> &Entity<Ui> {
        &self.ui
    }

    pub fn app(&self) -> &Entity<AppModel> {
        &self.app
    }

    /// The counts of the rules among the captured flows (`useRuleStats`).
    pub fn stats(&self) -> &Entity<RuleStats> {
        &self.stats
    }

    /// The scroll of the screen's column (title, editor, rail), which `rule_screen`
    /// tracks.
    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// `scrollIntoView({ block: 'nearest' })` in the screen's column, for an element of
    /// the tool's whose window `bounds` were recorded as it was painted: scrolled only as
    /// far as it takes to show it, its top first when it is taller than the column.
    pub fn scroll_into_view(&self, bounds: Bounds<Pixels>) {
        let offset = self.scroll.offset();
        let y = nearest(
            self.scroll.bounds(),
            offset.y,
            self.scroll.max_offset().y,
            bounds,
        );
        if y != offset.y {
            self.scroll.set_offset(point(offset.x, y));
        }
    }

    /// The tool's rules as saved.
    pub fn rules<'a>(&self, cx: &'a App) -> &'a [T] {
        self.app
            .read(cx)
            .rules
            .as_ref()
            .map_or(&[], |rules| (self.spec.list)(rules))
    }

    pub fn tool_enabled(&self, cx: &App) -> bool {
        self.app
            .read(cx)
            .rules
            .as_ref()
            .is_none_or(|rules| (self.spec.enabled)(rules))
    }

    pub fn draft(&self) -> Option<&T> {
        self.draft.as_ref()
    }

    pub fn is_new(&self) -> bool {
        self.is_new
    }

    /// The draft as it is saved; None for a new one, or one deleted elsewhere.
    pub fn saved(&self, cx: &App) -> Option<T> {
        let draft = self.draft.as_ref().filter(|_| !self.is_new)?;
        self.rules(cx)
            .iter()
            .find(|rule| rule.id() == draft.id())
            .cloned()
    }

    fn dirty_against(&self, saved: Option<&T>) -> bool {
        let Some(draft) = &self.draft else {
            return false;
        };
        self.is_new || saved.is_none_or(|saved| !same_but_switch(draft, saved)) || self.extra_dirty
    }

    /// The draft, or what `extra_dirty` covers, differs from what is saved.
    pub fn dirty(&self, cx: &App) -> bool {
        self.dirty_against(self.saved(cx).as_ref())
    }

    /// Something is waiting for the unsaved edits to be settled: show Save, Discard, Stay.
    pub fn pending(&self) -> bool {
        self.guard.pending()
    }

    /// Something beyond the rule is being edited (a mock's file) and differs from what is
    /// saved.
    // The tools of WP14–17 read and call this; the stand-ins do not yet.
    #[allow(dead_code)]
    pub fn set_extra_dirty(&mut self, extra_dirty: bool, cx: &mut Context<Self>) {
        if self.extra_dirty != extra_dirty {
            self.extra_dirty = extra_dirty;
            self.sync(cx);
        }
    }

    // ------------------------------------------------------------ the effects

    fn toast(&self, message: impl Into<String>, cx: &mut App) {
        let message = message.into();
        self.ui.update(cx, |ui, cx| ui.show_toast(message, cx));
    }

    /// Shows a rule as it is saved, or a new one, or nothing. Asks nothing.
    fn show(
        &mut self,
        rule: Option<T>,
        fresh: bool,
        from: Option<ToolDraft>,
        cx: &mut Context<Self>,
    ) {
        self.is_new = rule.is_some() && fresh;
        self.draft = rule.clone();
        // What `extra_dirty` covered belonged to the rule shown before; the tool says
        // again, on `Shown`, if the new one has some.
        self.extra_dirty = false;
        self.guard.take();
        self.seen_saved = self.saved(cx);
        cx.emit(RuleEditorEvent::Shown {
            rule,
            request: from,
        });
    }

    /// `show`, from outside the effects: they run after it.
    fn show_now(&mut self, rule: Option<T>, fresh: bool, cx: &mut Context<Self>) {
        self.show(rule, fresh, None, cx);
        self.sync(cx);
    }

    /// The saved rules of the tool now, from the store: an agent may have changed them.
    fn now(&self, cx: &App) -> Vec<T> {
        self.rules(cx).to_vec()
    }

    /// Runs `act` now, or once the unsaved edits are settled.
    fn guarded(
        &mut self,
        act: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.dirty(cx) {
            let this = cx.weak_entity();
            self.guard.wait(Box::new(move |cx| {
                let _ = this.update(cx, act);
            }));
            cx.notify();
        } else {
            act(self, cx);
        }
    }

    /// The effects of `useRuleEditor`, in their order.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if self.app.read(cx).rules.is_some() {
            self.take_request(cx);
            self.open(cx);
            self.follow_saved(cx);
        }
        // Remembered for the next visit, and for the summary in the command field.
        let shown = self
            .draft
            .as_ref()
            .filter(|_| !self.is_new)
            .map(|draft| draft.id().to_string());
        if self.remembered.as_ref() != Some(&shown) {
            self.remembered = Some(shown.clone());
            let tool = self.spec.tool;
            self.ui.update(cx, |ui, cx| ui.select_rule(tool, shown, cx));
        }
        // While there are unsaved edits, leaving the screen is handed to this one to ask
        // first.
        let dirty = self.dirty(cx);
        self.guard
            .set_dirty(dirty, |this: &mut Self| &mut this.guard, cx);
        cx.notify();
    }

    /// What the screen was asked to show as it opened, or while it is open. Whoever asked
    /// went through the leave guard, so unsaved edits are already settled.
    fn take_request(&mut self, cx: &mut Context<Self>) {
        let tool = self.spec.tool;
        if self
            .ui
            .read(cx)
            .tool_request
            .as_ref()
            .is_none_or(|request| request.tool != tool)
        {
            return;
        }
        let Some(request) = self.ui.update(cx, |ui, cx| ui.take_tool_request(cx)) else {
            return;
        };
        if let Some(rule) = request.draft.as_ref().and_then(self.spec.draft) {
            self.show(Some(rule), true, request.draft.clone(), cx);
        } else if request.rule_id.is_some() || !self.opened {
            // A request that names no rule shows the one from last time; once the screen
            // is open, it keeps the one shown.
            let wanted = request
                .rule_id
                .clone()
                .or_else(|| self.ui.read(cx).tool_selection.get(&tool).cloned());
            let rule = self.pick(wanted.as_deref(), cx);
            self.show(rule, false, None, cx);
        }
        self.opened = true;
        cx.emit(RuleEditorEvent::Request(request));
    }

    /// The rule called `wanted`, else the first, else none.
    fn pick(&self, wanted: Option<&str>, cx: &App) -> Option<T> {
        let rules = self.rules(cx);
        wanted
            .and_then(|id| rules.iter().find(|rule| rule.id() == id))
            .or_else(|| rules.first())
            .cloned()
    }

    /// With no request: the rule shown last time, or the first.
    fn open(&mut self, cx: &mut Context<Self>) {
        if self.opened {
            return;
        }
        self.opened = true;
        let remembered = self
            .ui
            .read(cx)
            .tool_selection
            .get(&self.spec.tool)
            .cloned();
        let rule = self.pick(remembered.as_deref(), cx);
        self.show(rule, false, None, cx);
    }

    /// The saved rule changed under the editor (an agent, or the switch in the list).
    /// Without unsaved edits the draft follows; with them, only the switch does.
    fn follow_saved(&mut self, cx: &mut Context<Self>) {
        let saved = self.saved(cx);
        if saved == self.seen_saved {
            return;
        }
        // Unsaved edits are those against what was saved until now. While a save of this
        // editor's own is under way (its optimistic change, or the rollback when it
        // failed), they are those against what is saved now, as useRuleEditor measures
        // them: a rolled-back save keeps the edits.
        let was_dirty = if self.writing > 0 {
            self.dirty_against(saved.as_ref())
        } else {
            self.dirty_against(self.seen_saved.as_ref())
        };
        self.seen_saved = saved.clone();
        if self.is_new || self.draft.is_none() {
            return;
        }
        match saved {
            // Deleted elsewhere. Unsaved edits are kept as a new rule; otherwise move on.
            None if was_dirty => self.is_new = true,
            None => {
                let first = self.rules(cx).first().cloned();
                self.show(first, false, None, cx);
            }
            Some(saved) => {
                if let Some(draft) = &mut self.draft {
                    if !was_dirty || same_but_switch(draft, &saved) {
                        *draft = saved;
                    } else {
                        draft.set_enabled(saved.enabled());
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ what the screen does

    /// Saves the tool's own switch at once.
    pub fn set_tool_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(mut rules) = self.app.read(cx).rules.clone() else {
            return;
        };
        (self.spec.with_enabled)(&mut rules, enabled);
        self.write(rules, cx).detach();
    }

    /// Changes fields of the draft. Nothing is saved.
    pub fn edit(&mut self, patch: impl FnOnce(&mut T), cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.draft {
            patch(draft);
            self.sync(cx);
        }
    }

    /// Shows another rule. With unsaved edits, asks first (see `pending`).
    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.is_new && self.draft.as_ref().is_some_and(|draft| draft.id() == id) {
            return;
        }
        let id = id.to_string();
        self.guarded(
            move |this, cx| {
                // Read when it runs: the list may have changed while Save, Discard, Stay
                // was up.
                let rule = this.rules(cx).iter().find(|rule| rule.id() == id).cloned();
                this.show_now(rule, false, cx);
            },
            cx,
        );
    }

    /// Starts a new rule. With unsaved edits, asks first.
    pub fn create(&mut self, cx: &mut Context<Self>) {
        self.guarded(
            |this, cx| {
                let rule = (this.spec.create)(this.app.read(cx));
                this.show_now(Some(rule), true, cx);
            },
            cx,
        );
    }

    /// Saves a copy of the rule right after it and shows the copy.
    pub fn duplicate(&mut self, cx: &mut Context<Self>) {
        self.guarded(
            |this, cx| {
                let Some(saved) = this.saved(cx) else {
                    return;
                };
                let mut copy = saved.clone();
                copy.set_id(new_id());
                if has_name(saved.name()) {
                    copy.set_name(format!("{} copy", saved.name()));
                }
                let (after, copy_id) = (saved.id().to_string(), copy.id().to_string());
                let list = this.save_list(
                    move |mut now| {
                        let at = now
                            .iter()
                            .position(|other| other.id() == after)
                            .map_or(0, |at| at + 1);
                        now.insert(at, copy);
                        now
                    },
                    cx,
                );
                cx.spawn(async move |this, cx| {
                    let list = list.await;
                    let _ = this.update(cx, |this, cx| {
                        let shown = list.into_iter().find(|other| other.id() == copy_id);
                        this.show_now(shown.or(Some(saved)), false, cx);
                    });
                })
                .detach();
            },
            cx,
        );
    }

    /// Deletes the rule at once; a new one is just dropped.
    pub fn remove(&mut self, cx: &mut Context<Self>) {
        if self.draft.is_none() {
            return;
        }
        let saved = match self.saved(cx) {
            Some(saved) if !self.is_new => saved,
            _ => {
                let first = self.rules(cx).first().cloned();
                return self.show_now(first, false, cx);
            }
        };
        let at = self
            .rules(cx)
            .iter()
            .position(|other| other.id() == saved.id())
            .unwrap_or(0);
        let id = saved.id().to_string();
        let list = self.save_list(
            move |now| now.into_iter().filter(|other| other.id() != id).collect(),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let list = list.await;
            let _ = this.update(cx, |this, cx| {
                let next = list.get(at.min(list.len().saturating_sub(1))).cloned();
                this.show_now(next, false, cx);
            });
        })
        .detach();
    }

    /// A rule's own switch, from the list: applies at once, also with other edits unsaved.
    pub fn toggle(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.save_list(
            move |now| {
                now.into_iter()
                    .map(|mut other| {
                        if other.id() == id {
                            other.set_enabled(enabled);
                        }
                        other
                    })
                    .collect()
            },
            cx,
        )
        .detach();
    }

    /// Saves the tool's list as `change` makes it of the list as the store has it now (an
    /// agent may have changed it meanwhile); resolves to the list after.
    fn save_list(
        &mut self,
        change: impl FnOnce(Vec<T>) -> Vec<T>,
        cx: &mut Context<Self>,
    ) -> Task<Vec<T>> {
        let Some(mut rules) = self.app.read(cx).rules.clone() else {
            return Task::ready(Vec::new());
        };
        let list = change(self.now(cx));
        (self.spec.with_list)(&mut rules, list);
        let saved = self.write(rules, cx);
        let (app, list_of) = (self.app.clone(), self.spec.list);
        cx.spawn(async move |_, cx| {
            // A failure has been said in a toast; the rules are as the engine has them.
            let _ = saved.await;
            app.read_with(cx, |app, _| {
                app.rules
                    .as_ref()
                    .map(|rules| list_of(rules).to_vec())
                    .unwrap_or_default()
            })
        })
    }

    /// Saves the rules through the store (optimistic, rolled back on failure), counted in
    /// `writing` until it is done.
    fn write(&mut self, rules: Rules, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        self.writing += 1;
        #[cfg(test)]
        let saved = match self.saver.clone() {
            Some(saver) => saver(rules, cx),
            None => self.app.update(cx, |app, cx| app.save_rules(rules, cx)),
        };
        #[cfg(not(test))]
        let saved = self.app.update(cx, |app, cx| app.save_rules(rules, cx));
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let _ = this.update(cx, |this, _| this.writing -= 1);
            saved
        })
    }

    /// Saves the draft. Resolves to whether it worked; a failure has been said in a toast.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let Some(draft) = self.draft.clone() else {
            return Task::ready(false);
        };
        if let Some(problem) = self.validate.as_ref().and_then(|check| check(&draft, cx)) {
            self.toast(problem, cx);
            return Task::ready(false);
        }
        let prepared = match &self.prepare {
            Some(prepare) => prepare(draft, cx),
            None => Task::ready(Ok(draft)),
        };
        cx.spawn(async move |this, cx| {
            let rule = match prepared.await {
                Ok(rule) => rule,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| this.toast(error, cx));
                    return false;
                }
            };
            let to_save = rule.clone();
            let Ok(list) = this.update(cx, |this, cx| {
                this.save_list(
                    move |mut now| {
                        match now.iter_mut().find(|other| other.id() == to_save.id()) {
                            Some(other) => {
                                let enabled = other.enabled();
                                *other = to_save;
                                other.set_enabled(enabled);
                            }
                            None => now.push(to_save),
                        }
                        now
                    },
                    cx,
                )
            }) else {
                return false;
            };
            let list = list.await;
            let stored = list.into_iter().find(|other| other.id() == rule.id());
            // A failed save leaves the rules as the engine has them, and the store has
            // said why.
            let Some(stored) = stored.filter(|stored| same_but_switch(stored, &rule)) else {
                return false;
            };
            this.update(cx, |this, cx| {
                this.draft = Some(stored.clone());
                this.is_new = false;
                this.seen_saved = Some(stored.clone());
                cx.emit(RuleEditorEvent::Saved(stored));
                this.sync(cx);
                true
            })
            .unwrap_or(false)
        })
    }

    /// Puts the draft back as it is saved; a new rule is dropped.
    // The tools of WP14–17 read and call this; the stand-ins do not yet.
    #[allow(dead_code)]
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        match self.saved(cx) {
            Some(saved) if !self.is_new => self.show_now(Some(saved), false, cx),
            _ => {
                let first = self.rules(cx).first().cloned();
                self.show_now(first, false, cx);
            }
        }
    }

    /// The answer of the unsaved bar.
    pub fn resolve(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let act = self.guard.take();
        cx.notify();
        let Some(act) = act.filter(|_| choice != Choice::Stay) else {
            return;
        };
        match choice {
            Choice::Discard => {
                // What was waiting decides what is shown next; when it leaves the screen,
                // nothing needs showing.
                let saved = self.saved(cx);
                cx.emit(RuleEditorEvent::Shown {
                    rule: saved.clone(),
                    request: None,
                });
                self.draft = saved.clone();
                self.is_new = false;
                self.extra_dirty = false;
                self.seen_saved = saved;
                self.sync(cx);
                // Outside this update: what waits may act on this editor.
                cx.defer(act);
            }
            _ => {
                let saved = self.save(cx);
                cx.spawn(async move |_, cx| {
                    if saved.await {
                        cx.update(act);
                    }
                })
                .detach();
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::flows::Flows;
    use crate::model::ui::{RuleToolView, ToolTarget, View};
    use crate::screens::rules::specs;
    use gpui::TestAppContext;
    use proxy_core::rules::RedirectRule;
    use proxy_core::Rules;

    pub(crate) fn redirect(id: &str, url: &str) -> RedirectRule {
        let mut rule = crate::logic::drafts::new_redirect_rule(id.into());
        rule.matcher.url = url.into();
        rule.to_host = "localhost".into();
        rule
    }

    pub(crate) fn stores(cx: &mut TestAppContext, redirects: Vec<RedirectRule>) -> Stores {
        let ui = cx.new(Ui::new);
        let app = cx.new(|_| AppModel {
            rules: Some(Rules {
                redirects,
                ..Rules::default()
            }),
            ..AppModel::default()
        });
        let flows = cx.new(|_| Flows::default());
        Stores::new(&ui, &app, &flows)
    }

    fn editor(
        cx: &mut TestAppContext,
        stores: &Stores,
    ) -> (
        Entity<RuleEditor<RedirectRule>>,
        Rc<std::cell::RefCell<Vec<String>>>,
    ) {
        let heard: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let log = heard.clone();
        // As a tool's view does: made and subscribed to in one go.
        let editor = cx.update(|cx| {
            let editor = cx.new(|cx| RuleEditor::new(specs::REDIRECT, stores, cx));
            cx.subscribe(
                &editor,
                move |_, event: &RuleEditorEvent<RedirectRule>, _| {
                    log.borrow_mut().push(match event {
                        RuleEditorEvent::Shown { rule, request } => format!(
                            "shown {}{}",
                            rule.as_ref().map_or("none", |rule| rule.id.as_str()),
                            if request.is_some() {
                                " from a flow"
                            } else {
                                ""
                            }
                        ),
                        RuleEditorEvent::Saved(rule) => format!("saved {}", rule.id),
                        RuleEditorEvent::Request(_) => "request".into(),
                    })
                },
            )
            .detach();
            editor
        });
        cx.run_until_parked();
        (editor, heard)
    }

    fn shown(editor: &Entity<RuleEditor<RedirectRule>>, cx: &mut TestAppContext) -> Option<String> {
        editor.read_with(cx, |editor, _| editor.draft().map(|draft| draft.id.clone()))
    }

    #[test]
    fn the_switch_is_no_unsaved_edit() {
        let a = redirect("a", "api.test/*");
        let mut b = a.clone();
        b.enabled = false;
        assert!(same_but_switch(&a, &b));
        b.to_host = "elsewhere".into();
        assert!(!same_but_switch(&a, &b));
    }

    #[gpui::test]
    fn it_opens_on_the_rule_remembered_or_the_first(cx: &mut TestAppContext) {
        let stores = stores(
            cx,
            vec![redirect("a", "a.test/*"), redirect("b", "b.test/*")],
        );
        let (first, heard) = editor(cx, &stores);
        assert_eq!(shown(&first, cx).as_deref(), Some("a"));
        assert_eq!(heard.borrow().as_slice(), ["shown a"]);
        stores.ui.update(cx, |ui, cx| {
            ui.select_rule(RuleToolView::Redirect, Some("b".into()), cx)
        });
        drop(first);
        cx.run_until_parked();
        let (again, _) = editor(cx, &stores);
        assert_eq!(shown(&again, cx).as_deref(), Some("b"));
    }

    #[gpui::test]
    fn a_request_shows_the_rule_it_names_or_its_draft(cx: &mut TestAppContext) {
        let stores = stores(
            cx,
            vec![redirect("a", "a.test/*"), redirect("b", "b.test/*")],
        );
        stores.ui.update(cx, |ui, cx| {
            ui.open_tool_view(
                RuleToolView::Redirect,
                ToolTarget {
                    rule_id: Some("b".into()),
                    ..ToolTarget::default()
                },
                cx,
            )
        });
        let (editor, heard) = editor(cx, &stores);
        assert_eq!(shown(&editor, cx).as_deref(), Some("b"));
        assert!(stores.ui.read_with(cx, |ui, _| ui.tool_request.is_none()));
        assert_eq!(heard.borrow().as_slice(), ["shown b", "request"]);

        // A flow action's draft is shown as a new rule.
        stores.ui.update(cx, |ui, cx| {
            ui.open_tool_view(
                RuleToolView::Redirect,
                ToolTarget {
                    draft: Some(ToolDraft::Redirect {
                        rule: redirect("new", "c.test/*"),
                    }),
                    ..ToolTarget::default()
                },
                cx,
            )
        });
        cx.run_until_parked();
        assert_eq!(shown(&editor, cx).as_deref(), Some("new"));
        assert!(editor.read_with(cx, |editor, cx| editor.is_new() && editor.dirty(cx)));
        // Another tool's request is left for its screen (once the new rule is dropped: it
        // would hold the way out).
        editor.update(cx, |editor, cx| editor.discard(cx));
        stores.ui.update(cx, |ui, cx| {
            ui.open_tool_view(RuleToolView::Mock, ToolTarget::default(), cx)
        });
        cx.run_until_parked();
        assert!(stores.ui.read_with(cx, |ui, _| ui.tool_request.is_some()));
    }

    #[gpui::test]
    fn unsaved_edits_hold_what_would_leave_until_answered(cx: &mut TestAppContext) {
        let stores = stores(
            cx,
            vec![redirect("a", "a.test/*"), redirect("b", "b.test/*")],
        );
        stores.ui.update(cx, |ui, cx| {
            ui.set_view(View::Rule(RuleToolView::Redirect), cx)
        });
        let (editor, heard) = editor(cx, &stores);
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_host = "elsewhere".into(), cx)
        });
        assert!(stores.ui.read_with(cx, |ui, _| ui.has_leave_guard()));

        // Another rule waits for the answer; Stay keeps the edits.
        editor.update(cx, |editor, cx| editor.select("b", cx));
        assert!(editor.read_with(cx, |editor, _| editor.pending()));
        editor.update(cx, |editor, cx| editor.resolve(Choice::Stay, cx));
        cx.run_until_parked();
        assert_eq!(shown(&editor, cx).as_deref(), Some("a"));
        assert!(!editor.read_with(cx, |editor, _| editor.pending()));

        // Leaving waits too; Discard drops the edits and goes on.
        stores
            .ui
            .update(cx, |ui, cx| ui.set_view(View::Capture, cx));
        cx.run_until_parked();
        assert!(editor.read_with(cx, |editor, _| editor.pending()));
        assert_eq!(
            stores.ui.read_with(cx, |ui, _| ui.view),
            View::Rule(RuleToolView::Redirect)
        );
        heard.borrow_mut().clear();
        editor.update(cx, |editor, cx| editor.resolve(Choice::Discard, cx));
        cx.run_until_parked();
        assert_eq!(stores.ui.read_with(cx, |ui, _| ui.view), View::Capture);
        assert_eq!(heard.borrow().as_slice(), ["shown a"]);
        assert!(editor.read_with(cx, |editor, cx| !editor.dirty(cx)
            && editor.draft().unwrap().to_host == "localhost"));
        assert!(!stores.ui.read_with(cx, |ui, _| ui.has_leave_guard()));
    }

    #[gpui::test]
    fn a_new_rule_is_dropped_by_discard(cx: &mut TestAppContext) {
        let stores = stores(cx, vec![redirect("a", "a.test/*")]);
        let (editor, _) = editor(cx, &stores);
        editor.update(cx, |editor, cx| editor.create(cx));
        // The rule shown had no edits: the new one comes at once.
        assert!(editor.read_with(cx, |editor, _| editor.is_new() && !editor.pending()));
        // A second ⌘N waits: the new rule is unsaved.
        editor.update(cx, |editor, cx| editor.create(cx));
        assert!(editor.read_with(cx, |editor, _| editor.pending()));
        editor.update(cx, |editor, cx| editor.resolve(Choice::Stay, cx));
        editor.update(cx, |editor, cx| editor.discard(cx));
        assert_eq!(shown(&editor, cx).as_deref(), Some("a"));
        assert!(!editor.read_with(cx, |editor, _| editor.is_new()));
    }

    #[gpui::test]
    fn the_draft_follows_changes_made_elsewhere(cx: &mut TestAppContext) {
        let stores = stores(
            cx,
            vec![redirect("a", "a.test/*"), redirect("b", "b.test/*")],
        );
        let (editor, _) = editor(cx, &stores);
        let change = |cx: &mut TestAppContext, f: fn(&mut Rules)| {
            stores.app.update(cx, |app, cx| {
                f(app.rules.as_mut().unwrap());
                cx.notify();
            });
            cx.run_until_parked();
        };
        // No edits: the draft follows an agent's change.
        change(cx, |rules| rules.redirects[0].to_host = "agent".into());
        assert!(
            editor.read_with(cx, |editor, cx| editor.draft().unwrap().to_host == "agent"
                && !editor.dirty(cx))
        );
        // With edits, only the switch follows.
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_path = "/v2".into(), cx)
        });
        change(cx, |rules| {
            rules.redirects[0].enabled = false;
            rules.redirects[0].to_host = "agent again".into();
        });
        editor.read_with(cx, |editor, _| {
            let draft = editor.draft().unwrap();
            assert_eq!((draft.enabled, draft.to_host.as_str()), (false, "agent"));
        });
        // Deleted elsewhere: the edits are kept as a new rule.
        change(cx, |rules| {
            rules.redirects.remove(0);
        });
        assert!(editor.read_with(cx, |editor, _| editor.is_new()));
        // Without edits, the editor moves on to the first rule.
        editor.update(cx, |editor, cx| editor.discard(cx));
        assert_eq!(shown(&editor, cx).as_deref(), Some("b"));
        change(cx, |rules| rules.redirects.clear());
        assert_eq!(shown(&editor, cx), None);
    }

    /// Saves as the store does: at once, then, when `fail` is set, back as they were.
    pub(crate) fn save_through(
        editor: &Entity<RuleEditor<RedirectRule>>,
        stores: &Stores,
        fail: Rc<std::cell::Cell<bool>>,
        cx: &mut TestAppContext,
    ) {
        let app = stores.app.clone();
        let saver: Saver = Rc::new(move |rules, cx| {
            let before = app.read(cx).rules.clone();
            app.update(cx, |app, cx| {
                app.rules = Some(rules);
                cx.notify();
            });
            let (app, fail) = (app.clone(), fail.get());
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
                if !fail {
                    return Ok(());
                }
                app.update(cx, |app, cx| {
                    app.rules = before;
                    cx.notify();
                });
                Err("refused".to_string())
            })
        });
        editor.update(cx, |editor, _| editor.save_with(saver));
    }

    fn redirects(stores: &Stores, cx: &mut TestAppContext) -> Vec<(String, String, bool)> {
        stores.app.read_with(cx, |app, _| {
            app.rules
                .as_ref()
                .unwrap()
                .redirects
                .iter()
                .map(|r| (r.id.clone(), r.name.clone(), r.enabled))
                .collect()
        })
    }

    #[gpui::test]
    fn a_failed_save_keeps_the_edits(cx: &mut TestAppContext) {
        let stores = stores(cx, vec![redirect("a", "a.test/*")]);
        let (editor, heard) = editor(cx, &stores);
        let fail = Rc::new(std::cell::Cell::new(true));
        save_through(&editor, &stores, fail.clone(), cx);
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_host = "edited".into(), cx)
        });
        editor.update(cx, |editor, cx| editor.save(cx)).detach();
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            assert_eq!(editor.draft().unwrap().to_host, "edited");
            assert!(editor.dirty(cx));
        });
        assert!(stores
            .app
            .read_with(cx, |app, _| app.rules.as_ref().unwrap().redirects[0]
                .to_host
                == "localhost"));
        assert!(!heard.borrow().iter().any(|h| h.starts_with("saved")));

        // Saved for real: the draft is the rule as stored, and nothing is unsaved.
        fail.set(false);
        editor.update(cx, |editor, cx| editor.save(cx)).detach();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        assert!(editor.read_with(cx, |editor, cx| !editor.dirty(cx)));
        assert!(heard.borrow().iter().any(|h| h == "saved a"));
        assert!(stores
            .app
            .read_with(cx, |app, _| app.rules.as_ref().unwrap().redirects[0]
                .to_host
                == "edited"));
    }

    #[gpui::test]
    fn duplicate_saves_a_copy_after_the_rule_and_shows_it(cx: &mut TestAppContext) {
        let mut named = redirect("a", "a.test/*");
        named.name = "Search".into();
        let stores = stores(cx, vec![named, redirect("b", "b.test/*")]);
        let (editor, _) = editor(cx, &stores);
        save_through(&editor, &stores, Rc::default(), cx);
        editor.update(cx, |editor, cx| editor.duplicate(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        let list = redirects(&stores, cx);
        assert_eq!(list.len(), 3);
        assert_eq!((list[0].0.as_str(), list[2].0.as_str()), ("a", "b"));
        assert_eq!(list[1].1, "Search copy");
        assert_eq!(shown(&editor, cx), Some(list[1].0.clone()));
    }

    #[gpui::test]
    fn delete_removes_the_rule_and_shows_the_one_in_its_place(cx: &mut TestAppContext) {
        let stores = stores(
            cx,
            vec![
                redirect("a", "a.test/*"),
                redirect("b", "b.test/*"),
                redirect("c", "c.test/*"),
            ],
        );
        let (editor, _) = editor(cx, &stores);
        save_through(&editor, &stores, Rc::default(), cx);
        editor.update(cx, |editor, cx| editor.select("b", cx));
        editor.update(cx, |editor, cx| editor.remove(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        assert_eq!(
            redirects(&stores, cx)
                .iter()
                .map(|r| r.0.as_str())
                .collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(shown(&editor, cx).as_deref(), Some("c"));
        // The last one: the one before it.
        editor.update(cx, |editor, cx| editor.remove(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        assert_eq!(shown(&editor, cx).as_deref(), Some("a"));
    }

    #[gpui::test]
    fn the_switch_applies_at_once_and_keeps_other_edits(cx: &mut TestAppContext) {
        let stores = stores(cx, vec![redirect("a", "a.test/*")]);
        let (editor, _) = editor(cx, &stores);
        save_through(&editor, &stores, Rc::default(), cx);
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_path = "/v2".into(), cx)
        });
        editor.update(cx, |editor, cx| editor.toggle("a", false, cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        assert!(!redirects(&stores, cx)[0].2);
        editor.read_with(cx, |editor, cx| {
            let draft = editor.draft().unwrap();
            assert_eq!((draft.enabled, draft.to_path.as_str()), (false, "/v2"));
            assert!(editor.dirty(cx));
        });
    }

    #[gpui::test]
    fn showing_a_rule_clears_what_extra_dirty_covered(cx: &mut TestAppContext) {
        let stores = stores(cx, vec![redirect("a", "a.test/*")]);
        let (editor, _) = editor(cx, &stores);
        editor.update(cx, |editor, cx| editor.set_extra_dirty(true, cx));
        assert!(editor.read_with(cx, |editor, cx| editor.dirty(cx)));
        editor.update(cx, |editor, cx| editor.discard(cx));
        assert!(editor.read_with(cx, |editor, cx| !editor.dirty(cx)));
    }

    #[test]
    fn scrolling_into_view_moves_only_as_far_as_it_takes() {
        let b = |y: f32, h: f32| Bounds::new(point(px(0.), px(y)), gpui::size(px(100.), px(h)));
        let view = b(100., 400.);
        // Shown already: nothing moves.
        assert_eq!(nearest(view, px(-50.), px(600.), b(200., 100.)), px(-50.));
        // Below: its bottom comes to the bottom.
        assert_eq!(nearest(view, px(0.), px(600.), b(550., 100.)), px(-150.));
        // Above: its top comes to the top.
        assert_eq!(nearest(view, px(-300.), px(600.), b(40., 100.)), px(-240.));
        // Taller than the column: its top.
        assert_eq!(nearest(view, px(0.), px(600.), b(300., 500.)), px(-200.));
        // Never past the end.
        assert_eq!(nearest(view, px(-550.), px(600.), b(900., 300.)), px(-600.));
    }
}
