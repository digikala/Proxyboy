//! The `proxyboy` command on the PATH: `install cli` in either front end links
//! `/usr/local/bin/proxyboy` to the terminal binary the bundle carries
//! (`Proxyboy.app/Contents/MacOS/proxyboy-tui`). The window app links the binary beside
//! its own; the terminal UI links itself.

use std::path::{Path, PathBuf};

/// Where `install cli` puts the command.
pub const CLI_LINK: &str = "/usr/local/bin/proxyboy";

/// The terminal binary's file name: `proxyboy-tui`, not `proxyboy`, because macOS disks
/// are case insensitive by default and `proxyboy` would be the app's `Proxyboy` in the
/// bundle's `Contents/MacOS` (and in cargo's `target/<profile>`).
pub const CLI_BIN: &str = "proxyboy-tui";

/// The running binary with every link resolved, so a `proxyboy` started through
/// `/usr/local/bin/proxyboy` resolves to the bundle's binary again and never to itself.
/// A copy of the app that macOS runs from a random folder (App Translocation, for an
/// app opened from Downloads) moves on its next start, so it is refused with what to do.
pub fn running_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    if exe
        .components()
        .any(|part| part.as_os_str() == "AppTranslocation")
    {
        return Err(
            "macOS is running Proxyboy from a temporary copy. Move Proxyboy to Applications, open it from there and try again."
                .to_string(),
        );
    }
    Ok(exe)
}

/// The terminal binary beside an executable of the bundle: what the window app links.
pub fn cli_beside(exe: &Path) -> PathBuf {
    exe.parent().unwrap_or(exe).join(CLI_BIN)
}

/// Links `CLI_LINK` to `exe`; see [`link_cli`]. A binary that is not there (a bundle
/// built without the terminal UI) is refused rather than linked to nothing.
pub fn install_cli(exe: &Path) -> Result<String, String> {
    if !exe.is_file() {
        return Err(format!("{} does not exist", exe.display()));
    }
    link_cli(exe, Path::new(CLI_LINK))
}

/// Makes `link` a symbolic link to `exe`, replacing a link that is there (an older
/// install) but never a file. Answers with the link's path. A folder the user may not
/// write to (`/usr/local/bin` belongs to root on a fresh Mac) or that does not exist is
/// told with the command that does it in a terminal.
pub fn link_cli(exe: &Path, link: &Path) -> Result<String, String> {
    let refused = |err: std::io::Error| match err.kind() {
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound => {
            let folder = link.parent().unwrap_or(link);
            let why = if err.kind() == std::io::ErrorKind::NotFound {
                "does not exist"
            } else {
                "is not writable"
            };
            let mkdir = if err.kind() == std::io::ErrorKind::NotFound {
                format!("sudo mkdir -p {} && ", shell_quote(folder))
            } else {
                String::new()
            };
            format!(
                "{} {why}. Run this in a terminal: {mkdir}sudo ln -sf {} {}",
                folder.display(),
                shell_quote(exe),
                shell_quote(link)
            )
        }
        _ => err.to_string(),
    };
    match std::fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::remove_file(link).map_err(refused)?,
        Ok(_) => return Err(format!("{} exists and is not a link", link.display())),
        Err(_) => {}
    }
    symlink(exe, link).map_err(refused)?;
    Ok(link.display().to_string())
}

/// A path as a shell word: as it is when it has nothing the shell reads, else in single
/// quotes.
pub fn shell_quote(path: &Path) -> String {
    let text = path.display().to_string();
    let plain = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+,:@".contains(c));
    if plain && !text.is_empty() {
        text
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

#[cfg(unix)]
use std::os::unix::fs::symlink;

/// The command is built for macOS and Linux.
#[cfg(not(unix))]
fn symlink(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("not on this system"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_cli_links_the_binary_and_replaces_only_a_link() {
        let dir = std::env::temp_dir().join(format!("proxyboy-host-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let (exe, other, link) = (dir.join("exe"), dir.join("other"), dir.join("proxyboy"));
        std::fs::write(&exe, "").unwrap();
        std::fs::write(&other, "").unwrap();
        assert_eq!(link_cli(&other, &link), Ok(link.display().to_string()));
        // An older link is replaced.
        assert!(link_cli(&exe, &link).is_ok());
        assert_eq!(std::fs::read_link(&link).unwrap(), exe);
        // A file is not.
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "mine").unwrap();
        let error = link_cli(&exe, &link).unwrap_err();
        assert!(error.ends_with("exists and is not a link"), "{error}");
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "mine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn install_cli_in_a_folder_it_may_not_write_says_how_to_do_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("proxyboy-host-cli-ro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("a scratch folder");
        let exe = dir.join("My Apps").join("proxyboy-tui");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o555)).unwrap();
        let link = bin.join("proxyboy");
        let error = link_cli(&exe, &link).unwrap_err();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Root writes anywhere; the message is only checked where the folder refused.
        if !link.exists() {
            assert_eq!(
                error,
                format!(
                    "{} is not writable. Run this in a terminal: sudo ln -sf '{}' {}",
                    bin.display(),
                    exe.display(),
                    link.display()
                )
            );
        }
        // A folder that is not there.
        let link = dir.join("missing").join("proxyboy");
        let error = link_cli(
            Path::new("/Applications/Proxyboy.app/Contents/MacOS/proxyboy-tui"),
            &link,
        )
        .unwrap_err();
        assert_eq!(
            error,
            format!(
                "{0} does not exist. Run this in a terminal: sudo mkdir -p {0} && sudo ln -sf /Applications/Proxyboy.app/Contents/MacOS/proxyboy-tui {1}",
                dir.join("missing").display(),
                link.display()
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_binary_is_not_linked() {
        let exe = std::env::temp_dir().join(format!("proxyboy-host-none-{}", std::process::id()));
        assert_eq!(
            install_cli(&exe),
            Err(format!("{} does not exist", exe.display()))
        );
    }

    #[test]
    fn the_cli_sits_beside_the_app_binary() {
        assert_eq!(
            cli_beside(Path::new(
                "/Applications/Proxyboy.app/Contents/MacOS/Proxyboy"
            )),
            PathBuf::from("/Applications/Proxyboy.app/Contents/MacOS/proxyboy-tui")
        );
    }

    #[test]
    fn shell_words_are_quoted_only_when_they_need_it() {
        assert_eq!(
            shell_quote(Path::new("/usr/local/bin/proxyboy")),
            "/usr/local/bin/proxyboy"
        );
        assert_eq!(shell_quote(Path::new("/Users/a b/x")), "'/Users/a b/x'");
        assert_eq!(shell_quote(Path::new("/it's")), "'/it'\\''s'");
    }
}
