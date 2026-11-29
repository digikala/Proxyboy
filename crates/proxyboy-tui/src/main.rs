//! Proxyboy in the terminal. WP0 (.claude/tui-port/PLAN.md): the terminal lifecycle, the
//! tokio loop and the frame placeholders at the terminal's size. No engine yet (WP2).

mod frame;
mod model;
mod msg;
mod prefs;
mod terminal;
mod theme;
mod widgets;

use std::time::Duration;

use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use futures::StreamExt as _;

/// What the loop reacts to. Keys and the mouse come from the terminal; the engine's
/// batches and the host's answers get their own arms in WP2.
pub enum Msg {
    Term(Event),
    Tick,
}

/// The whole state the screen is drawn from. WP3 replaces it with the ported model.
#[derive(Default)]
pub struct Model {
    pub dirty: bool,
    pub quit: bool,
    pub ticks: u64,
    pub last_key: Option<String>,
}

impl Model {
    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Term(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                self.last_key = Some(describe(key));
                if is_quit(key) {
                    self.quit = true;
                }
                self.dirty = true;
            }
            Msg::Term(Event::Resize(..)) => self.dirty = true,
            Msg::Term(_) => {}
            Msg::Tick => {
                self.ticks += 1;
                // The spinner in the status bar turns on the tick; nothing else does.
                self.dirty |= self.ticks.is_multiple_of(5);
            }
        }
    }
}

/// Ctrl+Q or Ctrl+C ends the spike. The app's `quit` command takes over in WP5.
fn is_quit(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
}

fn describe(key: KeyEvent) -> String {
    let mut parts = Vec::new();
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        parts.push("ctrl".to_string());
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        parts.push("alt".to_string());
    }
    if key.modifiers.contains(KeyModifiers::SHIFT) {
        parts.push("shift".to_string());
    }
    parts.push(format!("{:?}", key.code).to_lowercase());
    parts.join("+")
}

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    if let Err(err) = runtime.block_on(run()) {
        // The terminal is back to normal by now (terminal::Guard), so this is readable.
        eprintln!("proxyboy: {err}");
        std::process::exit(1);
    }
}

async fn run() -> std::io::Result<()> {
    let mut terminal = terminal::enter()?;
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut model = Model {
        dirty: true,
        ..Model::default()
    };
    loop {
        if model.dirty {
            terminal.draw(|f| frame::draw(f, &model))?;
            model.dirty = false;
        }
        tokio::select! {
            Some(event) = events.next() => model.update(Msg::Term(event?)),
            _ = tick.tick() => model.update(Msg::Tick),
        }
        if model.quit {
            break;
        }
    }
    Ok(())
}
