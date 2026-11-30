# vendor

Patched copies of dependencies, used through `[patch.crates-io]` in the workspace `Cargo.toml`. They are not workspace members, so the workspace's checks and lints skip them.

## gpui-pre-windows 0.3.14

gpui's Windows platform, as published on crates.io, with one change in `src/direct_write.rs`: right-to-left text (Arabic, Persian, Hebrew) is placed right to left.

DirectWrite gives the glyphs of a right-to-left run in reading order and draws them leftwards from the run's right edge. The published `DrawGlyphRun` placed every run left to right, so the letters were joined correctly but drawn in reverse. The patched one:

- places each run where DirectWrite says it is (the baseline origin: the left edge of a left-to-right run, the right edge of a right-to-left one) and not after the run drawn before it, because the runs come in string order: without this the words of a Persian sentence stay in reverse
- places the glyphs of a run with an odd bidi level leftwards from that right edge
- hands the runs, and the glyphs in each, on in visual order (left to right, as CoreText does on macOS)
- lets the UTF-16 to UTF-8 index converter go backwards (`seek_to_utf16_ix`)
- adds the test `right_to_left_runs_are_placed_right_to_left`, and takes the three Hebrew lines out of `tabs_preserve_native_advances_and_cursor`, which expected the reversed drawing

Not changed: gpui's caret and selection maths (`x_for_index` in gpui-pre itself) still assume left-to-right text, as on macOS, so a caret inside right-to-left text in an input can sit in the wrong place. Text that is only shown is right.

Run its tests with `cargo test -p gpui-pre-windows` (Windows only).

Remove the folder and the `[patch.crates-io]` entry when a gpui-pre release has the fix, or when the pinned gpui-pre version changes: the patch only applies to exactly 0.3.14.
