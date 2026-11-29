//! Bundled assets. The fonts replace `@fontsource/ibm-plex-sans` and
//! `@fontsource/ibm-plex-mono` (`src/main.tsx` loads weights 400, 500 and 600 of each);
//! the files are the TTFs of github.com/IBM/plex, under the OFL (assets/fonts/OFL.txt).
//! WP6 adds the lucide icons the UI uses under `icons/`.

use gpui::{App, AssetSource, SharedString};
use std::borrow::Cow;

pub const SANS: &str = "IBM Plex Sans";
pub const MONO: &str = "IBM Plex Mono";

/// Every file this app bundles, by the path an `AssetSource` is asked for.
const FILES: [(&str, &[u8]); 6] = [
    (
        "fonts/IBMPlexSans-Regular.ttf",
        include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
    ),
    (
        "fonts/IBMPlexSans-Medium.ttf",
        include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"),
    ),
    (
        "fonts/IBMPlexSans-SemiBold.ttf",
        include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    ),
    (
        "fonts/IBMPlexMono-Regular.ttf",
        include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    ),
    (
        "fonts/IBMPlexMono-Medium.ttf",
        include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
    ),
    (
        "fonts/IBMPlexMono-SemiBold.ttf",
        include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf"),
    ),
];

/// The app's asset source: its own files, then gpui-component's icons, which its
/// widgets draw through `IconName` (the checkbox tick, the dialog close).
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match FILES.iter().find(|(name, _)| *name == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(*bytes))),
            None => gpui_kit_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut names: Vec<SharedString> = FILES
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect();
        names.extend(gpui_kit_assets::Assets.list(path)?);
        Ok(names)
    }
}

/// Registers the fonts with the text system. Must run before the first window opens.
pub fn register_fonts(cx: &App) {
    let fonts = FILES
        .iter()
        .filter(|(name, _)| name.starts_with("fonts/"))
        .map(|(_, bytes)| Cow::Borrowed(*bytes))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        // Text still draws, in the system font.
        eprintln!("could not load the IBM Plex fonts: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_its_own_files_and_the_component_icons() {
        let font = Assets.load("fonts/IBMPlexSans-Regular.ttf").unwrap();
        assert!(font.is_some_and(|bytes| !bytes.is_empty()));
        // gpui-component's IconName::Check, drawn in a checked checkbox.
        let icon = Assets.load("icons/check.svg").unwrap();
        assert!(icon.is_some_and(|bytes| bytes.starts_with(b"<svg")));
        assert!(Assets.load("icons/no-such-icon.svg").is_err());
        let listed = Assets.list("fonts/").unwrap();
        assert_eq!(listed.len(), 6);
    }
}
