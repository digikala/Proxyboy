//! The menu bar. Items that only the window knows how to do are sent to it as one
//! `menu` event carrying the item's id (`src/features/menu.ts` turns that into a command
//! of the command bar); the window in turn reports what the check marks and labels have
//! to show through `set_menu_state`. The menu itself holds no state of the app.

use crate::system::run;
use serde::Deserialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{AboutMetadata, CheckMenuItem, CheckMenuItemBuilder, Menu, MenuBuilder, MenuEvent, MenuItem, MenuItemBuilder, PredefinedMenuItem, Submenu, SubmenuBuilder};
use tauri::{App, AppHandle, Emitter, Manager, State, Wry};

/// The event the window hears a menu item on. Mirrors `onMenu` in `src/lib/backend.tauri.ts`.
const MENU_EVENT: &str = "menu";

/// The ids the window acts on. `src/lib/menu.ts` maps each of them, and its test reads
/// this block to make sure none is missing there.
pub mod id {
    pub const SETTINGS: &str = "settings";
    pub const UPDATE: &str = "update";
    pub const NEW_RULE: &str = "new-rule";
    pub const SAVE: &str = "save";
    pub const FIND: &str = "find";
    pub const COMMAND_BAR: &str = "command-bar";
    pub const LAYOUT_RIGHT: &str = "layout-right";
    pub const LAYOUT_BOTTOM: &str = "layout-bottom";
    pub const LAYOUT_HIDDEN: &str = "layout-hidden";
    pub const SOURCES: &str = "sources";
    pub const FOLLOW: &str = "follow";
    pub const MOCK: &str = "tool-mock";
    pub const REDIRECT: &str = "tool-redirect";
    pub const SCRIPT: &str = "tool-script";
    pub const EXPOSE: &str = "tool-expose";
    pub const PAIR: &str = "tool-pair";
    pub const DIFF: &str = "tool-diff";
    pub const TRACE: &str = "tool-trace";
    pub const CONNECT: &str = "tool-connect";
    pub const SHOW_CAPTURE: &str = "show-capture";
    pub const CAPTURING: &str = "capturing";
    pub const CLEAR: &str = "clear";
    pub const SKIP: &str = "skip";
    pub const AGENTS: &str = "agents";
}

/// A theme item's id is this and the theme's id. The themes come from the window
/// (`src/lib/theme.ts` is where they are listed), so this side never names one.
const THEME_PREFIX: &str = "theme:";

// Links need no window: they are opened from here.
const WEBSITE: &str = "website";
const DOCS: &str = "docs";
const WEBSITE_URL: &str = "https://hexboy.github.io/Proxyboy-website/";
const DOCS_URL: &str = "https://hexboy.github.io/Proxyboy-website/docs/";

/// What the menu shows that can change, as the window has it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MenuState {
    /// None until the proxy's status is known.
    pub capturing: Option<bool>,
    /// The theme chosen, one of `themes`.
    pub theme: String,
    pub themes: Vec<ThemeItem>,
    /// `right`, `bottom` or `hidden`.
    pub layout: String,
    pub sources: bool,
    pub follow: bool,
    pub agents: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct ThemeItem {
    pub id: String,
    pub label: String,
}

/// The items whose look follows the app, kept to be changed later.
pub struct AppMenu {
    capturing: MenuItem<Wry>,
    layouts: [(&'static str, CheckMenuItem<Wry>); 3],
    sources: CheckMenuItem<Wry>,
    follow: CheckMenuItem<Wry>,
    agents: CheckMenuItem<Wry>,
    theme_menu: Submenu<Wry>,
    shown: Mutex<Shown>,
}

#[derive(Default)]
struct Shown {
    /// The state last reported. A click on a check item flips its mark by itself, before the
    /// window has decided anything, so this is applied again after every click.
    state: Option<MenuState>,
    /// The theme items, built when the window first names its themes.
    themes: Vec<ThemeItem>,
    theme_items: Vec<CheckMenuItem<Wry>>,
}

fn item(app: &App, id: &str, text: &str, accelerator: Option<&str>) -> tauri::Result<MenuItem<Wry>> {
    let builder = MenuItemBuilder::with_id(id, text);
    match accelerator {
        Some(keys) => builder.accelerator(keys).build(app),
        None => builder.build(app),
    }
}

fn check(app: &App, id: &str, text: &str, accelerator: Option<&str>) -> tauri::Result<CheckMenuItem<Wry>> {
    let builder = CheckMenuItemBuilder::with_id(id, text);
    match accelerator {
        Some(keys) => builder.accelerator(keys).build(app),
        None => builder.build(app),
    }
}

/// Builds the menu bar, sets it for the app and keeps the items that change.
///
/// Accelerators the web view also handles (⌘K, ⌘F, ⌘,, ⌘N, ⌘S) are given here so that the
/// menu shows them; the window plays such an item back as that key, so a press reaches
/// the same handler whichever of the two gets it first.
pub fn install(app: &mut App) -> tauri::Result<()> {
    let name = app.package_info().name.clone();
    let config = app.config();
    let about = AboutMetadata {
        name: Some(name.clone()),
        version: Some(app.package_info().version.to_string()),
        copyright: config.bundle.copyright.clone(),
        authors: config.bundle.publisher.clone().map(|p| vec![p]),
        ..Default::default()
    };

    let app_menu = SubmenuBuilder::new(app, &name)
        .item(&PredefinedMenuItem::about(app, Some(&format!("About {name}")), Some(about))?)
        .item(&item(app, id::UPDATE, "Check for Updates…", None)?)
        .separator()
        .item(&item(app, id::SETTINGS, "Settings…", Some("CmdOrCtrl+,"))?)
        .separator()
        .services()
        .separator()
        .item(&PredefinedMenuItem::hide(app, Some(&format!("Hide {name}")))?)
        .hide_others()
        .show_all()
        .separator()
        .item(&PredefinedMenuItem::quit(app, Some(&format!("Quit {name}")))?)
        .build()?;

    let file_menu = SubmenuBuilder::new(app, "File")
        .item(&item(app, id::NEW_RULE, "New Rule", Some("CmdOrCtrl+N"))?)
        .item(&item(app, id::SAVE, "Save", Some("CmdOrCtrl+S"))?)
        .separator()
        .close_window()
        .build()?;

    // Undo to Select All must stay the predefined items: they are what makes the
    // standard editing keys work in the web view's fields.
    let edit_menu = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .separator()
        .item(&item(app, id::FIND, "Find…", Some("CmdOrCtrl+F"))?)
        .build()?;

    let theme_menu = SubmenuBuilder::new(app, "Theme").build()?;
    let layouts = [
        ("right", check(app, id::LAYOUT_RIGHT, "Inspector on the Right", None)?),
        ("bottom", check(app, id::LAYOUT_BOTTOM, "Inspector at the Bottom", None)?),
        ("hidden", check(app, id::LAYOUT_HIDDEN, "Inspector Hidden", None)?),
    ];
    let sources = check(app, id::SOURCES, "Sources Column", Some("Alt+CmdOrCtrl+S"))?;
    let follow = check(app, id::FOLLOW, "Follow the Newest Flow", None)?;
    let view_menu = SubmenuBuilder::new(app, "View")
        .item(&item(app, id::COMMAND_BAR, "Command Bar", Some("CmdOrCtrl+K"))?)
        .separator()
        .item(&theme_menu)
        .separator()
        .items(&[&layouts[0].1, &layouts[1].1, &layouts[2].1])
        .separator()
        .item(&sources)
        .item(&follow)
        .separator()
        .fullscreen()
        .build()?;

    let tools_menu = SubmenuBuilder::new(app, "Tools")
        .item(&item(app, id::MOCK, "Mock", Some("CmdOrCtrl+1"))?)
        .item(&item(app, id::REDIRECT, "Redirect", Some("CmdOrCtrl+2"))?)
        .item(&item(app, id::SCRIPT, "Scripting", Some("CmdOrCtrl+3"))?)
        .item(&item(app, id::EXPOSE, "Expose", Some("CmdOrCtrl+4"))?)
        .item(&item(app, id::PAIR, "Pair a Device", None)?)
        .separator()
        .item(&item(app, id::DIFF, "Diff", Some("CmdOrCtrl+5"))?)
        .item(&item(app, id::TRACE, "Trace", Some("CmdOrCtrl+6"))?)
        .separator()
        .item(&item(app, id::CONNECT, "Connect", Some("CmdOrCtrl+7"))?)
        .build()?;

    // Disabled until the window says whether the proxy is capturing.
    let capturing = MenuItemBuilder::with_id(id::CAPTURING, "Pause Capture").accelerator("Shift+CmdOrCtrl+R").enabled(false).build(app)?;
    let agents = check(app, id::AGENTS, "Let AI Agents Connect", None)?;
    let capture_menu = SubmenuBuilder::new(app, "Capture")
        .item(&item(app, id::SHOW_CAPTURE, "Show Capture", Some("CmdOrCtrl+0"))?)
        .separator()
        .item(&capturing)
        // ⌘⌫ is not given: in a text field it deletes to the start of the line.
        .item(&item(app, id::CLEAR, "Clear Flows and Trace Lines", None)?)
        .separator()
        .item(&item(app, id::SKIP, "Skip Hosts…", None)?)
        .item(&agents)
        .build()?;

    let window_menu = SubmenuBuilder::new(app, "Window").minimize().maximize().separator().bring_all_to_front().build()?;

    let help_menu = SubmenuBuilder::new(app, "Help")
        .item(&item(app, WEBSITE, &format!("{name} Website"), None)?)
        .item(&item(app, DOCS, &format!("{name} Docs"), None)?)
        .build()?;

    let menu: Menu<Wry> = MenuBuilder::new(app)
        .items(&[&app_menu, &file_menu, &edit_menu, &view_menu, &tools_menu, &capture_menu, &window_menu, &help_menu])
        .build()?;
    app.set_menu(menu)?;
    #[cfg(target_os = "macos")]
    {
        window_menu.set_as_windows_menu_for_nsapp()?;
        help_menu.set_as_help_menu_for_nsapp()?;
    }

    app.manage(AppMenu { capturing, layouts, sources, follow, agents, theme_menu, shown: Mutex::new(Shown::default()) });
    app.on_menu_event(on_event);
    Ok(())
}

fn on_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().0.as_str();
    match id {
        WEBSITE => open_link(WEBSITE_URL),
        DOCS => open_link(DOCS_URL),
        _ => {
            if let Some(menu) = app.try_state::<AppMenu>() {
                menu.show_again();
            }
            if let Err(err) = app.emit(MENU_EVENT, id) {
                eprintln!("could not tell the window about the menu item {id}: {err}");
            }
        }
    }
}

fn open_link(url: &'static str) {
    tauri::async_runtime::spawn(async move {
        if let Err(err) = run("/usr/bin/open", [url], Duration::from_secs(10)).await {
            eprintln!("could not open {url}: {err}");
        }
    });
}

fn report(result: tauri::Result<()>) {
    if let Err(err) = result {
        eprintln!("could not update the menu: {err}");
    }
}

impl AppMenu {
    /// Shows `state`. The theme items are built again only when the list of themes changes.
    fn show(&self, app: &AppHandle, state: MenuState) {
        // The items' setters run on the main thread and wait for it, so no lock is held
        // while they are called.
        let rebuild = {
            let shown = self.shown.lock().unwrap();
            shown.themes != state.themes
        };
        if rebuild {
            let old = std::mem::take(&mut self.shown.lock().unwrap().theme_items);
            for item in &old {
                report(self.theme_menu.remove(item));
            }
            let mut items = Vec::new();
            for theme in &state.themes {
                match CheckMenuItemBuilder::with_id(format!("{THEME_PREFIX}{}", theme.id), &theme.label).build(app) {
                    Ok(item) => {
                        report(self.theme_menu.append(&item));
                        items.push(item);
                    }
                    Err(err) => eprintln!("could not add the theme {} to the menu: {err}", theme.id),
                }
            }
            let mut shown = self.shown.lock().unwrap();
            shown.themes = state.themes.clone();
            shown.theme_items = items;
        }
        self.shown.lock().unwrap().state = Some(state);
        self.show_again();
    }

    /// Puts every label and check mark back to the state last reported.
    fn show_again(&self) {
        let (state, theme_items) = {
            let shown = self.shown.lock().unwrap();
            match &shown.state {
                Some(state) => (state.clone(), shown.theme_items.clone()),
                None => return,
            }
        };
        let (text, enabled) = match state.capturing {
            Some(true) => ("Pause Capture", true),
            Some(false) => ("Resume Capture", true),
            None => ("Pause Capture", false),
        };
        report(self.capturing.set_text(text));
        report(self.capturing.set_enabled(enabled));
        let chosen = format!("{THEME_PREFIX}{}", state.theme);
        for item in &theme_items {
            report(item.set_checked(item.id().0 == chosen));
        }
        for (layout, item) in &self.layouts {
            report(item.set_checked(*layout == state.layout));
        }
        report(self.sources.set_checked(state.sources));
        report(self.follow.set_checked(state.follow));
        report(self.agents.set_checked(state.agents));
    }
}

/// The window reports what the menu should show: on start, and whenever it changes.
#[tauri::command]
pub fn set_menu_state(app: AppHandle, menu: State<'_, AppMenu>, menu_state: MenuState) {
    menu.show(&app, menu_state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_state_as_the_window_sends_it() {
        // The shape of `MenuState` in src/lib/menu.ts.
        let json = r#"{"capturing":null,"theme":"system","themes":[{"id":"dark","label":"Dark"},{"id":"system","label":"Match macOS"}],"layout":"bottom","sources":true,"follow":false,"agents":true}"#;
        let state: MenuState = serde_json::from_str(json).unwrap();
        assert_eq!(state.capturing, None);
        assert_eq!(state.theme, "system");
        assert_eq!(state.themes[1], ThemeItem { id: "system".into(), label: "Match macOS".into() });
        assert_eq!(state.layout, "bottom");
        assert!(state.sources && !state.follow && state.agents);

        let capturing: MenuState = serde_json::from_str(&json.replace("\"capturing\":null", "\"capturing\":true")).unwrap();
        assert_eq!(capturing.capturing, Some(true));
    }
}
