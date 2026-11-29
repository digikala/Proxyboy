//! Diff's inputs. Port of `src/store/compare.ts` (the compare store), with the Diff parts
//! of `src/features/flowActions.ts` (`diffSide`, `diffFlows`, `diffWith`) and the `diff`
//! command of `src/features/commands.ts`, which the menu, the flow table and the command
//! bar call.
//!
//! `SideOrigin`, `ComparePart`, `origin_of` and `flow_source` are in
//! `logic::diff_parts`. The store is a gpui global holding one `Entity<Compare>`, made the
//! first time it is asked for, so the sides survive leaving the screen.

use gpui::{App, AppContext as _, Context, Entity, Global};
use proxyboy_core::FlowDetail;

use crate::bridge;
use crate::model::flows::Flows;
use crate::model::ui::{Ui, View};
use proxyboy_logic::diff_parts::{flow_source, origin_of, ComparePart, Side, SideOrigin};
use proxyboy_logic::format::pretty_json;

/// A side as it is loaded: its text and where it came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompareSide {
    pub text: String,
    /// "Response #12 · GET https://…" for a flow (the top bar reads the id from it), a
    /// file's path, or empty for typed or pasted text.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadedSide {
    pub text: String,
    pub source: String,
    /// The text as loaded from its source, to tell when it has been edited since.
    pub original: String,
    pub origin: SideOrigin,
}

impl LoadedSide {
    fn empty() -> Self {
        Self {
            text: String::new(),
            source: String::new(),
            original: String::new(),
            origin: SideOrigin::Pasted,
        }
    }

    fn loaded(side: CompareSide) -> Self {
        Self {
            origin: origin_of(&side.source),
            original: side.text.clone(),
            text: side.text,
            source: side.source,
        }
    }

    /// The part of the flows a newly loaded side says it holds, if it comes from one.
    fn part_or(&self, fallback: ComparePart) -> ComparePart {
        match self.origin {
            SideOrigin::Flow { part, .. } => part,
            _ => fallback,
        }
    }
}

pub struct Compare {
    pub left: LoadedSide,
    pub right: LoadedSide,
    /// Which body of the flows the sides that come from flows hold.
    pub part: ComparePart,
    pub sort_keys: bool,
    pub show_unchanged: bool,
    /// The two text areas are shown instead of the differences.
    pub editing: bool,
}

impl Default for Compare {
    fn default() -> Self {
        Self {
            left: LoadedSide::empty(),
            right: LoadedSide::empty(),
            part: ComparePart::Response,
            sort_keys: false,
            show_unchanged: false,
            editing: false,
        }
    }
}

struct CompareGlobal(Entity<Compare>);

impl Global for CompareGlobal {}

impl Compare {
    /// The one store, made on first use.
    pub fn global(cx: &mut App) -> Entity<Compare> {
        if let Some(found) = cx.try_global::<CompareGlobal>() {
            return found.0.clone();
        }
        let entity = cx.new(|_| Compare::default());
        cx.set_global(CompareGlobal(entity.clone()));
        entity
    }

    pub fn side(&self, side: Side) -> &LoadedSide {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn side_mut(&mut self, side: Side) -> &mut LoadedSide {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    pub fn set_text(&mut self, side: Side, text: String, cx: &mut Context<Self>) {
        if self.side(side).text != text {
            self.side_mut(side).text = text;
            cx.notify();
        }
    }

    pub fn load(&mut self, side: Side, value: CompareSide, cx: &mut Context<Self>) {
        let next = LoadedSide::loaded(value);
        self.part = next.part_or(self.part);
        *self.side_mut(side) = next;
        cx.notify();
    }

    pub fn load_both(&mut self, left: CompareSide, right: CompareSide, cx: &mut Context<Self>) {
        let left = LoadedSide::loaded(left);
        let right = LoadedSide::loaded(right);
        self.part = left.part_or(right.part_or(self.part));
        self.left = left;
        self.right = right;
        // Two flows chosen from capture come with their own differences to look at.
        self.editing = false;
        cx.notify();
    }

    /// Keeps the side's text but no longer ties it to a flow or file.
    pub fn detach(&mut self, side: Side, cx: &mut Context<Self>) {
        let side = self.side_mut(side);
        side.source.clear();
        side.origin = SideOrigin::Pasted;
        cx.notify();
    }

    pub fn swap(&mut self, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.left, &mut self.right);
        cx.notify();
    }

    pub fn set_part(&mut self, part: ComparePart, cx: &mut Context<Self>) {
        self.part = part;
        cx.notify();
    }

    pub fn set_sort_keys(&mut self, sort_keys: bool, cx: &mut Context<Self>) {
        self.sort_keys = sort_keys;
        cx.notify();
    }

    pub fn set_show_unchanged(&mut self, show_unchanged: bool, cx: &mut Context<Self>) {
        self.show_unchanged = show_unchanged;
        cx.notify();
    }

    pub fn set_editing(&mut self, editing: bool, cx: &mut Context<Self>) {
        self.editing = editing;
        cx.notify();
    }
}

/// The top bar's line on Diff (TopBar.tsx `useSummary`): the flows the sides came from,
/// as "#12 #14", else "two JSON bodies".
pub fn summary(left_source: &str, right_source: &str) -> String {
    let ids: Vec<&str> = [left_source, right_source]
        .into_iter()
        .filter_map(first_flow_id)
        .collect();
    if ids.is_empty() {
        "two JSON bodies".to_string()
    } else {
        ids.join(" ")
    }
}

/// `/#\d+/.exec(source)?.[0]`.
fn first_flow_id(source: &str) -> Option<&str> {
    let bytes = source.as_bytes();
    (0..bytes.len()).find_map(|at| {
        if bytes[at] != b'#' {
            return None;
        }
        let digits = bytes[at + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        (digits > 0).then(|| &source[at..at + 1 + digits])
    })
}

/// One side of Diff, filled with a body of the flow (`diffSide`).
pub fn diff_side(flow: &FlowDetail, part: ComparePart) -> CompareSide {
    let body = match part {
        ComparePart::Request => flow.request_body.as_ref(),
        ComparePart::Response => flow.response_body.as_ref(),
    };
    let text = body.and_then(|body| body.text.as_deref()).unwrap_or("");
    CompareSide {
        text: pretty_json(text),
        source: flow_source(
            part,
            flow.summary.id,
            &flow.summary.method,
            &flow.summary.url,
        ),
    }
}

fn toast(ui: &Entity<Ui>, message: String, cx: &mut App) {
    ui.update(cx, |ui, cx| ui.show_toast(message, cx));
}

/// Opens Diff with the bodies of two flows side by side, the older one on the left
/// (`diffFlows`).
pub fn diff_flows(ids: [u64; 2], part: ComparePart, ui: &Entity<Ui>, cx: &mut App) {
    let (first, second) = (ids[0].min(ids[1]), ids[0].max(ids[1]));
    let host = bridge::host(cx);
    let (a, b) = (host.get_flow(first), host.get_flow(second));
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        (None, None) => {
            return toast(ui, "These flows are no longer captured".to_string(), cx);
        }
        (a, _) => {
            let gone = if a.is_some() { second } else { first };
            return toast(ui, format!("Flow #{gone} is no longer captured"), cx);
        }
    };
    let compare = Compare::global(cx);
    compare.update(cx, |compare, cx| {
        compare.load_both(diff_side(&a, part), diff_side(&b, part), cx)
    });
    ui.update(cx, |ui, cx| ui.set_view(View::Diff, cx));
}

/// The two selected flows, when exactly two are.
fn two_selected(ui: &Entity<Ui>, cx: &App) -> Option<[u64; 2]> {
    match ui.read(cx).selected() {
        [a, b] => Some([*a, *b]),
        _ => None,
    }
}

/// `diff with…` on one flow: its answer goes on the left side and Diff opens, waiting for
/// the other side. With exactly two flows selected in the table, those two are compared
/// (`diffWith`). Called by the inspector's `diff with…` and ⌥D (WP10, WP12).
#[allow(dead_code)]
pub fn diff_with(id: u64, ui: &Entity<Ui>, cx: &mut App) {
    if let Some(ids) = two_selected(ui, cx) {
        return diff_flows(ids, ComparePart::Response, ui, cx);
    }
    let Some(detail) = bridge::host(cx).get_flow(id) else {
        return toast(ui, format!("Flow #{id} is no longer captured"), cx);
    };
    let compare = Compare::global(cx);
    compare.update(cx, |compare, cx| {
        compare.load(Side::Left, diff_side(&detail, ComparePart::Response), cx)
    });
    ui.update(cx, |ui, cx| ui.set_view(View::Diff, cx));
}

/// The `diff` command (`diff` of commands.ts): two flows by id, else the two selected,
/// else Diff as it is.
/// Whether the flows are there is the list's say (`useFlows.byId`), not the engine's.
pub fn diff_command(
    a: Option<u64>,
    b: Option<u64>,
    flows: &Entity<Flows>,
    ui: &Entity<Ui>,
    cx: &mut App,
) {
    if let (Some(a), Some(b)) = (a, b) {
        let by_id = &flows.read(cx).by_id;
        let missing: Vec<u64> = [a, b]
            .into_iter()
            .filter(|id| !by_id.contains_key(id))
            .collect();
        if !missing.is_empty() {
            let message = if missing.len() == 2 {
                format!("No flows #{a} and #{b}")
            } else {
                format!("No flow #{}", missing[0])
            };
            return toast(ui, message, cx);
        }
        return diff_flows([a, b], ComparePart::Response, ui, cx);
    }
    if let Some(ids) = two_selected(ui, cx) {
        return diff_flows(ids, ComparePart::Response, ui, cx);
    }
    ui.update(cx, |ui, cx| ui.set_view(View::Diff, cx));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn side(text: &str, source: &str) -> CompareSide {
        CompareSide {
            text: text.into(),
            source: source.into(),
        }
    }

    #[test]
    fn the_summary_names_the_flows_of_the_sides() {
        assert_eq!(summary("", ""), "two JSON bodies");
        assert_eq!(summary("/tmp/a.json", ""), "two JSON bodies");
        assert_eq!(
            summary(
                "Response #12 · GET https://a.test/",
                "Response #14 · GET https://a.test/"
            ),
            "#12 #14"
        );
        assert_eq!(summary("", "Request #3 · POST https://a.test/#x"), "#3");
    }

    #[gpui::test]
    fn loading_a_flow_side_takes_its_part(cx: &mut TestAppContext) {
        let compare = cx.new(|_| Compare::default());
        compare.update(cx, |c, cx| {
            c.load(
                Side::Right,
                side("{}", "Request #4 · POST https://a.test/"),
                cx,
            );
            assert_eq!(c.part, ComparePart::Request);
            assert_eq!(
                c.right.origin,
                SideOrigin::Flow {
                    id: 4,
                    part: ComparePart::Request
                }
            );
            assert_eq!(c.right.original, "{}");
            // A file keeps the part.
            c.load(Side::Left, side("[]", "/tmp/a.json"), cx);
            assert_eq!(c.part, ComparePart::Request);
        });
    }

    #[gpui::test]
    fn two_flows_leave_editing_and_take_the_left_part(cx: &mut TestAppContext) {
        let compare = cx.new(|_| Compare::default());
        compare.update(cx, |c, cx| {
            c.set_editing(true, cx);
            c.load_both(
                side("1", "Response #1 · GET https://a.test/"),
                side("2", "Request #2 · GET https://a.test/"),
                cx,
            );
            assert!(!c.editing);
            assert_eq!(c.part, ComparePart::Response);
        });
    }

    #[gpui::test]
    fn detach_keeps_the_text_and_swap_trades_sides(cx: &mut TestAppContext) {
        let compare = cx.new(|_| Compare::default());
        compare.update(cx, |c, cx| {
            c.load(Side::Left, side("{\"a\":1}", "/tmp/a.json"), cx);
            c.set_text(Side::Left, "{\"a\":2}".into(), cx);
            c.detach(Side::Left, cx);
            assert_eq!(c.left.text, "{\"a\":2}");
            assert_eq!(c.left.source, "");
            assert_eq!(c.left.origin, SideOrigin::Pasted);
            c.swap(cx);
            assert_eq!(c.right.text, "{\"a\":2}");
            assert_eq!(c.left.text, "");
        });
    }
}
