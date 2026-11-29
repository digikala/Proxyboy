//! The menu bar. Ported from `src-tauri/src/menu.rs` (the menus, their items and keys)
//! and `src/features/menu.ts` (what the check marks and labels show, and what choosing an
//! item does). The labels, ids and accelerators are `logic::menu`'s table.
//!
//! The menu holds no state of the app: `MenuBar` watches `Ui`, `AppModel` and the theme,
//! and sets the menus again whenever `MenuState` changes. An item that a key also does
//! (⌘K, ⌘F, ⌘,, ⌘N, ⌘S) is that key's action, dispatched to where the focus is as a press
//! of the key would be (menu.ts plays the key back). Find is the one whose key means
//! something else in a code view: the frame plays ⌘F back there (`views::frame`, `find`).
//! The others are `MenuCommand`s, run by `commands::run_command` as the command bar runs
//! them.

use gpui::{
    App, AppContext as _, Context, Entity, Menu, MenuItem, OsAction, Subscription, SystemMenuType,
};
use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

use crate::actions::{
    About, BringAllToFront, CloseWindow, Find, Hide, HideOthers, MenuCommand, Minimize, NewRule,
    OpenDocs, OpenSettings, OpenWebsite, Quit, Save, ShowAll, ToggleCommandBar, Zoom,
};
use crate::commands::{self, Stores};
use crate::model::app::AppModel;
use crate::model::ui::{DetailLayout, Ui};
use crate::theme::AppTheme;
use proxyboy_logic::command::LayoutChoice;
use proxyboy_logic::menu::{
    capturing_item, is_checked, menu_themes, MenuAction, MenuContext, MenuState, MENU_ITEMS,
    THEME_ITEM_PREFIX,
};

/// The app's name in the menus (Tauri's `package_info().name`).
const NAME: &str = "Proxyboy";
pub const WEBSITE_URL: &str = "https://hexboy.github.io/Proxyboy-website/";
pub const DOCS_URL: &str = "https://hexboy.github.io/Proxyboy-website/docs/";

fn layout_choice(layout: DetailLayout) -> LayoutChoice {
    match layout {
        DetailLayout::Right => LayoutChoice::Right,
        DetailLayout::Bottom => LayoutChoice::Bottom,
        DetailLayout::Hidden => LayoutChoice::Hidden,
    }
}

/// `menuState` of menu.ts.
pub fn menu_state(ui: &Ui, app: &AppModel, cx: &App) -> MenuState {
    MenuState {
        capturing: app.status.as_ref().map(|status| status.engine.capturing),
        theme: cx.global::<AppTheme>().choice,
        themes: menu_themes(),
        layout: layout_choice(ui.detail_layout),
        sources: ui.sources_visible,
        follow: ui.follow,
        agents: app.mcp.as_ref().is_some_and(|mcp| mcp.enabled),
    }
}

fn label(id: &str) -> &'static str {
    MENU_ITEMS
        .iter()
        .find(|item| item.id == id)
        .map_or("", |item| item.label)
}

/// A fixed item that runs a command, with its check mark when it has one.
fn command_item(id: &'static str, state: &MenuState) -> MenuItem {
    let item = MenuItem::action(label(id), MenuCommand::new(id));
    match is_checked(id, state) {
        Some(checked) => item.checked(checked),
        None => item,
    }
}

/// The menus of `menu::install`, as `state` shows them.
pub fn menus(state: &MenuState) -> Vec<Menu> {
    let item = |id: &'static str| command_item(id, state);
    let (capturing, enabled) = capturing_item(state.capturing);
    let themes = state.themes.iter().map(|theme| {
        let id = format!("{THEME_ITEM_PREFIX}{}", theme.id.key());
        let checked = is_checked(&id, state).unwrap_or(false);
        MenuItem::action(theme.label.clone(), MenuCommand::new(id)).checked(checked)
    });
    vec![
        Menu::new(NAME).items([
            MenuItem::action(format!("About {NAME}"), About),
            item("update"),
            MenuItem::separator(),
            MenuItem::action(label("settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(format!("Hide {NAME}"), Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action(format!("Quit {NAME}"), Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action(label("new-rule"), NewRule),
            MenuItem::action(label("save"), Save),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        // The standard editing items act on the focused field (gpui-component's input
        // actions), as Tauri's predefined items do in the web view's fields.
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(label("find"), Find),
        ]),
        Menu::new("View").items([
            MenuItem::action(label("command-bar"), ToggleCommandBar),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("Theme").items(themes)),
            MenuItem::separator(),
            item("layout-right"),
            item("layout-bottom"),
            item("layout-hidden"),
            MenuItem::separator(),
            item("sources"),
            item("follow"),
            // AppKit adds Enter Full Screen (⌃⌘F) to a menu called View by itself, as it
            // did for Tauri's predefined item.
        ]),
        Menu::new("Tools").items([
            item("tool-mock"),
            item("tool-redirect"),
            item("tool-script"),
            item("tool-expose"),
            item("tool-pair"),
            MenuItem::separator(),
            item("tool-diff"),
            item("tool-trace"),
            MenuItem::separator(),
            item("tool-connect"),
        ]),
        Menu::new("Capture").items([
            item("show-capture"),
            MenuItem::separator(),
            // Disabled until the status says whether the proxy is capturing.
            MenuItem::action(capturing, MenuCommand::new("capturing")).disabled(!enabled),
            // ⌘⌫ is not given: in a text field it deletes to the start of the line.
            item("clear"),
            MenuItem::separator(),
            item("skip"),
            item("agents"),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::separator(),
            MenuItem::action("Bring All to Front", BringAllToFront),
        ]),
        Menu::new("Help").items([
            MenuItem::action(format!("{NAME} Website"), OpenWebsite),
            MenuItem::action(format!("{NAME} Docs"), OpenDocs),
        ]),
    ]
}

/// Keeps the menu bar in step with the app (menu.ts `startMenu`'s `report`).
pub struct MenuBar {
    ui: Entity<Ui>,
    app: Entity<AppModel>,
    shown: Option<MenuState>,
    _subscriptions: Vec<Subscription>,
}

impl MenuBar {
    pub fn start(ui: Entity<Ui>, app: Entity<AppModel>, cx: &mut App) -> Entity<MenuBar> {
        let bar = cx.new(|cx: &mut Context<MenuBar>| MenuBar {
            _subscriptions: vec![
                cx.observe(&ui, |this, _, cx| this.report(cx)),
                cx.observe(&app, |this, _, cx| this.report(cx)),
                cx.observe_global::<AppTheme>(|this, cx| this.report(cx)),
            ],
            ui,
            app,
            shown: None,
        });
        bar.update(cx, |bar, cx| bar.report(cx));
        bar
    }

    fn report(&mut self, cx: &mut Context<Self>) {
        let state = menu_state(self.ui.read(cx), self.app.read(cx), cx);
        if self.shown.as_ref() == Some(&state) {
            return;
        }
        cx.set_menus(menus(&state));
        self.shown = Some(state);
    }
}

/// menu.ts `choose`: what a `MenuCommand` does now.
pub fn choose(id: &str, stores: &Stores, cx: &mut App) {
    let (ui, app) = (&stores.ui, &stores.app);
    // The update dialog is modal; the menu waits for it like the keys do.
    if ui.read(cx).dialog.is_some() {
        return;
    }
    let now = MenuContext::from(&menu_state(ui.read(cx), app.read(cx), cx));
    match proxyboy_logic::menu::menu_action(id, &now) {
        None => {}
        // The items of keys are their keys' actions (`menus`); an id given anyway goes
        // the same way.
        Some(MenuAction::Key(key)) => match key {
            ',' => cx.dispatch_action(&OpenSettings),
            'n' => cx.dispatch_action(&NewRule),
            's' => cx.dispatch_action(&Save),
            'f' => cx.dispatch_action(&Find),
            'k' => cx.dispatch_action(&ToggleCommandBar),
            _ => {}
        },
        Some(MenuAction::Command(command)) => {
            // What the item opens is not for the command bar's line, so it does not stay
            // over it.
            ui.update(cx, |ui, cx| {
                if ui.command_open {
                    ui.set_command_open(false, cx);
                }
            });
            commands::run_command(command, None, stores, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeChoice;

    fn state() -> MenuState {
        MenuState {
            capturing: None,
            theme: ThemeChoice::System,
            themes: menu_themes(),
            layout: LayoutChoice::Right,
            sources: true,
            follow: false,
            agents: false,
        }
    }

    fn names(menu: &Menu) -> Vec<String> {
        menu.items
            .iter()
            .map(|item| match item {
                MenuItem::Separator => "-".to_string(),
                MenuItem::Submenu(menu) => format!("{} >", menu.name),
                MenuItem::SystemMenu(menu) => format!("{} >", menu.name),
                MenuItem::Action {
                    name,
                    checked,
                    disabled,
                    ..
                } => format!(
                    "{name}{}{}",
                    if *checked { " [x]" } else { "" },
                    if *disabled { " (off)" } else { "" }
                ),
            })
            .collect()
    }

    #[test]
    fn the_menus_are_those_of_menu_rs() {
        let menus = menus(&state());
        let titles: Vec<&str> = menus.iter().map(|m| m.name.as_ref()).collect();
        assert_eq!(
            titles,
            ["Proxyboy", "File", "Edit", "View", "Tools", "Capture", "Window", "Help"]
        );
        assert_eq!(
            names(&menus[5]),
            [
                "Show Capture",
                "-",
                "Pause Capture (off)",
                "Clear Flows and Trace Lines",
                "-",
                "Skip Hosts…",
                "Let AI Agents Connect"
            ]
        );
        assert_eq!(
            names(&menus[3]),
            [
                "Command Bar",
                "-",
                "Theme >",
                "-",
                "Inspector on the Right [x]",
                "Inspector at the Bottom",
                "Inspector Hidden",
                "-",
                "Sources Column [x]",
                "Follow the Newest Flow",
            ]
        );
        let MenuItem::Submenu(theme) = &menus[3].items[2] else {
            panic!("theme submenu")
        };
        assert_eq!(names(theme).last().unwrap(), "Match macOS [x]");
    }

    #[test]
    fn the_capture_item_follows_the_state() {
        let paused = MenuState {
            capturing: Some(false),
            ..state()
        };
        assert_eq!(names(&menus(&paused)[5])[2], "Resume Capture");
    }

    #[test]
    fn every_fixed_item_is_in_a_menu() {
        let all: Vec<String> = menus(&state()).iter().flat_map(names).collect();
        for item in MENU_ITEMS {
            assert!(
                all.iter().any(|name| name.starts_with(item.label)),
                "{}",
                item.id
            );
        }
    }
}
