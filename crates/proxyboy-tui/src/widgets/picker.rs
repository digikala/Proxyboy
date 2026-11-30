//! The system's open panel of the app (`Host::pick_file` and `Host::pick_directory` of
//! `crates/proxyboy-app/src/bridge.rs`, `open({ multiple: false, directory })` of the
//! React original): one file, or one folder, chosen from the disk. There is no native
//! dialog in a terminal (PLAN.md section 2): this is a popup over everything on
//! `ratatui-explorer`, which keeps the folder, its entries and the selection; the rows
//! are drawn here, so only the visible ones are built and each is clipped by display
//! width (D7).
//!
//! The folder shown is the popup's title. Folders come first, each ending in `/`, after
//! `../` for the folder above. Up/Down (`j`/`k`), Home/End (`g`/`G`), PageUp/PageDown
//! (Ctrl+U/Ctrl+D) move; Right, `l` or Enter open a folder, Left, `h` or Backspace go up;
//! Enter on a file chooses it, Space chooses what is highlighted; `.` or Ctrl+H shows the
//! hidden entries. Choosing a folder is choosing the highlighted one, or the folder shown
//! when `../` is highlighted, as an open panel's Open does with nothing selected. A click
//! highlights, a second on the same row opens or chooses; the wheel moves; Choose and
//! Cancel are buttons too. Escape or a click outside cancels, as the panel's Cancel.
//!
//! Listing a folder reads the disk on the loop: a folder listing is quick, and the app's
//! panel does the same on its own thread (the Diff path field reads folders the same way).

use std::path::{Path, PathBuf};

use crossterm::event::{Event, KeyCode, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use ratatui_explorer::{File, FileExplorer, FileExplorerBuilder, Input};

use super::button::{button, ButtonVariant};
use super::{key, rows, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

/// A file or a folder, as `open({ directory })` asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    File,
    Folder,
}

#[derive(Clone, Debug)]
pub struct Picker {
    pub kind: PickKind,
    explorer: FileExplorer,
    /// The path chosen, once `Submitted` was answered.
    pub chosen: Option<String>,
    /// Why the last folder could not be opened.
    pub error: Option<String>,
    /// The first row on screen.
    offset: usize,
    /// The popup, its rows, and the two buttons, for clicks.
    hit: Hit,
    list: Hit,
    choose: Hit,
    cancel: Hit,
}

fn folders_only(file: File) -> Option<File> {
    file.is_dir.then_some(file)
}

fn build(kind: PickKind, dir: &Path) -> std::io::Result<FileExplorer> {
    let builder = FileExplorerBuilder::default().working_dir(dir);
    let builder = match kind {
        PickKind::File => builder,
        PickKind::Folder => builder.filter_map(folders_only),
    };
    builder.build()
}

/// The folder a picker starts in: the one of `near` (the path the field holds) when it
/// can be listed, else the home folder, else the root.
fn start_in(near: &str) -> Vec<PathBuf> {
    let mut tries = Vec::new();
    if !near.is_empty() {
        let path = PathBuf::from(near);
        if path.is_dir() {
            tries.push(path.clone());
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            tries.push(parent.to_path_buf());
        }
    }
    if let Some(home) = dirs::home_dir() {
        tries.push(home);
    }
    tries.push(PathBuf::from("/"));
    tries
}

impl Picker {
    /// A picker for `kind`, open on the folder of `near` (empty for none). None when not
    /// even the root can be listed.
    pub fn new(kind: PickKind, near: &str) -> Option<Self> {
        let explorer = start_in(near)
            .into_iter()
            .find_map(|dir| build(kind, &dir).ok())?;
        let mut picker = Self {
            kind,
            explorer,
            chosen: None,
            error: None,
            offset: 0,
            hit: Hit::default(),
            list: Hit::default(),
            choose: Hit::default(),
            cancel: Hit::default(),
        };
        // The file the field holds is highlighted, as the panel shows it selected.
        if let Some(at) = picker
            .explorer
            .files()
            .iter()
            .position(|f| f.path == Path::new(near))
        {
            picker.explorer.set_selected_idx(at);
        }
        Some(picker)
    }

    /// The folder shown.
    pub fn folder(&self) -> String {
        self.explorer.cwd().display().to_string()
    }

    /// The entries shown, as their names (`../` and folders end in `/`).
    pub fn names(&self) -> Vec<&str> {
        self.explorer
            .files()
            .iter()
            .map(|f| f.name.as_str())
            .collect()
    }

    /// The name of the highlighted entry.
    pub fn highlighted(&self) -> Option<&str> {
        self.explorer
            .files()
            .get(self.explorer.selected_idx())
            .map(|f| f.name.as_str())
    }

    /// Opens a folder of the disk in the picker (a test, a path typed elsewhere).
    pub fn open_folder(&mut self, dir: impl Into<PathBuf>) -> bool {
        match self.explorer.set_cwd(dir) {
            Ok(()) => {
                self.error = None;
                self.offset = 0;
                true
            }
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        }
    }

    fn move_by(&mut self, input: Input) {
        // The explorer's moves expect at least one entry.
        if !self.explorer.files().is_empty() {
            let _ = self.explorer.handle(input);
        }
    }

    /// Opens the highlighted folder, or goes up for `../`.
    fn enter(&mut self) -> bool {
        let Some(file) = self.explorer.files().get(self.explorer.selected_idx()) else {
            return false;
        };
        if !file.is_dir {
            return false;
        }
        let path = file.path.clone();
        self.open_folder(path)
    }

    fn up(&mut self) {
        if let Some(parent) = self.explorer.cwd().parent().map(Path::to_path_buf) {
            let from = self.explorer.cwd().clone();
            if self.open_folder(parent) {
                // Back on the folder just left, as Finder does.
                if let Some(at) = self.explorer.files().iter().position(|f| f.path == from) {
                    self.explorer.set_selected_idx(at);
                }
            }
        }
    }

    /// Space, Choose, or Enter on a file: what is chosen, if anything can be.
    fn choose(&mut self) -> Option<WidgetEvent> {
        let file = self.explorer.files().get(self.explorer.selected_idx());
        let path = match (self.kind, file) {
            (PickKind::File, Some(file)) if !file.is_dir => file.path.clone(),
            (PickKind::Folder, Some(file)) if file.name != "../" => file.path.clone(),
            (PickKind::Folder, _) => self.explorer.cwd().clone(),
            (PickKind::File, _) => return None,
        };
        self.chosen = Some(path.display().to_string());
        Some(WidgetEvent::Submitted)
    }

    /// Enter: a folder opens, a file is chosen.
    fn activate(&mut self) -> Option<WidgetEvent> {
        let is_dir = self
            .explorer
            .files()
            .get(self.explorer.selected_idx())
            .is_some_and(|f| f.is_dir);
        if is_dir {
            self.enter();
            Some(WidgetEvent::Changed)
        } else {
            self.choose()
        }
    }

    fn toggle_hidden(&mut self) {
        let show = !self.explorer.show_hidden();
        if let Err(error) = self.explorer.set_show_hidden(show) {
            self.error = Some(error.to_string());
        }
    }

    /// The popup's rectangle in `frame`: centred, 72 columns at most, 22 rows at most.
    pub fn area(frame: Rect) -> Rect {
        let w = frame.width.saturating_sub(4).min(72);
        let h = frame.height.saturating_sub(2).min(22);
        Rect::new(
            frame.x + (frame.width - w) / 2,
            frame.y + (frame.height - h) / 2,
            w,
            h,
        )
    }

    pub fn draw(&mut self, f: &mut Frame, frame: Rect, theme: &Theme) {
        let area = Self::area(frame);
        self.hit.set(area);
        if area.width < 12 || area.height < 5 {
            return;
        }
        f.render_widget(Clear, area);
        let room = area.width.saturating_sub(4) as usize;
        let title = format!(" {} ", truncate_left(&self.folder(), room));
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.focused_border())
            .style(theme.menu_style())
            .title(Span::styled(
                title,
                theme.text().add_modifier(Modifier::BOLD),
            ));
        let inner = block.inner(area);
        f.render_widget(block, area);
        let inner = Rect::new(
            inner.x + 1,
            inner.y,
            inner.width.saturating_sub(2),
            inner.height,
        );

        // The rows, then the error if any, then the footer.
        let error_rows = u16::from(self.error.is_some());
        let list_h = inner.height.saturating_sub(1 + error_rows);
        let list = rows(inner, 0, list_h);
        self.list.set(list);
        let files = self.explorer.files();
        let selected = self.explorer.selected_idx();
        let h = list_h as usize;
        if selected < self.offset {
            self.offset = selected;
        } else if h > 0 && selected >= self.offset + h {
            self.offset = selected + 1 - h;
        }
        self.offset = self.offset.min(files.len().saturating_sub(h.max(1)));
        let text_w = list.width.saturating_sub(2) as usize;
        let lines: Vec<Line> = files
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(h)
            .map(|(i, file)| {
                let base = if file.is_dir {
                    theme.text()
                } else {
                    theme.muted_text()
                };
                let (mark, style) = if i == selected {
                    ("▸ ", theme.selected_row().add_modifier(Modifier::BOLD))
                } else {
                    ("  ", base)
                };
                Line::from(vec![
                    Span::styled(mark, style),
                    Span::styled(super::fit(&file.name, text_w), style),
                ])
            })
            .collect();
        if lines.is_empty() {
            f.render_widget(
                Paragraph::new(Span::styled("  nothing here", theme.placeholder())),
                list,
            );
        } else {
            f.render_widget(Paragraph::new(lines), list);
        }
        if let Some(error) = &self.error {
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate(error, inner.width as usize),
                    theme.err_text(),
                )),
                rows(inner, list_h, 1),
            );
        }

        // Hints on the left, Choose and Cancel on the right.
        let footer = rows(inner, inner.height.saturating_sub(1), 1);
        let choose = button("Choose").variant(ButtonVariant::Raised);
        let cancel = button("Cancel").variant(ButtonVariant::Ghost);
        let buttons_w = choose.width() + 1 + cancel.width();
        let hint = match self.kind {
            PickKind::File => "Enter open · Space choose · Backspace up · Esc cancel",
            PickKind::Folder => "Enter open · Space choose this folder · Backspace up · Esc cancel",
        };
        let hint_w = footer.width.saturating_sub(buttons_w + 1);
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(hint, hint_w as usize),
                theme.dim_text(),
            )),
            Rect::new(footer.x, footer.y, hint_w, 1),
        );
        if footer.width >= buttons_w {
            let x = footer.right() - buttons_w;
            let at = Rect::new(x, footer.y, choose.width(), 1);
            choose.draw(f, at, theme);
            self.choose.set(at);
            let at = Rect::new(x + choose.width() + 1, footer.y, cancel.width(), 1);
            cancel.draw(f, at, theme);
            self.cancel.set(at);
        } else {
            self.choose.set(Rect::default());
            self.cancel.set(Rect::default());
        }
    }

    /// `Submitted` when a path was chosen (it is in `chosen`), `Cancelled` on Escape, a
    /// click outside or Cancel, `Changed` when it moved. The picker owns every key while
    /// it is open; the owner only lets Ctrl+Q through first.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if let Event::Mouse(mouse) = event {
            let at = Position::new(mouse.column, mouse.row);
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    if !self.hit.contains(at) {
                        return Some(WidgetEvent::Cancelled);
                    }
                    if self.cancel.contains(at) {
                        return Some(WidgetEvent::Cancelled);
                    }
                    if self.choose.contains(at) {
                        return self.choose();
                    }
                    let list = self.list.get();
                    if list.contains(at) {
                        let i = self.offset + (at.y - list.y) as usize;
                        if i >= self.explorer.files().len() {
                            return None;
                        }
                        if i == self.explorer.selected_idx() {
                            return self.activate();
                        }
                        self.explorer.set_selected_idx(i);
                        return Some(WidgetEvent::Changed);
                    }
                    return None;
                }
                MouseEventKind::ScrollDown if self.hit.contains(at) => {
                    self.move_by(Input::Down);
                    return Some(WidgetEvent::Changed);
                }
                MouseEventKind::ScrollUp if self.hit.contains(at) => {
                    self.move_by(Input::Up);
                    return Some(WidgetEvent::Changed);
                }
                _ => return None,
            }
        }
        let key = key(event)?;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => return Some(WidgetEvent::Cancelled),
            KeyCode::Enter => return self.activate(),
            KeyCode::Char(' ') => return self.choose(),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(Input::Up),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(Input::Down),
            KeyCode::Home | KeyCode::Char('g') => self.move_by(Input::Home),
            KeyCode::End | KeyCode::Char('G') => self.move_by(Input::End),
            KeyCode::PageUp => self.move_by(Input::PageUp),
            KeyCode::PageDown => self.move_by(Input::PageDown),
            KeyCode::Char('u') if ctrl => self.move_by(Input::PageUp),
            KeyCode::Char('d') if ctrl => self.move_by(Input::PageDown),
            KeyCode::Char('h') if ctrl => self.toggle_hidden(),
            KeyCode::Char('.') => self.toggle_hidden(),
            KeyCode::Left | KeyCode::Backspace | KeyCode::Char('h') => self.up(),
            KeyCode::Right | KeyCode::Char('l') => {
                self.enter();
            }
            _ => return None,
        }
        Some(WidgetEvent::Changed)
    }
}

/// `text` clipped from the left with `…`, so the end of a long path shows.
fn truncate_left(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    let reversed: String = text.chars().rev().collect();
    truncate(&reversed, max).chars().rev().collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};

    /// A folder of the scratch space with two folders, two files and a hidden file.
    fn tree(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("proxyboy-picker-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("flags/v2")).unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("banner.json"), "{}").unwrap();
        std::fs::write(root.join("flags/on.json"), "true").unwrap();
        std::fs::write(root.join("zeta.http"), "HTTP/1.1 200 OK\n\n").unwrap();
        std::fs::write(root.join(".hidden"), "").unwrap();
        root
    }

    #[test]
    fn folders_come_first_and_enter_opens_or_chooses() {
        let root = tree("enter");
        let mut picker = Picker::new(PickKind::File, root.join("banner.json").to_str().unwrap())
            .expect("a picker");
        assert_eq!(picker.folder(), root.display().to_string());
        assert_eq!(
            picker.names(),
            ["../", "assets/", "flags/", "banner.json", "zeta.http"]
        );
        // The field's file is highlighted.
        assert_eq!(picker.highlighted(), Some("banner.json"));
        // Up twice to flags/, Enter opens it.
        picker.handle(&press(KeyCode::Up));
        assert_eq!(picker.highlighted(), Some("flags/"));
        assert_eq!(
            picker.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(picker.names(), ["../", "v2/", "on.json"]);
        picker.handle(&press(KeyCode::Char('G')));
        assert_eq!(
            picker.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Submitted)
        );
        assert_eq!(
            picker.chosen.as_deref(),
            Some(root.join("flags/on.json").to_str().unwrap())
        );
        // Backspace goes up, back on the folder left.
        picker.handle(&press(KeyCode::Backspace));
        assert_eq!(picker.highlighted(), Some("flags/"));
        // `.` shows the hidden file.
        picker.handle(&press(KeyCode::Char('.')));
        assert!(picker.names().contains(&".hidden"));
        assert_eq!(
            picker.handle(&press(KeyCode::Esc)),
            Some(WidgetEvent::Cancelled)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_picker_lists_folders_and_chooses_one() {
        let root = tree("folder");
        let mut picker = Picker::new(PickKind::Folder, root.to_str().unwrap()).expect("a picker");
        assert_eq!(picker.names(), ["../", "assets/", "flags/"]);
        // `../` highlighted: Space chooses the folder shown.
        picker.handle(&press(KeyCode::Char('g')));
        assert_eq!(
            picker.handle(&press(KeyCode::Char(' '))),
            Some(WidgetEvent::Submitted)
        );
        assert_eq!(picker.chosen.as_deref(), Some(root.to_str().unwrap()));
        picker.handle(&press(KeyCode::Char('j')));
        picker.handle(&press(KeyCode::Char('j')));
        picker.handle(&press(KeyCode::Char(' ')));
        assert_eq!(
            picker.chosen.as_deref(),
            Some(root.join("flags").to_str().unwrap())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn clicks_highlight_then_choose_and_outside_cancels() {
        let root = tree("click");
        let t = theme();
        let mut picker = Picker::new(PickKind::File, root.to_str().unwrap()).expect("a picker");
        let frame = Rect::new(0, 0, 80, 24);
        render(80, 24, |f| picker.draw(f, frame, &t));
        let list = picker.list.get();
        // banner.json is the fourth row.
        let row = list.y + 3;
        assert_eq!(
            picker.handle(&click_at(list.x + 4, row)),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(picker.highlighted(), Some("banner.json"));
        assert_eq!(
            picker.handle(&click_at(list.x + 4, row)),
            Some(WidgetEvent::Submitted)
        );
        assert_eq!(picker.handle(&click_at(0, 0)), Some(WidgetEvent::Cancelled));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn long_paths_keep_their_end() {
        assert_eq!(truncate_left("/a/very/long/path", 8), "…ng/path");
        assert_eq!(truncate_left("/short", 8), "/short");
    }
}
