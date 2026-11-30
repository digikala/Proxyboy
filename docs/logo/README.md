# The Reroute logo

- `mark.svg`: the mark, an R whose leg is a route ending in a dot, on its dark plate. The source for everything else.
- `icon.svg`: the macOS app icon, the mark on Apple's 824 px plate with margins and a shadow. `iconutil` turns its PNG sizes into `crates/reroute-app/packaging/icon.icns`.
- `mark-1024.png`, `icon-1024.png`: rendered copies.

The app's top-bar mark is `crates/reroute-app/assets/mark.svg`: the same vector declared at 44 px, the size it is drawn at on a Retina display, so it is rasterized pixel-exact. Colours are the app's: the lime signal `#C6F135` (as a gradient from `#D6FF4A` to `#B9E52A`) on the dark background `#0A0C0F`.
