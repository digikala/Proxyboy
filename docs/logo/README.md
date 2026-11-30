# The Reroute logo

The logo and icon pack, as designed:

- `reroute-flat.svg`: the flat logo, the source: the mark on its dark plate with Apple's icon margins and a shadow. `reroute-flat@2x.png` is its 2048 px render.
- `reroute.icon`: the macOS Icon Composer document (Liquid Glass) the app icon is made from. `reroute-macos-1024.png` is its flat render.
- `crates/reroute-app/packaging/icon.icns` and `icon.ico`: the macOS icon set and the Windows icon the bundle ships. `icon.ico` is not the macOS artwork: Windows draws app icons edge to edge, so Apple's margins looked like padding in the taskbar. It is `mark.svg` (below), the plate without margins, drawn at each size by `cargo xtask windows-icon` (`xtask/src/windows_icon.rs`); run that again when the logo changes. On Windows, `crates/reroute-app/build.rs` links `icon.ico` into `Reroute.exe` (through `packaging/reroute.rc`) as icon 1, the one gpui loads for the window and the taskbar.
- `crates/reroute-app/assets/mark.svg`: the top-bar mark, the flat logo without its shadow and margins, declared at 44 px, the size it is drawn at on a Retina display, so it is rasterized pixel-exact.

Colours are the app's: the lime signal `#C6F135` on the dark background `#0A0C0F`.
