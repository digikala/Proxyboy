//! The menu bar's items, by the ids `src-tauri/src/menu.rs` gives them: what each one
//! does, and what the menu shows of the app's state. Ported from `src/lib/menu.ts`, plus
//! the labels, accelerators and check marks that `menu.rs` kept on the Rust side of the
//! Tauri shell and that the GPUI menu bar now needs in one place.
//! Pure, like the command bar's language, so it is tested on its own.

use super::command::{CaptureAction, Command, LayoutChoice};
use super::platform::OS;
use crate::theme::choice::theme_choices;
use crate::theme::{ThemeChoice, THEMES};

/// One entry of the Theme submenu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeItem {
    pub id: ThemeChoice,
    pub label: String,
}

/// What the menu shows that can change. Mirrors `MenuState` in src-tauri/src/menu.rs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuState {
    /// None until the proxy's status is known.
    pub capturing: Option<bool>,
    pub theme: ThemeChoice,
    /// The Theme submenu, in order; the menu bar builds its items from this.
    pub themes: Vec<ThemeItem>,
    pub layout: LayoutChoice,
    pub sources: bool,
    pub follow: bool,
    /// Whether AI agents may connect.
    pub agents: bool,
}

/// What an item that flips something needs to know of what is on now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuContext {
    pub capturing: Option<bool>,
    pub follow: bool,
    pub agents: bool,
}

impl From<&MenuState> for MenuContext {
    fn from(state: &MenuState) -> Self {
        MenuContext {
            capturing: state.capturing,
            follow: state.follow,
            agents: state.agents,
        }
    }
}

/// What choosing an item does: a command of the command bar, or a key the window already
/// handles, played back to where the focus is. A key is played back rather than redone
/// here because what it does depends on that place (⌘F in a code view searches the code),
/// and so that the key and the menu item cannot drift apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAction {
    Command(Command),
    /// The letter (or comma) pressed together with ⌘ (Ctrl on Windows).
    Key(char),
}

/// A theme item's id is this and the theme's id (`THEME_PREFIX` in menu.rs).
pub const THEME_ITEM_PREFIX: &str = "theme:";

/// The Theme submenu: every theme of theme.ts, then following macOS.
pub fn menu_themes() -> Vec<ThemeItem> {
    theme_choices()
        .into_iter()
        .map(|choice| match choice {
            ThemeChoice::Theme(id) => ThemeItem {
                id: choice,
                label: THEMES
                    .iter()
                    .find(|t| t.id == id)
                    .map_or_else(String::new, |t| t.label.to_string()),
            },
            ThemeChoice::System => ThemeItem {
                id: choice,
                label: format!("Match {OS}"),
            },
        })
        .collect()
}

/// A fixed item of the menu bar: its id, label and accelerator as `menu::install` builds
/// them (the label of `capturing` flips, see [`capturing_item`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuItemSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub accelerator: Option<&'static str>,
}

const fn spec(
    id: &'static str,
    label: &'static str,
    accelerator: Option<&'static str>,
) -> MenuItemSpec {
    MenuItemSpec {
        id,
        label,
        accelerator,
    }
}

/// Every fixed item, in the order of the menus: App, File, Edit, View, Tools, Capture.
/// The links of the Help menu (`website`, `docs`) and the predefined items (About, Hide,
/// Quit, Undo …) are not here: they do not go through the window.
pub const MENU_ITEMS: [MenuItemSpec; 24] = [
    spec("update", "Check for Updates…", None),
    spec("settings", "Settings…", Some("CmdOrCtrl+,")),
    spec("new-rule", "New Rule", Some("CmdOrCtrl+N")),
    spec("save", "Save", Some("CmdOrCtrl+S")),
    spec("find", "Find…", Some("CmdOrCtrl+F")),
    spec("command-bar", "Command Bar", Some("CmdOrCtrl+K")),
    spec("layout-right", "Inspector on the Right", None),
    spec("layout-bottom", "Inspector at the Bottom", None),
    spec("layout-hidden", "Inspector Hidden", None),
    spec("sources", "Sources Column", Some("Alt+CmdOrCtrl+S")),
    spec("follow", "Follow the Newest Flow", None),
    spec("tool-mock", "Mock", Some("CmdOrCtrl+1")),
    spec("tool-redirect", "Redirect", Some("CmdOrCtrl+2")),
    spec("tool-script", "Scripting", Some("CmdOrCtrl+3")),
    spec("tool-expose", "Expose", Some("CmdOrCtrl+4")),
    spec("tool-pair", "Pair a Device", None),
    spec("tool-diff", "Diff", Some("CmdOrCtrl+5")),
    spec("tool-trace", "Trace", Some("CmdOrCtrl+6")),
    spec("tool-connect", "Connect", Some("CmdOrCtrl+7")),
    spec("show-capture", "Show Capture", Some("CmdOrCtrl+0")),
    spec("capturing", "Pause Capture", Some("Shift+CmdOrCtrl+R")),
    spec("clear", "Clear Flows and Trace Lines", None),
    spec("skip", "Skip Hosts…", None),
    spec("agents", "Let AI Agents Connect", None),
];

/// Every fixed id; the theme items come on top, one per theme.
pub fn menu_ids() -> Vec<&'static str> {
    MENU_ITEMS.iter().map(|item| item.id).collect()
}

fn command(c: Command) -> Option<MenuAction> {
    Some(MenuAction::Command(c))
}

fn key(k: char) -> Option<MenuAction> {
    Some(MenuAction::Key(k))
}

/// What the item with this id does now, or None for an id this window does not know.
pub fn menu_action(id: &str, now: &MenuContext) -> Option<MenuAction> {
    if let Some(rest) = id.strip_prefix(THEME_ITEM_PREFIX) {
        let theme = menu_themes().into_iter().find(|t| t.id.key() == rest)?;
        return command(Command::Theme {
            theme: theme.id.key(),
        });
    }
    match id {
        "settings" => key(','),
        "update" => command(Command::Update),
        "new-rule" => key('n'),
        "save" => key('s'),
        "find" => key('f'),
        "command-bar" => key('k'),
        "layout-right" => command(Command::Layout {
            layout: LayoutChoice::Right,
        }),
        "layout-bottom" => command(Command::Layout {
            layout: LayoutChoice::Bottom,
        }),
        "layout-hidden" => command(Command::Layout {
            layout: LayoutChoice::Hidden,
        }),
        "sources" => command(Command::Sources),
        "follow" => command(Command::Follow { on: !now.follow }),
        "tool-mock" => command(Command::Mock {
            url: None,
            path: None,
        }),
        "tool-redirect" => command(Command::Redirect {
            url: None,
            to: None,
        }),
        "tool-script" => command(Command::Script { url: None }),
        "tool-expose" => command(Command::Expose {
            port: None,
            host: None,
            host_port: None,
        }),
        "tool-pair" => command(Command::Pair { port: None }),
        "tool-diff" => command(Command::Diff { a: None, b: None }),
        "tool-trace" => command(Command::Trace {
            text: String::new(),
        }),
        "tool-connect" => command(Command::Connect { card: None }),
        "show-capture" => command(Command::Capture {
            action: CaptureAction::Show,
        }),
        // Before the status is known there is nothing to flip; the menu has the item
        // disabled then.
        "capturing" => now.capturing.and_then(|on| {
            command(Command::Capture {
                action: if on {
                    CaptureAction::Pause
                } else {
                    CaptureAction::Resume
                },
            })
        }),
        "clear" => command(Command::Capture {
            action: CaptureAction::Clear,
        }),
        "skip" => command(Command::Skip { host: None }),
        "agents" => command(Command::Delegate { on: !now.agents }),
        _ => None,
    }
}

/// The label and enabled state of the capture item (`show_again` in menu.rs): disabled
/// until the window says whether the proxy is capturing.
pub fn capturing_item(capturing: Option<bool>) -> (&'static str, bool) {
    match capturing {
        Some(true) => ("Pause Capture", true),
        Some(false) => ("Resume Capture", true),
        None => ("Pause Capture", false),
    }
}

/// The check mark of an item for this state, or None for an item without one.
pub fn is_checked(id: &str, state: &MenuState) -> Option<bool> {
    if let Some(rest) = id.strip_prefix(THEME_ITEM_PREFIX) {
        return Some(state.theme.key() == rest);
    }
    Some(match id {
        "layout-right" => state.layout == LayoutChoice::Right,
        "layout-bottom" => state.layout == LayoutChoice::Bottom,
        "layout-hidden" => state.layout == LayoutChoice::Hidden,
        "sources" => state.sources,
        "follow" => state.follow,
        "agents" => state.agents,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::command::parse_command;
    use regex::Regex;
    use std::collections::{BTreeMap, BTreeSet};

    /// `src-tauri/src/menu.rs`, until the cutover removes it. The cases that compare with
    /// it are skipped when the file is not there.
    fn rust_source() -> Option<String> {
        std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src-tauri/src/menu.rs"
        ))
        .ok()
    }

    /// The `id` module of menu.rs, as const name → id.
    fn rust_ids(rust: &str) -> BTreeMap<String, String> {
        let start = rust.find("pub mod id {").expect("id module");
        let block = &rust[start..start + rust[start..].find("\n}").expect("end")];
        Regex::new(r#"pub const ([A-Z_]+): &str = "([^"]+)";"#)
            .unwrap()
            .captures_iter(block)
            .map(|m| (m[1].to_string(), m[2].to_string()))
            .collect()
    }

    /// Item id → the accelerator menu.rs gives it.
    fn rust_accelerators(rust: &str) -> BTreeMap<String, String> {
        let ids = rust_ids(rust);
        let mut found = BTreeMap::new();
        let plain = Regex::new(r#"id::([A-Z_]+), "[^"]*", Some\("([^"]+)"\)"#).unwrap();
        let built =
            Regex::new(r#"with_id\(id::([A-Z_]+), "[^"]*"\)\.accelerator\("([^"]+)"\)"#).unwrap();
        for re in [plain, built] {
            for m in re.captures_iter(rust) {
                found.insert(ids[&m[1]].clone(), m[2].to_string());
            }
        }
        found
    }

    fn now() -> MenuContext {
        MenuContext {
            capturing: Some(true),
            follow: false,
            agents: false,
        }
    }

    fn cmd(c: Command) -> Option<MenuAction> {
        Some(MenuAction::Command(c))
    }

    mod menu_ids {
        use super::*;

        #[test]
        fn match_the_ids_menu_rs_builds_the_menu_with() {
            let Some(rust) = rust_source() else { return };
            let theirs: BTreeSet<String> = rust_ids(&rust).into_values().collect();
            let ours: BTreeSet<String> = menu_ids().into_iter().map(String::from).collect();
            assert_eq!(theirs, ours);
        }

        #[test]
        fn name_theme_items_the_way_menu_rs_reads_them() {
            let Some(rust) = rust_source() else { return };
            assert!(rust.contains(&format!(
                "const THEME_PREFIX: &str = \"{THEME_ITEM_PREFIX}\";"
            )));
        }

        #[test]
        fn each_do_something() {
            for id in menu_ids() {
                assert!(menu_action(id, &now()).is_some(), "{id}");
            }
        }

        #[test]
        fn leave_unknown_ids_alone() {
            assert_eq!(menu_action("nonsense", &now()), None);
            assert_eq!(
                menu_action(&format!("{THEME_ITEM_PREFIX}nonsense"), &now()),
                None
            );
        }
    }

    mod menu_commands {
        use super::*;

        /// What an item does is what typing this does.
        const TYPED: [(&str, &str); 19] = [
            ("update", "update"),
            ("layout-right", "layout right"),
            ("layout-bottom", "layout bottom"),
            ("layout-hidden", "layout hidden"),
            ("sources", "sources"),
            ("follow", "follow on"),
            ("tool-mock", "mock"),
            ("tool-redirect", "redirect"),
            ("tool-script", "script"),
            ("tool-expose", "expose"),
            ("tool-pair", "pair"),
            ("tool-diff", "diff"),
            ("tool-trace", "trace"),
            ("tool-connect", "connect"),
            ("show-capture", "capture"),
            ("capturing", "capture pause"),
            ("clear", "capture clear"),
            ("skip", "skip"),
            ("agents", "delegate on"),
        ];

        #[test]
        fn are_the_commands_the_command_bar_makes() {
            for (id, input) in TYPED {
                let typed = parse_command(input).command.expect(input);
                assert_eq!(menu_action(id, &now()), cmd(typed), "{id}");
            }
        }

        #[test]
        fn cover_every_item_that_is_not_a_key() {
            let mut commands: Vec<&str> = menu_ids()
                .into_iter()
                .filter(|id| matches!(menu_action(id, &now()), Some(MenuAction::Command(_))))
                .collect();
            commands.sort();
            let mut typed: Vec<&str> = TYPED.iter().map(|(id, _)| *id).collect();
            typed.sort();
            assert_eq!(commands, typed);
        }

        #[test]
        fn flip_what_is_on_now() {
            let capturing = |on| MenuContext {
                capturing: on,
                ..now()
            };
            assert_eq!(
                menu_action("capturing", &capturing(Some(false))),
                cmd(Command::Capture {
                    action: CaptureAction::Resume
                })
            );
            assert_eq!(menu_action("capturing", &capturing(None)), None);
            assert_eq!(
                menu_action(
                    "follow",
                    &MenuContext {
                        follow: true,
                        ..now()
                    }
                ),
                cmd(Command::Follow { on: false })
            );
            assert_eq!(
                menu_action(
                    "agents",
                    &MenuContext {
                        agents: true,
                        ..now()
                    }
                ),
                cmd(Command::Delegate { on: false })
            );
        }

        #[test]
        fn offer_every_theme_of_theme_rs_then_following_macos() {
            let ids: Vec<&str> = menu_themes().iter().map(|t| t.id.key()).collect();
            let mut want: Vec<&str> = THEMES.iter().map(|t| t.key).collect();
            want.push("system");
            assert_eq!(ids, want);
            for theme in menu_themes() {
                let typed = parse_command(&format!("theme {}", theme.id.key()))
                    .command
                    .expect("theme command");
                assert_eq!(
                    menu_action(&format!("{THEME_ITEM_PREFIX}{}", theme.id.key()), &now()),
                    cmd(typed)
                );
            }
        }

        #[test]
        fn label_the_themes_as_the_picker_does() {
            let labels: Vec<String> = menu_themes().into_iter().map(|t| t.label).collect();
            assert_eq!(labels[0], "Dark");
            assert_eq!(labels[3], "High contrast");
            assert_eq!(labels[6], format!("Match {OS}"));
        }
    }

    mod menu_keys {
        use super::*;

        #[test]
        fn play_back_the_very_key_the_menu_shows_for_them() {
            let Some(rust) = rust_source() else { return };
            let accelerators = rust_accelerators(&rust);
            for id in menu_ids() {
                let Some(MenuAction::Key(k)) = menu_action(id, &now()) else {
                    continue;
                };
                assert_eq!(
                    accelerators.get(id).map(String::as_str),
                    Some(format!("CmdOrCtrl+{}", k.to_uppercase()).as_str()),
                    "{id}"
                );
            }
        }

        #[test]
        fn leave_the_keys_of_text_editing_to_the_fields() {
            let Some(rust) = rust_source() else { return };
            let taken: Vec<String> = rust_accelerators(&rust).into_values().collect();
            assert!(taken.len() > 10);
            for keys in [
                "CmdOrCtrl+Backspace",
                "CmdOrCtrl+A",
                "CmdOrCtrl+Z",
                "CmdOrCtrl+Left",
                "CmdOrCtrl+Right",
            ] {
                assert!(!taken.iter().any(|t| t == keys), "{keys}");
            }
            let unique: BTreeSet<&String> = taken.iter().collect();
            assert_eq!(unique.len(), taken.len());
        }
    }

    // The labels and accelerators of this module's table are the ones menu.rs builds with.
    #[test]
    fn the_table_of_items_is_what_menu_rs_builds() {
        let Some(rust) = rust_source() else { return };
        let accelerators = rust_accelerators(&rust);
        let ids = rust_ids(&rust);
        for item in MENU_ITEMS {
            assert_eq!(
                accelerators.get(item.id).map(String::as_str),
                item.accelerator,
                "{}",
                item.id
            );
            let name = ids
                .iter()
                .find(|(_, id)| id.as_str() == item.id)
                .map(|(name, _)| name.clone())
                .expect("id");
            let quoted = format!("id::{name}, \"{}\"", item.label);
            assert!(rust.contains(&quoted), "{} {}", item.id, item.label);
        }
    }

    #[test]
    fn the_capture_item_flips_its_label_and_waits_for_the_status() {
        assert_eq!(capturing_item(Some(true)), ("Pause Capture", true));
        assert_eq!(capturing_item(Some(false)), ("Resume Capture", true));
        assert_eq!(capturing_item(None), ("Pause Capture", false));
    }

    #[test]
    fn check_marks_follow_the_state() {
        let state = MenuState {
            capturing: None,
            theme: ThemeChoice::System,
            themes: menu_themes(),
            layout: LayoutChoice::Bottom,
            sources: true,
            follow: false,
            agents: true,
        };
        assert_eq!(is_checked("theme:system", &state), Some(true));
        assert_eq!(is_checked("theme:dark", &state), Some(false));
        assert_eq!(is_checked("layout-bottom", &state), Some(true));
        assert_eq!(is_checked("layout-right", &state), Some(false));
        assert_eq!(is_checked("sources", &state), Some(true));
        assert_eq!(is_checked("follow", &state), Some(false));
        assert_eq!(is_checked("agents", &state), Some(true));
        assert_eq!(is_checked("save", &state), None);
        assert!(MenuContext::from(&state).agents);
    }
}
