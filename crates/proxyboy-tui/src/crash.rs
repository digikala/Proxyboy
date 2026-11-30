//! What a panic leaves behind. Ported from `crates/proxyboy-app/src/crash.rs`: the hook
//! writes the panic to `crash.log` in the data folder and puts the system proxy back as
//! quitting does (`host::Host::restore_system_proxy_on_quit`), then the default hook runs.
//!
//! Two differences from the app, both because the terminal is the screen: the terminal's
//! own hook (`terminal.rs`) runs first and gives the terminal back, so the default hook
//! prints to a normal shell; and a panic on the engine's runtime, which tokio catches and
//! `host.rs` turns into an error the screen shows, is only logged. Its message is not
//! printed, since nothing may be written to the terminal while the alternate screen is up.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use crate::host::ENGINE_THREAD;

/// Beside the app's other files in the data folder.
pub const FILE: &str = "crash.log";

/// A log over this size starts over, so crashes in a loop cannot fill the disk.
const MAX_LOG_BYTES: u64 = 256 * 1024;

/// Puts the machine's settings back; None under `--mock`, which never changed them.
pub type Restore = Box<dyn Fn() + Send + Sync>;

/// Where the hook writes, and what it undoes. Known once the data folder is.
struct Target {
    log: PathBuf,
    restore: Option<Restore>,
}

static TARGET: OnceLock<Target> = OnceLock::new();

/// The system proxy is put back once, however many panics follow.
static RESTORED: AtomicBool = AtomicBool::new(false);

/// First thing in main: from here on a panic is written down and undone.
pub fn install() {
    let default = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if let Some(target) = TARGET.get() {
            let thread = std::thread::current();
            let report = Report {
                message: message_of(info.payload()),
                location: info.location().map(|at| at.to_string()),
                thread: thread.name().map(str::to_string),
                backtrace: std::backtrace::Backtrace::force_capture().to_string(),
            };
            handle(target, &RESTORED, &report);
            if !is_fatal(report.thread.as_deref()) {
                return;
            }
            default(info);
            eprintln!("The crash was written to {}", target.log.display());
            return;
        }
        default(info);
    }));
}

/// Once the data folder is known (and before anything changes the machine).
pub fn configure(data_dir: &Path, restore: Option<Restore>) {
    let _ = TARGET.set(Target {
        log: data_dir.join(FILE),
        restore,
    });
}

/// One panic, as the hook sees it.
struct Report {
    message: String,
    location: Option<String>,
    thread: Option<String>,
    backtrace: String,
}

fn message_of(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        text.to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "Box<dyn Any>".to_string()
    }
}

/// Tokio catches a panic on its own threads; anywhere else the app is going down.
fn is_fatal(thread: Option<&str>) -> bool {
    thread != Some(ENGINE_THREAD)
}

fn handle(target: &Target, restored: &AtomicBool, report: &Report) {
    write_log(&target.log, report);
    if !is_fatal(report.thread.as_deref()) {
        return;
    }
    if let Some(restore) = &target.restore {
        if !restored.swap(true, Ordering::SeqCst) {
            restore();
        }
    }
}

/// Appends the report; a failure to write is ignored, as there is nowhere to report it.
fn write_log(path: &Path, report: &Report) {
    let too_big = std::fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_LOG_BYTES);
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(!too_big)
        .truncate(too_big)
        .open(path);
    let Ok(mut file) = file else { return };
    let when = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let _ = write!(
        file,
        "--- {when} Proxyboy {} panicked on thread '{}' at {}:\n{}\n{}\n",
        env!("CARGO_PKG_VERSION"),
        report.thread.as_deref().unwrap_or("<unnamed>"),
        report.location.as_deref().unwrap_or("an unknown place"),
        report.message,
        report.backtrace.trim_end(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!(
                "proxyboy-tui-crash-{name}-{}-{}",
                std::process::id(),
                proxyboy_logic::mock_traffic::now_ms()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A target whose restore only counts: no test touches the machine's settings.
    fn target(dir: &Dir, restores: &Arc<AtomicUsize>, mock: bool) -> Target {
        let count = restores.clone();
        Target {
            log: dir.0.join(FILE),
            restore: (!mock).then(|| {
                Box::new(move || {
                    count.fetch_add(1, Ordering::SeqCst);
                }) as Restore
            }),
        }
    }

    fn report(message: &str, thread: Option<&str>) -> Report {
        Report {
            message: message.to_string(),
            location: Some("src/views/frame.rs:12:5".to_string()),
            thread: thread.map(str::to_string),
            backtrace: "   0: proxyboy::main\n".to_string(),
        }
    }

    #[test]
    fn a_crash_is_logged_and_the_proxy_put_back_once() {
        let dir = Dir::new("once");
        let restores = Arc::new(AtomicUsize::new(0));
        let target = target(&dir, &restores, false);
        let restored = AtomicBool::new(false);

        handle(
            &target,
            &restored,
            &report("index out of range", Some("main")),
        );
        // The abort that follows a panic in a callback panics again.
        handle(
            &target,
            &restored,
            &report("panic in a function that cannot unwind", None),
        );
        assert_eq!(restores.load(Ordering::SeqCst), 1);

        let log = std::fs::read_to_string(dir.0.join(FILE)).unwrap();
        assert_eq!(log.matches("--- ").count(), 2);
        assert!(log.contains(
            "panicked on thread 'main' at src/views/frame.rs:12:5:\nindex out of range\n"
        ));
        assert!(log.contains("proxyboy::main"));
        assert!(log.contains("thread '<unnamed>'"));
    }

    #[test]
    fn a_panic_the_engine_survives_is_logged_and_changes_nothing() {
        let dir = Dir::new("engine");
        let restores = Arc::new(AtomicUsize::new(0));
        let target = target(&dir, &restores, false);
        let restored = AtomicBool::new(false);
        handle(&target, &restored, &report("boom", Some(ENGINE_THREAD)));
        assert_eq!(restores.load(Ordering::SeqCst), 0);
        assert!(!restored.load(Ordering::SeqCst));
        let log = std::fs::read_to_string(dir.0.join(FILE)).unwrap();
        assert!(log.contains("boom"));
        // A crash after it still puts the proxy back.
        handle(&target, &restored, &report("later", Some("main")));
        assert_eq!(restores.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn under_mock_nothing_is_restored() {
        let dir = Dir::new("mock");
        let restores = Arc::new(AtomicUsize::new(0));
        let target = target(&dir, &restores, true);
        handle(
            &target,
            &AtomicBool::new(false),
            &report("boom", Some("main")),
        );
        assert_eq!(restores.load(Ordering::SeqCst), 0);
        assert!(dir.0.join(FILE).exists());
    }

    #[test]
    fn the_log_starts_over_when_it_is_too_big() {
        let dir = Dir::new("size");
        let path = dir.0.join(FILE);
        std::fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize + 1]).unwrap();
        write_log(&path, &report("fresh", Some("main")));
        let log = std::fs::read_to_string(&path).unwrap();
        assert!(log.starts_with("--- "));
        assert!(log.contains("fresh"));
        // Below the bound, reports are added.
        write_log(&path, &report("second", Some("main")));
        let log = std::fs::read_to_string(&path).unwrap();
        assert!(log.contains("fresh") && log.contains("second"));
    }

    #[test]
    fn payloads_of_both_kinds_are_read() {
        assert_eq!(message_of(&"text"), "text");
        assert_eq!(message_of(&String::from("owned")), "owned");
        assert_eq!(message_of(&7_u8), "Box<dyn Any>");
    }
}
