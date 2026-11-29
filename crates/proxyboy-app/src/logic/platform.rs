//! What the UI calls the machine it runs on, and how it writes its keys. Ported from
//! `src/lib/platform.ts`. The app runs on macOS and on Windows; the wording was written
//! for the Mac, and this module holds every word that differs.
//!
//! `isWindowsAgent` (reading the webview's user agent) has no counterpart: the system is
//! known at compile time, `cfg!(windows)`.

use std::sync::OnceLock;

use regex::Regex;

pub const IS_WINDOWS: bool = cfg!(windows);

/// The system's name: "macOS" or "Windows".
pub const OS: &str = if IS_WINDOWS { "Windows" } else { "macOS" };
/// The machine, mid-sentence: "this Mac" or "this PC".
pub const THIS_MACHINE: &str = if IS_WINDOWS { "this PC" } else { "this Mac" };
/// The machine, starting a sentence or as a title: "This Mac" or "This PC".
pub const THIS_MACHINE_TITLE: &str = if IS_WINDOWS { "This PC" } else { "This Mac" };
/// Where files are shown: "Finder" or "File Explorer".
pub const FILE_MANAGER: &str = if IS_WINDOWS {
    "File Explorer"
} else {
    "Finder"
};

fn key_run() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("[⌘⌥⌫][⌘⌥⌫A-Za-z0-9,]*").expect("static pattern"))
}

/// A key hint written the Mac way ("⌘K", "⌥⌘S", "⌘⌫") as this system writes it. On
/// Windows the same keys are Ctrl and Alt, spelled out and joined with "+".
pub fn keys_for(hint: &str, windows: bool) -> String {
    if !windows {
        return hint.to_string();
    }
    key_run()
        .replace_all(hint, |caps: &regex::Captures| {
            let run = &caps[0];
            let mut parts: Vec<String> = Vec::new();
            if run.contains('⌘') {
                parts.push("Ctrl".into());
            }
            if run.contains('⌥') {
                parts.push("Alt".into());
            }
            for key in run.chars().filter(|c| *c != '⌘' && *c != '⌥') {
                parts.push(if key == '⌫' {
                    "Backspace".into()
                } else {
                    key.to_string()
                });
            }
            parts.join("+")
        })
        .into_owned()
}

/// A key hint as this system writes it. Text around the keys is kept, so a whole
/// sentence can be passed.
pub fn keys(hint: &str) -> String {
    keys_for(hint, IS_WINDOWS)
}

/// `path` with a leading `~` replaced by the home folder. On Windows `~\` counts as well
/// as `~/`, since paths are written with either slash there, and the home folder may end
/// in either.
pub fn expand_home_path(path: &str, home: &str, windows: bool) -> String {
    if path != "~" && !path.starts_with("~/") && !(windows && path.starts_with("~\\")) {
        return path.to_string();
    }
    format!("{}{}", home.trim_end_matches(['\\', '/']), &path[1..])
}

/// True when the path is written as a folder: it ends in a slash, of either kind on
/// Windows.
pub fn ends_like_folder(path: &str, windows: bool) -> bool {
    path.ends_with('/') || (windows && path.ends_with('\\'))
}

/// The architecture a release download is for, the way its system names it. Mac zips are
/// named after Node's architecture names, which Apple calls Apple silicon and Intel;
/// Windows ones carry the system in front (`windows-x64`), and Windows says ARM64 and x64.
pub fn arch_label(arch: &str) -> String {
    match arch {
        "arm64" => "Apple silicon",
        "x64" => "Intel",
        "windows-arm64" => "ARM64",
        "windows-x64" => "x64",
        other => other,
    }
    .to_string()
}

/// A path inside the home folder reads better from `~`: "~/Downloads/x.zip", or
/// "~\Downloads\x.zip" on Windows.
pub fn home_relative(path: &str) -> String {
    static MAC: OnceLock<Regex> = OnceLock::new();
    static WIN: OnceLock<Regex> = OnceLock::new();
    let mac = MAC.get_or_init(|| Regex::new(r"^/Users/[^/]+/").expect("static pattern"));
    let win =
        WIN.get_or_init(|| Regex::new(r"^[A-Za-z]:\\Users\\[^\\]+\\").expect("static pattern"));
    let first = mac.replace(path, "~/");
    win.replace(&first, |_: &regex::Captures| "~\\")
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    // `isWindowsAgent` is not ported: see the module comment.

    #[test]
    fn keys_for_leaves_the_keys_as_written_on_a_mac() {
        assert_eq!(keys_for("⌥⌘S", false), "⌥⌘S");
    }

    #[test]
    fn keys_for_spells_the_keys_out_on_windows() {
        assert_eq!(keys_for("⌘K", true), "Ctrl+K");
        assert_eq!(keys_for("⌘,", true), "Ctrl+,");
        assert_eq!(keys_for("⌥S", true), "Alt+S");
        assert_eq!(keys_for("⌥⌘S", true), "Ctrl+Alt+S");
        assert_eq!(keys_for("⌘⌫", true), "Ctrl+Backspace");
        assert_eq!(keys_for("⌫", true), "Backspace");
    }

    #[test]
    fn keys_for_keeps_the_words_around_the_keys() {
        assert_eq!(
            keys_for("⌘S save · ⌘F find", true),
            "Ctrl+S save · Ctrl+F find"
        );
        assert_eq!(
            keys_for("Hide the sources column (⌥⌘S)", true),
            "Hide the sources column (Ctrl+Alt+S)"
        );
        assert_eq!(keys_for("Space", true), "Space");
    }

    #[test]
    fn expand_home_path_puts_the_home_folder_in_place_of_a_leading_tilde() {
        assert_eq!(
            expand_home_path("~/mocks/a.json", "/Users/me", false),
            "/Users/me/mocks/a.json"
        );
        assert_eq!(
            expand_home_path("~/mocks/", "/Users/me/", false),
            "/Users/me/mocks/"
        );
        assert_eq!(expand_home_path("~", "/Users/me", false), "/Users/me");
    }

    #[test]
    fn expand_home_path_leaves_other_paths_as_written() {
        for path in ["/tmp/a.json", "~other/a.json", "a/~/b", ""] {
            assert_eq!(expand_home_path(path, "/Users/me", false), path);
        }
        // A backslash after the tilde is part of a file name on a Mac.
        assert_eq!(
            expand_home_path("~\\a.json", "/Users/me", false),
            "~\\a.json"
        );
    }

    #[test]
    fn expand_home_path_takes_either_slash_on_windows() {
        assert_eq!(
            expand_home_path("~\\mocks\\a.json", "C:\\Users\\me", true),
            "C:\\Users\\me\\mocks\\a.json"
        );
        assert_eq!(
            expand_home_path("~/mocks/a.json", "C:\\Users\\me\\", true),
            "C:\\Users\\me/mocks/a.json"
        );
    }

    #[test]
    fn ends_like_folder_is_a_trailing_slash_and_a_trailing_backslash_on_windows_only() {
        assert!(ends_like_folder("~/mocks/", false));
        assert!(!ends_like_folder("~/mocks", false));
        assert!(ends_like_folder("C:\\mocks\\", true));
        assert!(!ends_like_folder("mocks\\", false));
    }

    #[test]
    fn arch_label_names_a_download_the_way_its_system_does() {
        assert_eq!(arch_label("arm64"), "Apple silicon");
        assert_eq!(arch_label("x64"), "Intel");
        assert_eq!(arch_label("windows-arm64"), "ARM64");
        assert_eq!(arch_label("windows-x64"), "x64");
        assert_eq!(arch_label("riscv64"), "riscv64");
    }

    #[test]
    fn home_relative_shortens_a_path_inside_the_home_folder_on_either_system() {
        assert_eq!(
            home_relative("/Users/me/Downloads/Proxyboy-1.2.0-arm64.zip"),
            "~/Downloads/Proxyboy-1.2.0-arm64.zip"
        );
        assert_eq!(
            home_relative("C:\\Users\\me\\Downloads\\Proxyboy-1.2.0-windows-x64.zip"),
            "~\\Downloads\\Proxyboy-1.2.0-windows-x64.zip"
        );
        assert_eq!(home_relative("/Volumes/Data/x.zip"), "/Volumes/Data/x.zip");
        assert_eq!(
            home_relative("D:\\Downloads\\x.zip"),
            "D:\\Downloads\\x.zip"
        );
    }

    #[test]
    fn the_words_follow_the_system() {
        assert_eq!(OS, if cfg!(windows) { "Windows" } else { "macOS" });
        assert_eq!(keys("⌘K"), keys_for("⌘K", cfg!(windows)));
    }
}
