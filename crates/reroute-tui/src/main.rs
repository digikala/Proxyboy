//! Reroute in the terminal: the `reroute` command. The startup of the app's `main.rs`
//! (crash log, runtime, `--mock`, the engine on the data folder, the system proxy put
//! back on exit) with the window replaced by the terminal and the loop (`event_loop`).

mod actions;
mod commands;
mod crash;
mod event_loop;
mod frame;
mod host;
mod model;
mod msg;
mod prefs;
mod screens;
mod terminal;
mod theme;
mod views;
mod widgets;

// WP20: the screens, keys and themes suite, kept where PLAN.md section 3 puts it.
#[cfg(test)]
#[path = "../tests/screens/mod.rs"]
mod screen_tests;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use reroute_logic::mock_traffic::{self, MockOptions};
use reroute_logic::theme::{parse_theme_choice, theme_choices, ThemeChoice};

use model::Model;
use prefs::Prefs;

/// The log beside the app's files in the data folder.
const LOG_FILE: &str = "tui.log";

const USAGE: &str = "\
Usage: reroute [options]
       reroute app       Open the Reroute window instead

Options:
  --data-dir <dir>   Keep the files in <dir> instead of the app's data folder
  --port <port>      Listen on <port> for this run
  --theme <name>     Paint this run in a theme: dark, light, dim, contrast, paper, tide or system
  --mock             Generated traffic on a scratch data folder; nothing leaves the machine
    --seed <n>       Flows made before the screen opens (40)
    --quiet          No live traffic
    --update <mode>  The pretend update server: none, error, noarch or badzip
  -h, --help         Show this
";

/// The command line.
#[derive(Debug, Default, PartialEq)]
struct Flags {
    data_dir: Option<PathBuf>,
    port: Option<u16>,
    theme: Option<ThemeChoice>,
    mock: Option<MockOptions>,
    help: bool,
    /// `reroute app`: open the window instead (PLAN.md decision 1).
    app: bool,
}

/// `--name value` or `--name=value`. The mock's own flags are read by `MockOptions`.
fn parse_flags(args: &[String]) -> Result<Flags, String> {
    let mut flags = Flags {
        mock: MockOptions::from_args(args),
        ..Flags::default()
    };
    // A word, not a flag, and only first: `reroute app`.
    flags.app = args.first().is_some_and(|first| first == "app");
    let mut index = usize::from(flags.app);
    while index < args.len() {
        let arg = args[index].as_str();
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg, None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            if let Some(value) = &inline {
                return Ok(value.clone());
            }
            index += 1;
            args.get(index)
                .filter(|next| !next.starts_with("--"))
                .cloned()
                .ok_or(format!("{name} needs a value"))
        };
        match name {
            "-h" | "--help" => flags.help = true,
            "--data-dir" => flags.data_dir = Some(PathBuf::from(value(name)?)),
            "--port" => {
                let text = value(name)?;
                flags.port = Some(
                    text.parse::<u16>()
                        .ok()
                        .filter(|port| *port > 0)
                        .ok_or(format!("--port takes a port number, not {text}"))?,
                );
            }
            "--theme" => {
                let text = value(name)?;
                flags.theme = Some(parse_theme_choice(Some(&text)).ok_or_else(|| {
                    let names: Vec<&str> = theme_choices().iter().map(|c| c.key()).collect();
                    format!("--theme takes one of {}, not {text}", names.join(", "))
                })?);
            }
            "--mock" | "--quiet" => {}
            "--seed" | "--update" => {
                if inline.is_none()
                    && args
                        .get(index + 1)
                        .is_some_and(|next| !next.starts_with("--"))
                {
                    index += 1;
                }
            }
            _ => return Err(format!("unknown option {arg}")),
        }
        index += 1;
    }
    Ok(flags)
}

fn main() {
    // Before anything can panic: a crash is written down and the system proxy put back.
    crash::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flags = match parse_flags(&args) {
        Ok(flags) => flags,
        Err(err) => {
            eprintln!("reroute: {err}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    if flags.help {
        print!("{USAGE}");
        return;
    }
    if flags.app {
        open_app();
    }
    // Kept alive until the command ends: the engine's listeners are tasks on it.
    let runtime = match host::start_runtime() {
        Ok(runtime) => runtime,
        Err(err) => fail(&format!("could not start the async runtime: {err}")),
    };
    // `--mock`: generated traffic. The engine runs on a scratch data folder (or the one
    // `--data-dir` names) so the real one is never touched.
    let is_mock = flags.mock.is_some();
    let data_dir = if is_mock {
        let dir = flags
            .data_dir
            .clone()
            .unwrap_or_else(mock_traffic::scratch_data_dir);
        let mut rng = mock_traffic::Rng::new(mock_traffic::now_ms());
        if let Err(err) = mock_traffic::prepare_data_dir(&dir, mock_traffic::now_ms(), &mut rng) {
            fail(&err);
        }
        dir
    } else {
        match flags.data_dir.clone().or_else(host::data_dir) {
            Some(dir) => dir,
            None => fail("could not find the data folder"),
        }
    };
    // The mock never touches the machine's settings, so a crash under it has none to undo.
    crash::configure(
        &data_dir,
        (!is_mock).then(|| {
            let backup = reroute_host::files::system_proxy_backup(&data_dir);
            Box::new(move || {
                if let Err(err) = reroute_host::system::system_proxy::disable(&backup) {
                    eprintln!("could not restore the system proxy settings: {err}");
                }
            }) as crash::Restore
        }),
    );
    // Started from what the engine will load, as the original read its stored state.
    let mock = flags.mock.map(|options| {
        Arc::new(mock_traffic::Mock::starting_from(
            options,
            mock_traffic::now_ms(),
            reroute_host::files::load_rules(&data_dir),
            reroute_host::files::load_settings(&data_dir).accept_trace_lines,
        ))
    });
    if let Some(mock) = &mock {
        mock.persist_files_in(data_dir.join("mock-files.json"));
    }
    let (host, channels) = match host::start_host(runtime.handle(), &data_dir, mock, flags.port) {
        Ok(started) => started,
        Err(err) => fail(&err),
    };
    start_log(&data_dir);
    // Before the terminal is taken over, as the app reads it before the window paints.
    let mut model = Model::new(Prefs::load(&data_dir));
    model.app.is_mock = is_mock;
    if let Some(choice) = flags.theme {
        // For this run only: `theme <name>` is what saves a choice.
        model.theme = choice;
    }

    let result = runtime.block_on(async {
        let mut terminal = terminal::enter()?;
        let result = event_loop::run(&mut terminal, &mut model, &host, channels).await;
        // The terminal is given back before anything is printed.
        drop(terminal);
        result
    });
    host.restore_system_proxy_on_quit();
    host.save_store_on_quit();
    if let Err(err) = result {
        // The terminal is back to normal by now, so this is readable.
        eprintln!("reroute: {err}");
        std::process::exit(1);
    }
    // The engine's listeners and the MCP endpoint stop with the runtime; nothing of
    // theirs needs saving (the script store was saved above).
    runtime.shutdown_background();
}

/// `reroute app`: from inside `Reroute.app` (the `reroute-tui` the bundle carries in
/// `Contents/MacOS`, or the `/usr/local/bin/reroute` link to it) the bundle is opened
/// as Finder would, so a window already open comes to the front. A cargo build has no bundle beside it.
fn open_app() -> ! {
    let bundle = std::env::current_exe()
        .ok()
        .map(|exe| std::fs::canonicalize(&exe).unwrap_or(exe))
        .and_then(|exe| bundle_of(&exe));
    let Some(bundle) = bundle else {
        eprintln!(
            "reroute: this reroute is not inside Reroute.app; from the source tree, open the window with `cargo run -p reroute-app`"
        );
        std::process::exit(1);
    };
    match std::process::Command::new("open").arg(&bundle).status() {
        Ok(status) if status.success() => std::process::exit(0),
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(err) => {
            eprintln!("reroute: could not open {}: {err}", bundle.display());
            std::process::exit(1);
        }
    }
}

/// The `.app` folder an executable in its `Contents/MacOS` belongs to.
fn bundle_of(exe: &std::path::Path) -> Option<PathBuf> {
    let folder = exe.parent()?;
    let contents = folder.parent()?;
    let bundle = contents.parent()?;
    let is_app = bundle
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    let folder = folder.file_name()?;
    (folder == "MacOS" && contents.file_name()? == "Contents" && is_app)
        .then(|| bundle.to_path_buf())
}

/// The app's setup failing: the command cannot start without its data folder or its root
/// certificate.
fn fail(message: &str) -> ! {
    eprintln!("failed to start Reroute: {message}");
    std::process::exit(1);
}

/// `tracing` into `tui.log` in the data folder: the engine's reports and the lines the
/// app sends to its log. Never to the terminal (ARCHITECTURE.md D3). A log that cannot be
/// opened means no log, not no command.
fn start_log(data_dir: &std::path::Path) {
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(data_dir.join(LOG_FILE))
    else {
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;
    use reroute_logic::theme::ThemeId;

    fn parse(args: &[&str]) -> Result<Flags, String> {
        parse_flags(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn no_flags_is_the_real_engine_on_the_apps_folder() {
        assert_eq!(parse(&[]), Ok(Flags::default()));
    }

    #[test]
    fn every_flag_in_both_spellings() {
        let flags = parse(&["--data-dir", "/tmp/x", "--port=9191", "--theme", "tide"]).unwrap();
        assert_eq!(flags.data_dir, Some(PathBuf::from("/tmp/x")));
        assert_eq!(flags.port, Some(9191));
        assert_eq!(flags.theme, Some(ThemeChoice::Theme(ThemeId::Tide)));
        assert!(flags.mock.is_none());
        let flags = parse(&["--data-dir=/tmp/y", "--theme=system", "-h"]).unwrap();
        assert_eq!(flags.data_dir, Some(PathBuf::from("/tmp/y")));
        assert_eq!(flags.theme, Some(ThemeChoice::System));
        assert!(flags.help);
    }

    #[test]
    fn the_mocks_flags_go_to_mock_options() {
        let flags = parse(&["--mock", "--seed", "3", "--quiet", "--port", "9292"]).unwrap();
        let mock = flags.mock.unwrap();
        assert_eq!(mock.seed, 3);
        assert!(mock.quiet);
        assert_eq!(flags.port, Some(9292));
        assert!(parse(&["--mock", "--update=none"]).unwrap().mock.is_some());
    }

    #[test]
    fn app_is_a_word_said_first() {
        let flags = parse(&["app"]).unwrap();
        assert!(flags.app && flags.mock.is_none());
        assert_eq!(parse(&["--mock", "app"]), Err("unknown option app".into()));
    }

    #[test]
    fn the_bundle_is_found_from_its_command() {
        for exe in [
            "/Applications/Reroute.app/Contents/MacOS/reroute-tui",
            "/Applications/Reroute.app/Contents/MacOS/Reroute",
        ] {
            assert_eq!(
                bundle_of(std::path::Path::new(exe)),
                Some(PathBuf::from("/Applications/Reroute.app"))
            );
        }
        assert_eq!(
            bundle_of(std::path::Path::new(
                "/Applications/Reroute.app/Contents/Resources/reroute-tui"
            )),
            None
        );
        // The command's old place.
        assert_eq!(
            bundle_of(std::path::Path::new(
                "/Applications/Reroute.app/Contents/Helpers/reroute"
            )),
            None
        );
        assert_eq!(
            bundle_of(std::path::Path::new("/repo/target/debug/reroute-tui")),
            None
        );
        assert_eq!(
            bundle_of(std::path::Path::new("/x/Contents/MacOS/reroute-tui")),
            None
        );
        assert_eq!(bundle_of(std::path::Path::new("reroute-tui")), None);
    }

    #[test]
    fn bad_flags_are_refused() {
        assert_eq!(parse(&["--prot", "1"]), Err("unknown option --prot".into()));
        assert_eq!(parse(&["--port"]), Err("--port needs a value".into()));
        assert_eq!(
            parse(&["--port", "0"]),
            Err("--port takes a port number, not 0".into())
        );
        assert_eq!(
            parse(&["--port", "--mock"]),
            Err("--port needs a value".into())
        );
        assert!(parse(&["--theme", "sepia"])
            .unwrap_err()
            .starts_with("--theme takes one of dark, light,"));
    }
}
