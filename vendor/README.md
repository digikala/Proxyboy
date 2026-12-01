# vendor

Patched copies of dependencies, used through `[patch.crates-io]` in the workspace `Cargo.toml`. They are not workspace members, so the workspace's checks and lints skip them.

## gpui-pre-windows 0.3.15

gpui's Windows platform, as published on crates.io, with one change in `src/direct_write.rs`: right-to-left text (Arabic, Persian, Hebrew) is placed right to left.

DirectWrite gives the glyphs of a right-to-left run in reading order and draws them leftwards from the run's right edge. The published `DrawGlyphRun` placed every run left to right, so the letters were joined correctly but drawn in reverse. The patched one:

- places each run where DirectWrite says it is (the baseline origin: the left edge of a left-to-right run, the right edge of a right-to-left one) and not after the run drawn before it, because the runs come in string order: without this the words of a Persian sentence stay in reverse
- places the glyphs of a run with an odd bidi level leftwards from that right edge
- hands the runs, and the glyphs in each, on in visual order (left to right, as CoreText does on macOS)
- lets the UTF-16 to UTF-8 index converter go backwards (`seek_to_utf16_ix`)
- adds the test `right_to_left_runs_are_placed_right_to_left`, and takes the three Hebrew lines out of `tabs_preserve_native_advances_and_cursor`, which expected the reversed drawing

gpui's caret and selection maths are fixed in gpui-pre itself, below. They need nothing more from this crate; the test `carets_follow_right_to_left_text_as_it_is_shown` runs them on Persian that DirectWrite shaped: where the caret is drawn, where a press lands, and where Left and Right go.

Run its tests with `cargo test -p gpui-pre-windows` (Windows only).

Remove the folder and the `[patch.crates-io]` entry when a gpui-pre release has the fix, or when the pinned gpui-pre version changes: the patch only applies to exactly 0.3.15.

## gpui-pre 0.3.15

gpui itself, as published on crates.io, without its `examples/` (5 MB, and their `[[example]]` entries in `Cargo.toml`), with two files changed: `src/text_system/line_layout.rs`, and `src/text_system/line.rs` for the last point below.

A shaped line holds its glyphs from left to right, each with the index of its character in the text. In right-to-left text those indices go down along the line. The published `x_for_index` and `closest_index_for_x` took them to go up, so in Persian or Arabic every caret was drawn at the left end of the run and a press landed on the wrong character: the text could not be selected with the mouse, and the caret did not seem to move. The patched file:

- `x_for_index` finds the character by its index, wherever its glyph is, and gives its right edge when it is part of a right-to-left run (a run is right-to-left where the text goes on to the left)
- `closest_index_for_x` finds the glyph under the press and gives the boundary on the nearer side of it, which in a right-to-left run is the later one on the left
- inside a right-to-left ligature ("لا") a caret has its share of the glyph
- a right-to-left letter alone in a line, or between two spaces, has no neighbor whose index shows the direction: `ShapedLine`, which has the text, has its own `x_for_index`, `closest_index_for_x` and `index_beside` that tell it by the letter (`is_rtl_letter`)
- adds `index_beside`: the character boundary one step to the left or right of another on screen, for the arrow keys; `None` for a line that is all left to right

The published 0.3.15 has none of this, and gpui-kit's issue 4194 (the same report, still open) asks for the fix inside the input.

Left-to-right lines give what they gave before, except that a press on the left half of a line's last glyph now lands before it and not after it.

## gpui-base 0.12.0

gpui-component's editing engine, as published, with Left and Right (and with Shift) changed to move on screen in a row that has right-to-left text. The published ones move in the order of the text, which in Persian is the other way from the key. The changes, each marked "for Reroute" in the source:

- `src/input/base/movement.rs`: `left` and `right` try `move_beside` first; `offset_beside` asks the row for the boundary beside the caret, and at the edge of the row goes on to the row the text continues on
- `src/input/base/state.rs`: `select_left` and `select_right` use `offset_beside`
- `src/input/editor/display_map/text_wrapper.rs` and `inline_line.rs`: `index_beside`, which finds the visual row and hands on to gpui's

Rows that are all left to right take the published path. Not changed: ⌥ with the arrows still moves by word in the order of the text, and a selection that spans a left-to-right and a right-to-left run is drawn as one box between its two ends.

The tests of both are in the app, where they can run (the published crates do not build their own): `widgets/text_input.rs` shapes real Persian with CoreText and walks it with the keys and the mouse, and checks the layout maths on lines made by hand.

As above, both apply to exactly these versions: when the pinned gpui-pre or gpui-component version changes, copy the new crate here and make the same changes again, or drop the folder and its `[patch.crates-io]` entry if the release has the fix.
