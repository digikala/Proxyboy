//! `HowTheAppCallsIt`, from `crates/proxyboy-app/src/screens/expose/
//! how_the_app_calls_it.rs` (HowTheAppCallsIt.tsx): for an any-host port, how an app
//! puts the port in front of its URLs, with this Mac's address.
//!
//! The app's table keeps its columns and scrolls sideways under 560 px; here a cell
//! wraps within its column instead, so the whole address stays readable.

use proxyboy_logic::expose_parts::TRACE_PATH;
use proxyboy_logic::pairing::endpoint_url;
use proxyboy_logic::platform::THIS_MACHINE;

use super::layout::{caption, lines, paragraph, run, text_width, wrap, Item, Run, Text, Tone};

/// The artboard's examples: what the app wants, and the part of it that follows the port.
const CALLS: [(&str, &str); 3] = [
    (
        "https://api.shop.test/v1/users?page=2",
        "https://api.shop.test/v1/users?page=2",
    ),
    ("the same, in short", "api.shop.test/v1/users?page=2"),
    (
        "http://legacy.shop.test/ping",
        "http://legacy.shop.test/ping",
    ),
];

/// A line of the table: the frame's sides around two cells.
fn row(wants: Text, sends: Text, wants_w: u16, sends_w: u16) -> Text {
    let pad = |line: &Text, w: u16| {
        run(
            " ".repeat(w.saturating_sub(text_width(line)) as usize),
            Tone::Text,
        )
    };
    let mut out = vec![run("│ ", Tone::Line)];
    let wants_pad = pad(&wants, wants_w);
    out.extend(wants);
    out.push(wants_pad);
    out.push(run("  ", Tone::Text));
    let sends_pad = pad(&sends, sends_w);
    out.extend(sends);
    out.push(sends_pad);
    out.push(run(" │", Tone::Line));
    out
}

fn frame_line(left: &str, right: &str, w: u16) -> Text {
    vec![run(
        format!("{left}{}{right}", "─".repeat(w.saturating_sub(2) as usize)),
        Tone::Line,
    )]
}

/// `· ` and the item's text, wrapped under itself.
fn item(runs: Vec<Run>, w: u16) -> Item {
    let mut wrapped = wrap(&runs, w.saturating_sub(2)).into_iter();
    let mut first = vec![run("· ", Tone::Muted)];
    first.extend(wrapped.next().unwrap_or_default());
    let mut out = vec![(0, first)];
    out.extend(wrapped.map(|line| (2, line)));
    Item::Lines(out, None)
}

/// The section and the notes under it, in `w` columns.
pub fn items(mac: &str, port: u16, w: u16) -> Vec<Item> {
    let endpoint = endpoint_url(mac, port);
    let mut items = vec![caption("How the app calls it")];
    if w >= 16 {
        // `grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)] gap-x-4 px-3.5`, in a frame.
        let inner = w - 4;
        let wants_w = (inner - 2) * 2 / 5;
        let sends_w = inner - 2 - wants_w;
        let mut table = vec![frame_line("┌", "┐", w)];
        table.push(row(
            vec![run("THE APP WANTS", Tone::Faint)],
            vec![run("IT SENDS", Tone::Faint)],
            wants_w,
            sends_w,
        ));
        table.push(frame_line("├", "┤", w));
        for (wants, rest) in CALLS {
            let left = wrap(&[run(wants, Tone::Muted)], wants_w);
            let right = wrap(
                &[
                    run(format!("{endpoint}/"), Tone::Signal),
                    run(rest, Tone::Text),
                ],
                sends_w,
            );
            for i in 0..left.len().max(right.len()) {
                table.push(row(
                    left.get(i).cloned().unwrap_or_default(),
                    right.get(i).cloned().unwrap_or_default(),
                    wants_w,
                    sends_w,
                ));
            }
        }
        table.push(frame_line("└", "┘", w));
        items.push(lines(0, table, None));
    }
    items.push(paragraph(
        0,
        vec![run(
            "One line in the app: put the lime part in front of the original URL. Capture lists each call under its real server, and mocks, redirects and scripts written for the real URL still apply.",
            Tone::Muted,
        )],
        w,
    ));
    // The list is the section's sibling in the editor's column.
    items.push(super::layout::gap());
    items.push(item(
        vec![run(
            "Redirects and cookies come back in the port's terms, so the app stays on the port.",
            Tone::Muted,
        )],
        w,
    ));
    items.push(item(
        vec![
            run("Trace lines go to ", Tone::Muted),
            run(format!("{endpoint}{TRACE_PATH}"), Tone::Text),
        ],
        w,
    ));
    items.push(item(
        vec![run(
            format!("The app needs permission for plain HTTP to {THIS_MACHINE}. Exposed ports do not carry WebSockets."),
            Tone::Muted,
        )],
        w,
    ));
    items
}
