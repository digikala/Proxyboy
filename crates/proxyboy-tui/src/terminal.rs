//! The terminal, taken over and given back. Raw mode, the alternate screen, mouse capture,
//! bracketed paste, focus events and the kitty keyboard protocol go on together; all of
//! them come off together, on a normal exit through `Guard`'s drop and on a panic through
//! the hook installed here, which runs before the default hook prints the message. So a
//! panic never leaves the shell in raw mode with the alternate screen up.

use std::io::{self, Stdout};
use std::panic;
use std::time::Duration;

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use crossterm::{execute, ExecutableCommand as _};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

/// The name of the engine runtime's threads (`host.rs`). Tokio catches a panic there, so
/// the hook leaves the terminal alone: the screen goes on.
pub const ENGINE_THREAD: &str = "proxyboy-engine";

pub type Tui = Terminal<CrosstermBackend<Stdout>>;

/// A terminal that restores itself when dropped.
pub struct Guard {
    terminal: Tui,
    keyboard: bool,
}

impl std::ops::Deref for Guard {
    type Target = Tui;
    fn deref(&self) -> &Tui {
        &self.terminal
    }
}

impl std::ops::DerefMut for Guard {
    fn deref_mut(&mut self) -> &mut Tui {
        &mut self.terminal
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        restore(self.keyboard, true);
    }
}

/// Takes the terminal over. The keyboard protocol is asked for only where the terminal
/// says it has it (kitty, WezTerm, Ghostty, foot, Alacritty); elsewhere Ctrl+Enter and
/// friends arrive as the plain key, which the hint bar accounts for.
pub fn enter() -> io::Result<Guard> {
    let keyboard = supports_keyboard_enhancement().unwrap_or(false);
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    if keyboard {
        stdout.execute(PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_EVENT_TYPES,
        ))?;
    }
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        // Tokio catches a panic on the engine's threads and the screen goes on (crash.rs).
        if std::thread::current().name() != Some(ENGINE_THREAD) {
            restore(keyboard, false);
        }
        previous(info);
    }));
    let terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    Ok(Guard { terminal, keyboard })
}

/// Gives the terminal back. Errors are ignored: there is nothing left to tell them to.
/// On a normal exit `drain` throws away input that came after the last key the loop read,
/// while the terminal is still raw: with the keyboard protocol on, the release of the
/// Ctrl+Q that quit arrives after it and would otherwise land at the shell's prompt.
fn restore(keyboard: bool, drain: bool) {
    let mut stdout = io::stdout();
    if keyboard {
        let _ = stdout.execute(PopKeyboardEnhancementFlags);
    }
    if drain {
        while crossterm::event::poll(Duration::from_millis(20)).unwrap_or(false) {
            let _ = crossterm::event::read();
        }
    }
    let _ = execute!(
        stdout,
        DisableFocusChange,
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen
    );
    let _ = disable_raw_mode();
}
