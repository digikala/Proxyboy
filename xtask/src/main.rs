//! Build tasks of the workspace, run as `cargo xtask <task>` (the alias is in
//! `.cargo/config.toml`).
//!
//! `cargo xtask bundle` builds the GPUI app in release mode and exports it to `./release`:
//!
//! On macOS:
//!   release/Reroute.app                      ready to run or drag to /Applications,
//!                                             with the terminal UI inside it
//!                                             (Contents/MacOS/reroute-tui, which
//!                                             `install cli` links as `reroute`)
//!   release/Reroute-<version>-<arch>.zip     the same app, zipped (what the update check downloads)
//!   release/Reroute-<version>-<arch>.dmg     the same app on a disk image, with an Applications link (the download)
//!
//! On Windows:
//!   release/Reroute-<version>-windows-<arch>.zip   Reroute.exe, zipped (no installer yet)
//!
//! The zip names are the ones the update check looks for (`reroute-host/src/update.rs`).
//!
//! `cargo xtask windows-icon` draws `packaging/icon.ico` from the app's mark
//! (`windows_icon.rs`).

mod windows_icon;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};

/// The app's name, and the name of its executable (`[[bin]]` of the app's crate).
const PRODUCT: &str = "Reroute";
/// The cargo package of the app.
const PACKAGE: &str = "reroute-app";
/// The cargo package of the `reroute` command (the terminal UI), and its `[[bin]]`. It
/// goes beside the app in `Contents/MacOS` as `reroute-tui`, not `reroute`: macOS
/// disks are case insensitive by default, so `reroute` and the app's `Reroute` would
/// be one file. `install cli` links `/usr/local/bin/reroute` to it.
const CLI_PACKAGE: &str = "reroute-tui";
const CLI_BIN: &str = "reroute-tui";

const USAGE: &str = "\
cargo xtask bundle [options]

  --target <triple>       Build for another target (Windows: aarch64-pc-windows-msvc or
                          x86_64-pc-windows-msvc). On macOS the app is built for this Mac.
  --no-runtime-shaders    Compile the Metal shaders ahead of time. Needs full Xcode
                          (`xcrun metal`); the default compiles them when the app starts.
  --sign <identity>       macOS: sign for distribution with this identity, a
                          \"Developer ID Application: …\" name or its SHA-1 from
                          `security find-identity -v -p codesigning`. Also read from
                          REROUTE_SIGN_IDENTITY. Without it the signature is ad hoc.
  --notarize              macOS, with --sign: send the app and then the disk image to
                          Apple's notary service and staple the tickets, so Gatekeeper
                          opens them without the \"damaged\" dialog. Needs APPLE_ID,
                          APPLE_TEAM_ID and APPLE_APP_PASSWORD (an app-specific password)
                          in the environment, or a notarytool keychain profile named by
                          APPLE_NOTARY_PROFILE. Also switched on by REROUTE_NOTARIZE=1.

cargo xtask windows-icon

  Draws crates/reroute-app/packaging/icon.ico, the Windows icon, from
  crates/reroute-app/assets/mark.svg: the plate edge to edge, at every size Windows
  uses. Run it when the logo changes.
";

fn main() {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("bundle") => bundle(Options::parse(args)),
        Some("windows-icon") => windows_icon::make(&workspace_root()),
        Some("help" | "--help" | "-h") | None => print!("{USAGE}"),
        Some(other) => fail(&format!("Unknown task `{other}`.\n\n{USAGE}")),
    }
}

struct Options {
    target: Option<String>,
    runtime_shaders: bool,
    sign: Option<String>,
    notarize: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Self {
        let mut options = Options {
            target: None,
            runtime_shaders: true,
            sign: env::var("REROUTE_SIGN_IDENTITY")
                .ok()
                .filter(|identity| !identity.is_empty()),
            notarize: env::var("REROUTE_NOTARIZE").is_ok_and(|v| v == "1" || v == "true"),
        };
        while let Some(arg) = args.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
                None => (arg, None),
            };
            let mut value = |what: &str| {
                inline
                    .clone()
                    .or_else(|| args.next())
                    .unwrap_or_else(|| fail(&format!("{name} needs {what}.")))
            };
            match name.as_str() {
                "--target" => {
                    options.target = Some(value("a Rust target, such as aarch64-pc-windows-msvc"))
                }
                "--sign" => options.sign = Some(value("a signing identity")),
                "--no-runtime-shaders" => options.runtime_shaders = false,
                "--notarize" => options.notarize = true,
                "--help" | "-h" => {
                    print!("{USAGE}");
                    exit(0);
                }
                other => fail(&format!("Unknown option `{other}`.\n\n{USAGE}")),
            }
        }
        options
    }
}

fn bundle(options: Options) {
    let root = workspace_root();
    let version = app_version(&root);
    if cfg!(target_os = "macos") {
        bundle_mac(&root, &version, &options);
    } else if cfg!(target_os = "windows") {
        bundle_windows(&root, &version, &options);
    } else {
        fail("`cargo xtask bundle` exports the app on macOS and Windows only.");
    }
}

/// `cargo build --release -p <package>`; returns the folder holding the executable.
fn build_release(root: &Path, options: &Options, package: &str) -> PathBuf {
    let mut cargo = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cargo
        .current_dir(root)
        .args(["build", "--release", "--package", package]);
    if let Some(target) = &options.target {
        cargo.args(["--target", target]);
    }
    if package == PACKAGE && !options.runtime_shaders {
        // `runtime-shaders` is the crate's only default feature.
        cargo.arg("--no-default-features");
    }
    run(&mut cargo);
    // With --target, cargo puts the build under target/<triple>/.
    let mut dir = root.join("target");
    if let Some(target) = &options.target {
        dir.push(target);
    }
    dir.join("release")
}

fn bundle_mac(root: &Path, version: &str, options: &Options) {
    if options.target.is_some() {
        fail("--target is only supported on Windows; on macOS the app is built for this Mac.");
    }
    let out = empty_out_dir(root);
    let app = out.join(format!("{PRODUCT}.app"));
    let zip = out.join(format!(
        "{PRODUCT}-{version}-{}.zip",
        release_arch(env::consts::ARCH)
    ));
    let dmg = zip.with_extension("dmg");
    let packaging = root.join("crates").join(PACKAGE).join("packaging");

    let contents = app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    create_dir(&macos);
    create_dir(&resources);
    // fs::copy keeps the permissions, so the executable stays executable.
    copy(
        &built(root, options, PACKAGE, PRODUCT),
        &macos.join(PRODUCT),
    );
    let cli = macos.join(CLI_BIN);
    copy(&built(root, options, CLI_PACKAGE, CLI_BIN), &cli);
    copy(&packaging.join("icon.icns"), &resources.join("icon.icns"));
    let plist = read(&packaging.join("Info.plist")).replace("__VERSION__", version);
    write(&contents.join("Info.plist"), &plist);
    write(&contents.join("PkgInfo"), "APPL????");
    run(Command::new("plutil")
        .arg("-lint")
        .arg(contents.join("Info.plist")));

    match &options.sign {
        // For distribution: hardened runtime and a secure timestamp, which notarisation
        // requires. No entitlements: the script engine is an interpreter, nothing here
        // needs JIT or unsigned memory. The command is a second executable in the bundle,
        // so it is signed first, on its own, as Apple asks for nested code.
        Some(identity) => {
            for code in [&cli, &app] {
                run(Command::new("codesign")
                    .args([
                        "--force",
                        "--options",
                        "runtime",
                        "--timestamp",
                        "--sign",
                        identity,
                    ])
                    .arg(code));
            }
            run(Command::new("codesign")
                .args(["--verify", "--strict", "--verbose=2"])
                .arg(&app));
        }
        // Ad hoc: Apple silicon will not run an unsigned executable.
        None => {
            for code in [&cli, &app] {
                run(Command::new("codesign")
                    .args(["--force", "--sign", "-"])
                    .arg(code));
            }
            run(Command::new("codesign")
                .args(["--verify", "--strict", "--verbose=2"])
                .arg(&app));
        }
    }

    let notary = if options.notarize {
        if options.sign.is_none() {
            fail("--notarize needs --sign (or REROUTE_SIGN_IDENTITY): Apple notarizes only code signed with a Developer ID.");
        }
        Some(Notary::from_env())
    } else {
        None
    };

    // ditto, not zip: it keeps the symlinks, permissions and extended attributes an app
    // bundle depends on, and its archives unpack correctly in Finder.
    let zip_app = |zip: &Path| {
        run(Command::new("ditto")
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(&app)
            .arg(zip));
    };

    // The app is notarized first, on its own, and the ticket stapled to it, so the copy
    // inside the zip and the disk image carries it and opens offline too.
    if let Some(notary) = &notary {
        let upload = out.join("notarize-app.zip");
        zip_app(&upload);
        notary.submit(&upload);
        fs::remove_file(&upload)
            .unwrap_or_else(|err| fail(&format!("could not remove the upload: {err}")));
        run(Command::new("xcrun").args(["stapler", "staple"]).arg(&app));
    }
    zip_app(&zip);

    // The disk image: the app beside a link to Applications, so it is dragged in place.
    // UDZO is the compressed read-only image Finder opens without a prompt.
    let staging = out.join("dmg");
    create_dir(&staging);
    run(Command::new("ditto")
        .arg(&app)
        .arg(staging.join(format!("{PRODUCT}.app"))));
    // bundle_mac runs on macOS only, but xtask is compiled on Windows too, where
    // std::os::unix does not exist.
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", staging.join("Applications"))
        .unwrap_or_else(|err| fail(&format!("could not link Applications: {err}")));
    run(Command::new("hdiutil")
        .args([
            "create",
            "-quiet",
            "-volname",
            PRODUCT,
            "-fs",
            "HFS+",
            "-format",
            "UDZO",
            "-ov",
            "-srcfolder",
        ])
        .arg(&staging)
        .arg(&dmg));
    fs::remove_dir_all(&staging)
        .unwrap_or_else(|err| fail(&format!("could not remove the staging folder: {err}")));
    if let Some(identity) = &options.sign {
        run(Command::new("codesign")
            .args(["--force", "--timestamp", "--sign", identity])
            .arg(&dmg));
    }
    if let Some(notary) = &notary {
        notary.submit(&dmg);
        run(Command::new("xcrun").args(["stapler", "staple"]).arg(&dmg));
    }

    println!("\n{PRODUCT} {version} exported:");
    println!("  {}", relative(root, &app));
    println!("  {}  (the reroute command)", relative(root, &cli));
    println!("  {}  ({})", relative(root, &zip), megabytes(&zip));
    println!("  {}  ({})", relative(root, &dmg), megabytes(&dmg));
    match (&options.sign, notary.is_some()) {
        (Some(identity), true) => println!("  signed as {identity}, notarized and stapled"),
        (Some(identity), false) => println!("  signed as {identity} (not notarized)"),
        (None, _) => println!("  signed ad hoc"),
    }
}

/// How `xcrun notarytool` signs in: an app-specific password from the environment, or a
/// keychain profile made with `xcrun notarytool store-credentials`.
enum Notary {
    Password {
        apple_id: String,
        team_id: String,
        password: String,
    },
    Profile(String),
}

impl Notary {
    fn from_env() -> Self {
        if let Ok(profile) = env::var("APPLE_NOTARY_PROFILE") {
            return Notary::Profile(profile);
        }
        let read = |name: &str| {
            env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| {
                fail(&format!(
                    "--notarize needs {name} (or APPLE_NOTARY_PROFILE naming a notarytool keychain profile)."
                ))
            })
        };
        Notary::Password {
            apple_id: read("APPLE_ID"),
            team_id: read("APPLE_TEAM_ID"),
            password: read("APPLE_APP_PASSWORD"),
        }
    }

    /// Sends `file` and waits for Apple's answer; a rejected submission fails the bundle
    /// with notarytool's output, which names the file and the reason.
    fn submit(&self, file: &Path) {
        println!("notarizing {} (waits for Apple)…", file.display());
        let mut command = Command::new("xcrun");
        command
            .args(["notarytool", "submit"])
            .arg(file)
            .arg("--wait");
        match self {
            Notary::Password {
                apple_id,
                team_id,
                password,
            } => {
                command
                    .args(["--apple-id", apple_id, "--team-id", team_id])
                    .args(["--password", password]);
            }
            Notary::Profile(profile) => {
                command.args(["--keychain-profile", profile]);
            }
        }
        run(&mut command);
    }
}

fn bundle_windows(root: &Path, version: &str, options: &Options) {
    let arch = match &options.target {
        Some(triple) => release_arch(triple.split('-').next().unwrap_or_default()),
        None => release_arch(env::consts::ARCH),
    };
    // The `reroute` command is not shipped on Windows (.claude/tui-port/PLAN.md,
    // decision 4).
    let dir = build_release(root, options, PACKAGE);
    let name = format!("{PRODUCT}.exe");
    let exe = dir.join(&name);
    if !exe.exists() {
        fail(&format!(
            "The build finished but {} is missing.",
            exe.display()
        ));
    }

    // No installer yet: the zip holds the program itself, under the name the update check
    // downloads.
    let out = empty_out_dir(root);
    let zip = out.join(format!("{PRODUCT}-{version}-windows-{arch}.zip"));
    // The tar that ships with Windows 10 and later writes a zip when asked with -a.
    run(Command::new("tar")
        .args(["-a", "-c", "-f"])
        .arg(&zip)
        .arg("-C")
        .arg(&dir)
        .arg(&name));

    println!("\n{PRODUCT} {version} exported:");
    println!("  {}  ({})", relative(root, &zip), megabytes(&zip));
}

/// Builds `package` and answers with its executable `bin`, which must be there.
fn built(root: &Path, options: &Options, package: &str, bin: &str) -> PathBuf {
    let exe = build_release(root, options, package).join(bin);
    if !exe.exists() {
        fail(&format!(
            "The build finished but {} is missing.",
            exe.display()
        ));
    }
    exe
}

/// How release files name an architecture (Rust says aarch64 and x86_64).
fn release_arch(rust_arch: &str) -> &'static str {
    match rust_arch {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        "x86" | "i686" => "ia32",
        other => fail(&format!(
            "Do not know how releases name the architecture `{other}`."
        )),
    }
}

/// The app's version is the workspace's, which every crate of the app inherits
/// (`CARGO_PKG_VERSION` at run time).
fn app_version(root: &Path) -> String {
    let manifest = read(&root.join("Cargo.toml"));
    version_in(&manifest).unwrap_or_else(|| {
        fail("Could not read the version from [workspace.package] in the root Cargo.toml.")
    })
}

/// The `version = "…"` of the `[workspace.package]` table.
fn version_in(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[workspace.package]";
        } else if in_package {
            if let Some(rest) = line.strip_prefix("version") {
                let value = rest.trim_start().strip_prefix('=')?.trim();
                return Some(value.strip_prefix('"')?.split('"').next()?.to_owned());
            }
        }
    }
    None
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the workspace root")
        .to_owned()
}

/// Starts from an empty folder so an older version's files are not left next to the new ones.
fn empty_out_dir(root: &Path) -> PathBuf {
    let out = root.join("release");
    if out.exists() {
        if let Err(error) = fs::remove_dir_all(&out) {
            fail(&format!("Could not empty {}: {error}", out.display()));
        }
    }
    create_dir(&out);
    out
}

/// Runs a command with its output shown, and stops if it fails.
fn run(command: &mut Command) {
    match command.status() {
        Ok(status) if status.success() => {}
        Ok(status) => exit(status.code().unwrap_or(1)),
        Err(error) => fail(&format!(
            "Could not run {}: {error}",
            command.get_program().to_string_lossy()
        )),
    }
}

fn create_dir(path: &Path) {
    if let Err(error) = fs::create_dir_all(path) {
        fail(&format!("Could not create {}: {error}", path.display()));
    }
}

fn copy(from: &Path, to: &Path) {
    if let Err(error) = fs::copy(from, to) {
        fail(&format!(
            "Could not copy {} to {}: {error}",
            from.display(),
            to.display()
        ));
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|error| fail(&format!("Could not read {}: {error}", path.display())))
}

fn write(path: &Path, contents: &str) {
    if let Err(error) = fs::write(path, contents) {
        fail(&format!("Could not write {}: {error}", path.display()));
    }
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn megabytes(path: &Path) -> String {
    let bytes = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
}

fn fail(message: &str) -> ! {
    eprintln!("\n{message}");
    exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_of_the_workspace_package_table_only() {
        let manifest = "[workspace]\nmembers = [\"app\"]\n\n[workspace.package]\nversion = \"1.2.3\"\nedition = \"2021\"\n\n[workspace.dependencies]\nversion = \"9\"\n";
        assert_eq!(version_in(manifest).as_deref(), Some("1.2.3"));
        // A member's own table is not the workspace's, and neither is a dependency.
        assert_eq!(version_in("[package]\nversion = \"9\"\n"), None);
        assert_eq!(
            version_in("[workspace.dependencies]\nversion = \"9\"\n"),
            None
        );
    }

    #[test]
    fn reads_the_version_of_this_workspace() {
        let version = app_version(&workspace_root());
        let parts: Vec<&str> = version.split('.').collect();
        assert_eq!(parts.len(), 3, "{version}");
        assert!(parts[0].parse::<u32>().is_ok(), "{version}");
    }

    #[test]
    fn names_architectures_as_the_update_check_does() {
        assert_eq!(release_arch("aarch64"), "arm64");
        assert_eq!(release_arch("x86_64"), "x64");
    }
}
