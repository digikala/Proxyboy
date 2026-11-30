//! `UpdateDialog` of `crates/proxyboy-app/src/screens/update_dialog.rs`
//! (`src/features/UpdateDialog.tsx`): what the latest check found, with the change log
//! and the download of the new version. The frame draws it while `Ui.dialog` is
//! `Dialog::Update`, as App.tsx's `Dialogs` does.
//!
//! The dialog is the one popup of D5 while it is open and owns every key. Escape, the
//! scrim and the `x` close it; Tab, Shift+Tab, Left and Right walk the footer's buttons
//! (none has the focus when it opens: the app focuses the dialog itself) and Enter or
//! Space presses the focused one; a click presses any. The change log scrolls under
//! Up/Down, `j k g G ^d ^u`, PageUp/PageDown, Home/End and the wheel, as its
//! `max-h-[240px] overflow-auto` box does under the pointer.
//!
//! The app's 540px and 420px are 72 and 48 columns here, so the footer's note and its
//! two buttons fit side by side as they do in the window. Prose wraps by words (the
//! change log is a body); `•` is `·` and the outlined notices are drawn with box
//! lines (D7).

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone as _, Utc};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthChar as _;

use proxyboy_host::update::UpdateCheck;
use proxyboy_logic::format::format_bytes;
use proxyboy_logic::platform::{arch_label, home_relative, FILE_MANAGER, IS_WINDOWS, THIS_MACHINE};

use crate::model::frame::Target;
use crate::model::ui::Dialog;
use crate::model::update::{DownloadState, UpdateButton, UpdateDialogState};
use crate::model::Model;
use crate::msg::HostRequest;
use crate::theme::Theme;
use crate::widgets::button::{button, ButtonRow, ButtonVariant};
use crate::widgets::dialog::{dialog, Dialog as DialogWidget};
use crate::widgets::{key, truncate, width, wrap, WidgetEvent};

const TITLE: &str = "Software update";
/// `width(540.)` and `width(420.)`, in columns (see the module's note).
const WIDTH: u16 = 72;
const LATEST_WIDTH: u16 = 48;
/// `p-5`: the body's room on each side.
const PAD: u16 = 2;
/// `max-h-[240px]` at `leading-[1.5]` of 13px text: twelve lines of the change log.
const CHANGELOG_ROWS: usize = 12;
/// The dialog's frame margin and chrome (border, title, rules, footer): the rows a body
/// cannot have (`widgets::dialog`).
const CHROME_ROWS: u16 = 2 + 6;

// ---------------------------------------------------------------------------- dates

/// `formatDate`: a release date as the reader's calendar says it ("November 23, 2026"),
/// or None when there is none or it does not parse. Reads what `new Date(iso)` reads in
/// practice: ISO 8601 dates and times (with or without seconds and zone, `T` or a space),
/// a year and month or a year alone, and RFC 2822.
pub fn format_date(iso: Option<&str>) -> Option<String> {
    let iso = iso?.trim();
    // A bare date is a calendar day, not a moment: shown in local time it would be the
    // day before for anyone west of Greenwich.
    if let Ok(day) = NaiveDate::parse_from_str(iso, "%Y-%m-%d") {
        return Some(long_date(day));
    }
    moment(iso).map(|moment| long_date(moment.date_naive()))
}

/// The moment `new Date(iso)` would make, on the local clock.
fn moment(iso: &str) -> Option<DateTime<Local>> {
    let local = |moment: DateTime<chrono::FixedOffset>| moment.with_timezone(&Local);
    if let Ok(moment) = DateTime::parse_from_rfc3339(iso) {
        return Some(local(moment));
    }
    if let Ok(moment) = DateTime::parse_from_rfc2822(iso) {
        return Some(local(moment));
    }
    // "YYYY-MM" and "YYYY" are midnight UTC on the first day, as a date-only form is.
    let first_day = if iso.len() == 7 {
        NaiveDate::parse_from_str(&format!("{iso}-01"), "%Y-%m-%d").ok()
    } else if iso.len() == 4 && iso.bytes().all(|b| b.is_ascii_digit()) {
        NaiveDate::parse_from_str(&format!("{iso}-01-01"), "%Y-%m-%d").ok()
    } else {
        None
    };
    if let Some(day) = first_day {
        return Some(
            Utc.from_utc_datetime(&day.and_hms_opt(0, 0, 0)?)
                .with_timezone(&Local),
        );
    }
    // A time with a zone but no seconds; "Z" is +00:00.
    let text = iso.replace('T', " ");
    let zoned = match text.strip_suffix(['Z', 'z']) {
        Some(rest) => format!("{rest}+00:00"),
        None => text.clone(),
    };
    for format in [
        "%Y-%m-%d %H:%M%:z",
        "%Y-%m-%d %H:%M%z",
        "%Y-%m-%d %H:%M:%S%.f%z",
    ] {
        if let Ok(moment) = DateTime::parse_from_str(&zoned, format) {
            return Some(local(moment));
        }
    }
    // Without a zone, `new Date` reads a time as local time.
    ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(&text, format).ok())
        .and_then(|moment| Local.from_local_datetime(&moment).earliest())
}

/// `toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' })`
/// in English.
fn long_date(day: NaiveDate) -> String {
    day.format("%B %-d, %Y").to_string()
}

// ---------------------------------------------------------------------------- content

/// The check the dialog shows the release of, when there is a newer one.
fn available(model: &Model) -> Option<&UpdateCheck> {
    model
        .update
        .check
        .as_ref()
        .filter(|check| check.update_available)
}

/// The footer's buttons, in the app's order: Close, then what the download allows.
fn buttons(model: &Model) -> Vec<UpdateButton> {
    let mut out = vec![UpdateButton::Close];
    let Some(check) = available(model) else {
        return out;
    };
    match &model.update.download {
        DownloadState::Idle if check.download.is_some() => out.push(UpdateButton::Download),
        DownloadState::Idle => {}
        DownloadState::Downloading => out.push(UpdateButton::Downloading),
        DownloadState::Failed(_) => out.push(UpdateButton::Retry),
        DownloadState::Done(path) => out.push(UpdateButton::Reveal(path.clone())),
    }
    out
}

fn footer(kinds: &[UpdateButton], focus: Option<usize>) -> ButtonRow {
    let row = kinds
        .iter()
        .map(|kind| match kind {
            UpdateButton::Close => button("Close"),
            UpdateButton::Download => button("Download"),
            UpdateButton::Downloading => button("Downloading…").disabled(true),
            UpdateButton::Retry => button("Try again"),
            UpdateButton::Reveal(_) => {
                button(format!("Show in {FILE_MANAGER}")).variant(ButtonVariant::Signal)
            }
        })
        .collect();
    ButtonRow::new(row).right_aligned(true).focus(focus)
}

/// `text` as words in their styles, broken into lines of at most `max` columns at
/// spaces (runs of spaces collapse; a word wider than a line is cut, as `break-all`).
fn wrap_spans(pieces: &[(&str, Style)], max: usize) -> Vec<Line<'static>> {
    let mut words: Vec<Vec<(char, Style)>> = vec![Vec::new()];
    for (text, style) in pieces {
        for ch in text.chars() {
            if ch == ' ' {
                if words.last().is_some_and(|w| !w.is_empty()) {
                    words.push(Vec::new());
                }
            } else {
                words.last_mut().expect("a word").push((ch, *style));
            }
        }
    }
    words.retain(|w| !w.is_empty());
    let cw = |ch: char| ch.width().unwrap_or(0);
    let mut lines: Vec<Vec<(char, Style)>> = Vec::new();
    let mut line: Vec<(char, Style)> = Vec::new();
    let mut used = 0;
    for word in words {
        let w: usize = word.iter().map(|(ch, _)| cw(*ch)).sum();
        if used > 0 && used + 1 + w <= max {
            let style = line.last().map_or_else(Style::new, |(_, s)| *s);
            line.push((' ', style));
            line.extend(word);
            used += 1 + w;
            continue;
        }
        if used > 0 {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        for (ch, style) in word {
            if used + cw(ch) > max && used > 0 {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push((ch, style));
            used += cw(ch);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
        .into_iter()
        .map(|chars| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut run = String::new();
            let mut at = None;
            for (ch, style) in chars {
                if at.is_some_and(|s| s != style) {
                    spans.push(Span::styled(std::mem::take(&mut run), at.unwrap()));
                }
                at = Some(style);
                run.push(ch);
            }
            if let Some(style) = at {
                spans.push(Span::styled(run, style));
            }
            Line::from(spans)
        })
        .collect()
}

/// `rounded-[5px] border border-line p-3`: the lines in an outline `max` columns wide.
fn notice(inner: Vec<Line<'static>>, max: usize, theme: &Theme) -> Vec<Line<'static>> {
    let border = theme.border();
    let room = max.saturating_sub(4);
    let mut out = vec![Line::styled(
        format!("╭{}╮", "─".repeat(max.saturating_sub(2))),
        border,
    )];
    for line in inner {
        let pad = room.saturating_sub(line.width());
        let mut spans = vec![Span::styled("│ ", border)];
        spans.extend(line.spans);
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(" │", border));
        out.push(Line::from(spans));
    }
    out.push(Line::styled(
        format!("╰{}╯", "─".repeat(max.saturating_sub(2))),
        border,
    ));
    out
}

/// The title and the "You have x → y" line.
fn heading(check: &UpdateCheck, max: usize, theme: &Theme) -> Vec<Line<'static>> {
    let latest = check.latest_version.clone().unwrap_or_default();
    let mut lines = vec![Line::styled(
        truncate(&format!("Proxyboy {latest} is available"), max),
        theme.text().add_modifier(Modifier::BOLD),
    )];
    let published = format_date(check.published_at.as_deref())
        .map(|day| format!(" · published {day}"))
        .unwrap_or_default();
    lines.extend(wrap_spans(
        &[
            ("You have ", theme.muted_text()),
            (&check.current_version, theme.muted_text()),
            (" → ", theme.muted_text()),
            (&latest, theme.text()),
            (&published, theme.muted_text()),
        ],
        max,
    ));
    lines
}

/// The entries of the change log, each its version and date, then its changes.
fn changelog(check: &UpdateCheck, max: usize, theme: &Theme) -> Vec<Line<'static>> {
    if check.changelog.is_empty() {
        return vec![Line::styled("No change log.", theme.dim_text())];
    }
    let mut lines = Vec::new();
    for (i, entry) in check.changelog.iter().enumerate() {
        if i > 0 {
            // `gap-3`
            lines.push(Line::default());
        }
        let mut head = vec![Span::styled(truncate(&entry.version, max), theme.text())];
        if let Some(day) = format_date(entry.date.as_deref()) {
            let room = max.saturating_sub(width(&entry.version) + 2);
            if room > 0 {
                head.push(Span::raw("  "));
                head.push(Span::styled(truncate(&day, room), theme.dim_text()));
            }
        }
        lines.push(Line::from(head));
        // `list-disc pl-5 marker:text-faint`: the marker in two columns, then the text.
        for change in &entry.changes {
            for (n, text) in wrap(change, max.saturating_sub(4)).into_iter().enumerate() {
                let marker = if n == 0 { " · " } else { "   " };
                lines.push(Line::from(vec![
                    Span::styled(marker, theme.dim_text()),
                    Span::raw(" "),
                    Span::styled(text, theme.text()),
                ]));
            }
        }
    }
    lines
}

/// The zip's name and size, and what became of its download; or why there is none.
fn file_part(
    check: &UpdateCheck,
    download: &DownloadState,
    max: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let room = max.saturating_sub(4);
    let Some(file) = &check.download else {
        let text = format!(
            "This release has no download for {THIS_MACHINE} ({}), so there is nothing to download here.",
            arch_label(&check.arch)
        );
        let inner = wrap(&text, room)
            .into_iter()
            .map(|line| Line::styled(line, theme.muted_text()))
            .collect();
        return notice(inner, max, theme);
    };
    let size = file.size.map(|size| format_bytes(Some(size)));
    let size_width = size.as_deref().map_or(0, |s| width(s) + 2);
    let mut name = vec![Span::styled(
        truncate(&file.file_name, max.saturating_sub(size_width)),
        theme.text(),
    )];
    if let Some(size) = size {
        name.push(Span::raw("  "));
        name.push(Span::styled(size, theme.muted_text()));
    }
    let mut lines = vec![Line::from(name)];
    match download {
        DownloadState::Done(path) => {
            let saved = home_relative(path);
            let mut inner = wrap_spans(
                &[("Saved to ", theme.signal_text()), (&saved, theme.text())],
                room,
            );
            let how = if IS_WINDOWS {
                "To install, quit Proxyboy, unzip the file and run the installer inside it."
            } else {
                "To install, quit Proxyboy, unzip the file and replace Proxyboy.app in Applications with the new one."
            };
            inner.extend(
                wrap(how, room)
                    .into_iter()
                    .map(|line| Line::styled(line, theme.muted_text())),
            );
            lines.extend(notice(inner, max, theme));
        }
        DownloadState::Failed(error) => {
            let inner = wrap(error, room)
                .into_iter()
                .map(|line| Line::styled(line, theme.err_text()))
                .collect();
            lines.extend(notice(inner, max, theme));
        }
        DownloadState::Idle | DownloadState::Downloading => {}
    }
    lines
}

// ---------------------------------------------------------------------------- drawing

/// The dialog over the frame. Records itself for the mouse in the model.
pub fn draw(f: &mut Frame, area: Rect, which: Dialog, model: &mut Model, theme: &Theme) {
    let Dialog::Update = which;
    let kinds = buttons(model);
    let row = footer(&kinds, model.update.dialog.focus);
    let room_rows = area.height.saturating_sub(CHROME_ROWS) as usize;

    let Some(check) = available(model).cloned() else {
        let version = model
            .update
            .check
            .as_ref()
            .map(|check| check.current_version.clone())
            .unwrap_or_else(|| model.update.current_version.clone());
        let d = dialog(TITLE).width(LATEST_WIDTH).body_height(3).footer(row);
        let body = d.draw(f, area, theme);
        let max = body.width.saturating_sub(2 * PAD) as usize;
        let lines = wrap_spans(
            &[
                ("Proxyboy ", theme.muted_text()),
                (&version, theme.text()),
                (" is the latest version.", theme.muted_text()),
            ],
            max,
        );
        paragraph(f, inset(body, 1), lines);
        finish(model, area, d, kinds, Rect::default(), 0, 0);
        return;
    };

    let d = dialog(TITLE).width(WIDTH);
    let max = d.rect(area).width.saturating_sub(2 + 2 * PAD).max(1) as usize;
    let head = heading(&check, max, theme);
    // The change log keeps its last two columns for the scroll bar.
    let log = changelog(&check, max.saturating_sub(2).max(1), theme);
    let file = file_part(&check, &model.update.download, max, theme);
    // Padding, heading, gap, caption and rule, the log, gap, the file, padding.
    let fixed = 1 + head.len() + 1 + 2 + 1 + file.len() + 1;
    let log_rows = log
        .len()
        .min(CHANGELOG_ROWS)
        .min(room_rows.saturating_sub(fixed))
        .max(1);
    let d = d.body_height((fixed + log_rows) as u16).footer(row);
    let body = d.draw(f, area, theme);

    // The footer's note: `min-w-0 flex-1 text-[11px] text-faint`, left of the buttons.
    if matches!(
        model.update.download,
        DownloadState::Idle | DownloadState::Downloading
    ) && check.download.is_some()
        && d.rect(area).height >= 8
    {
        let line = Rect::new(
            body.x + 1,
            body.bottom() + 1,
            body.width.saturating_sub(2),
            1,
        );
        let room = line
            .width
            .saturating_sub(d.footer.as_ref().map_or(0, ButtonRow::width) + 1);
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate("The zip is saved to your Downloads folder.", room as usize),
                theme.dim_text(),
            )),
            Rect::new(line.x, line.y, room, 1),
        );
    }

    let text = inset(body, 0);
    let mut y = text.y + 1;
    let bottom = text.bottom();
    let put = |f: &mut Frame, lines: Vec<Line<'static>>, y: &mut u16| {
        let rows = (lines.len() as u16).min(bottom.saturating_sub(*y));
        paragraph(f, Rect::new(text.x, *y, text.width, rows), lines);
        *y += rows;
    };
    put(f, head, &mut y);
    y += 1;
    put(
        f,
        vec![
            Line::styled("WHAT'S NEW", theme.dim_text()),
            Line::styled("─".repeat(text.width as usize), theme.border()),
        ],
        &mut y,
    );
    let log_rect = Rect::new(
        text.x,
        y,
        text.width,
        (log_rows as u16).min(bottom.saturating_sub(y)),
    );
    let max_scroll = log.len().saturating_sub(log_rect.height as usize) as u16;
    let scroll = model.update.dialog.scroll.min(max_scroll);
    let shown: Vec<Line<'static>> = log
        .iter()
        .skip(scroll as usize)
        .take(log_rect.height as usize)
        .cloned()
        .collect();
    paragraph(f, log_rect, shown);
    scroll_bar(f, log_rect, scroll, max_scroll, log.len(), theme);
    y += log_rect.height + 1;
    put(f, file, &mut y);

    model.update.dialog.scroll = scroll;
    finish(model, area, d, kinds, log_rect, max_scroll, log_rect.height);
}

/// Keeps what the mouse and the keys need from this draw.
fn finish(
    model: &mut Model,
    area: Rect,
    d: DialogWidget,
    kinds: Vec<UpdateButton>,
    changelog: Rect,
    max_scroll: u16,
    page: u16,
) {
    model.frame.hit.push(d.rect(area), Target::Dialog);
    let state = &mut model.update.dialog;
    state.changelog = changelog;
    state.max_scroll = max_scroll;
    state.page = page;
    state.drawn = Some((d, kinds));
}

/// The body's text column: `p-5` at the sides, `top` rows down.
fn inset(body: Rect, top: u16) -> Rect {
    Rect::new(
        body.x + PAD.min(body.width),
        body.y + top.min(body.height),
        body.width.saturating_sub(2 * PAD),
        body.height.saturating_sub(top),
    )
}

fn paragraph(f: &mut Frame, area: Rect, lines: Vec<Line<'static>>) {
    if area.width > 0 && area.height > 0 {
        f.render_widget(Paragraph::new(lines), area);
    }
}

/// `overflow_y_scrollbar`: a track at the log's right edge with the thumb where the view
/// is, drawn only when the log is longer than its box.
fn scroll_bar(f: &mut Frame, area: Rect, scroll: u16, max_scroll: u16, len: usize, theme: &Theme) {
    if max_scroll == 0 || area.height == 0 || area.width == 0 {
        return;
    }
    let h = area.height as usize;
    let thumb = (h * h / len.max(1)).clamp(1, h);
    let at = (scroll as usize * (h - thumb)) / max_scroll as usize;
    let lines: Vec<Line<'static>> = (0..h)
        .map(|row| {
            if (at..at + thumb).contains(&row) {
                Line::styled("┃", theme.muted_text())
            } else {
                Line::styled("│", theme.border())
            }
        })
        .collect();
    paragraph(
        f,
        Rect::new(area.right() - 1, area.y, 1, area.height),
        lines,
    );
}

/// The dialog is not open: what it kept goes, so it opens scrolled to the top with no
/// button focused, as a new dialog does.
pub fn closed(model: &mut Model) {
    let state = &mut model.update.dialog;
    if state.drawn.is_some() || state.scroll != 0 || state.focus.is_some() {
        *state = UpdateDialogState::default();
    }
}

// ---------------------------------------------------------------------------- events

/// The rows a key scrolls the change log by, or None when it is not a scrolling key.
fn scroll_by(key: &KeyEvent, page: u16) -> Option<i32> {
    let page = i32::from(page.max(1));
    let half = (page / 2).max(1);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    Some(match key.code {
        KeyCode::Char('d') if ctrl => half,
        KeyCode::Char('u') if ctrl => -half,
        _ if ctrl => return None,
        KeyCode::Down | KeyCode::Char('j') => 1,
        KeyCode::Up | KeyCode::Char('k') => -1,
        KeyCode::PageDown => page,
        KeyCode::PageUp => -page,
        KeyCode::Home | KeyCode::Char('g') => i32::MIN,
        KeyCode::End | KeyCode::Char('G') => i32::MAX,
        _ => return None,
    })
}

fn scroll(model: &mut Model, by: i32) {
    let state = &mut model.update.dialog;
    let next = (i64::from(state.scroll) + i64::from(by)).clamp(0, i64::from(state.max_scroll));
    if next != i64::from(state.scroll) {
        state.scroll = next as u16;
        model.dirty = true;
    }
}

fn close(model: &mut Model) {
    model.dirty |= model.ui.open_dialog(None);
    closed(model);
}

/// A key or a mouse event while the dialog is open (the frame keeps Ctrl+Q).
pub fn handle(model: &mut Model, event: &Event) {
    if let Event::Mouse(mouse) = event {
        let at = Position::new(mouse.column, mouse.row);
        let over_log = model.update.dialog.changelog.contains(at);
        match mouse.kind {
            MouseEventKind::ScrollDown if over_log => return scroll(model, 3),
            MouseEventKind::ScrollUp if over_log => return scroll(model, -3),
            MouseEventKind::Down(_) => {}
            _ => return,
        }
    }
    if let Some(key) = key(event) {
        if let Some(by) = scroll_by(key, model.update.dialog.page) {
            return scroll(model, by);
        }
    }
    let (mut d, kinds) = match model.update.dialog.drawn.take() {
        Some(drawn) => drawn,
        None => {
            let kinds = buttons(model);
            (dialog(TITLE).footer(footer(&kinds, None)), kinds)
        }
    };
    if let Some(row) = &mut d.footer {
        row.set_focus(model.update.dialog.focus);
    }
    let answer = d.handle(event);
    model.update.dialog.focus = d.footer.as_ref().and_then(|row| row.focused);
    model.update.dialog.drawn = Some((d, kinds.clone()));
    match answer {
        Some(WidgetEvent::Cancelled) => close(model),
        Some(WidgetEvent::Selected(i)) => {
            model.update.dialog.focus = Some(i);
            model.dirty = true;
            if let Some(kind) = kinds.get(i) {
                press(model, kind.clone());
            }
        }
        Some(_) => model.dirty = true,
        None => {}
    }
}

/// A footer button pressed.
fn press(model: &mut Model, kind: UpdateButton) {
    match kind {
        UpdateButton::Close => close(model),
        UpdateButton::Download | UpdateButton::Retry => {
            model.dirty |= model.update.start_download(&mut model.requests);
        }
        UpdateButton::Downloading => {}
        UpdateButton::Reveal(path) => model
            .requests
            .push(HostRequest::RevealDownloadedUpdate(path)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::{HostResult, Msg};
    use crate::views::test;
    use crate::widgets::test::{click_at, press, press_with, render, theme};
    use crossterm::event::{MouseButton, MouseEvent};
    use proxyboy_logic::mock_traffic::{Mock, MockOptions, UpdateMode};

    const SIZES: [(u16, u16); 3] = [(80, 24), (120, 40), (200, 60)];
    const SAVED: &str = "/Users/me/Downloads/Proxyboy-1.2.0-arm64.zip";

    fn shot(model: &mut Model) -> String {
        let (w, h) = model.size;
        let t = theme();
        render(w, h, |f| crate::views::frame::draw(f, model, &t))
    }

    fn send(model: &mut Model, event: Event) {
        model.update(Msg::Term(event));
    }

    fn key(model: &mut Model, code: KeyCode) {
        send(model, press(code));
    }

    /// What the mock's update server answers in `mode`.
    fn check(mode: UpdateMode) -> UpdateCheck {
        Mock::new(
            MockOptions {
                seed: 0,
                quiet: true,
                update: mode,
            },
            1_700_000_000_000,
        )
        .check_for_update("https://updates.example.com")
        .expect("the mock answers")
    }

    /// The mock's model at `width` x `height` with the check of `mode` known and the
    /// dialog open and drawn.
    fn open(width: u16, height: u16, mode: UpdateMode) -> Model {
        let mut model = test::model(width, height);
        let _ = model
            .update
            .take_check(check(mode), "https://updates.example.com".into());
        let _ = model.ui.open_dialog(Some(Dialog::Update));
        let _ = shot(&mut model);
        model
    }

    fn requests(model: &mut Model) -> Vec<HostRequest> {
        model.take_requests()
    }

    #[test]
    fn the_dialog_in_each_state_at_the_three_sizes() {
        for (w, h) in SIZES {
            let mut model = open(w, h, UpdateMode::Newer);
            insta::assert_snapshot!(format!("available_{w}x{h}"), shot(&mut model));
            let _ = model.update.start_download(&mut Vec::new());
            insta::assert_snapshot!(format!("downloading_{w}x{h}"), shot(&mut model));
            model.update(Msg::Host(HostResult::UpdateDownloaded(Ok(SAVED.into()))));
            insta::assert_snapshot!(format!("done_{w}x{h}"), shot(&mut model));
            let _ = model.update.downloaded(Err(check_failed()));
            insta::assert_snapshot!(format!("failed_{w}x{h}"), shot(&mut model));
        }
    }

    fn check_failed() -> String {
        "The downloaded file does not match the checksum files.example.com announced, so it was not kept. It may be damaged or may have been changed on the way.".into()
    }

    #[test]
    fn the_latest_version_and_a_release_without_a_zip() {
        let mut model = open(80, 24, UpdateMode::None);
        let out = shot(&mut model);
        assert!(
            out.contains("Proxyboy 1.1.0 is the latest version."),
            "{out}"
        );
        assert!(!out.contains("Download"));
        insta::assert_snapshot!("latest_80x24", out);

        let mut model = open(120, 40, UpdateMode::NoArch);
        let out = shot(&mut model);
        assert!(!out.contains("[ Download ]"));
        assert!(!out.contains("The zip is saved"));
        insta::assert_snapshot!("noarch_120x40", out);
    }

    #[test]
    fn the_app_copy_is_shown() {
        let mut model = open(200, 60, UpdateMode::Newer);
        let out = shot(&mut model);
        for text in [
            "Software update",
            "Proxyboy 1.2.0 is available",
            "You have 1.1.0 → 1.2.0 · published November 23, 2026",
            "WHAT'S NEW",
            "1.2.0  November 23, 2026",
            " ·  Mock: a mock can now answer with a different file per HTTP",
            "Proxyboy-1.2.0-arm64.zip  7.9 MB",
            "The zip is saved to your Downloads folder.",
            "[ Close ]",
            "[ Download ]",
        ] {
            assert!(out.contains(text), "{text:?} missing in\n{out}");
        }
        let _ = model.update.downloaded(Ok(SAVED.into()));
        let out = shot(&mut model);
        for text in [
            "Saved to ~/Downloads/Proxyboy-1.2.0-arm64.zip",
            "To install, quit Proxyboy, unzip the file and replace",
            &format!("[ Show in {FILE_MANAGER} ]"),
        ] {
            assert!(out.contains(text), "{text:?} missing in\n{out}");
        }
        assert!(!out.contains("The zip is saved"));
    }

    #[test]
    fn tab_and_enter_download_then_reveal_and_esc_closes() {
        let mut model = open(120, 40, UpdateMode::Newer);
        let _ = requests(&mut model);
        // Nothing has the focus when it opens: Enter presses nothing.
        key(&mut model, KeyCode::Enter);
        assert!(requests(&mut model).is_empty());
        assert_eq!(model.ui.dialog, Some(Dialog::Update));
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.update.dialog.focus, Some(0));
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.update.dialog.focus, Some(1));
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.update.download, DownloadState::Downloading);
        assert!(matches!(
            requests(&mut model).as_slice(),
            [HostRequest::DownloadUpdate(d)] if d.file_name == "Proxyboy-1.2.0-arm64.zip"
        ));
        let out = shot(&mut model);
        assert!(out.contains("[ Downloading… ]"));
        // Disabled while it runs.
        key(&mut model, KeyCode::Enter);
        assert!(requests(&mut model).is_empty());

        model.update(Msg::Host(HostResult::UpdateDownloaded(Ok(SAVED.into()))));
        let _ = shot(&mut model);
        key(&mut model, KeyCode::Char(' '));
        assert!(matches!(
            requests(&mut model).as_slice(),
            [HostRequest::RevealDownloadedUpdate(path)] if path == SAVED
        ));
        // Revealing leaves the dialog open; trouble comes back as a toast.
        assert_eq!(model.ui.dialog, Some(Dialog::Update));
        model.update(Msg::Host(HostResult::UpdateRevealed(Err(
            "No such file".into()
        ))));
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("No such file")
        );

        // Shift+Tab and Left walk back; Esc closes, one step.
        send(&mut model, press(KeyCode::BackTab));
        assert_eq!(model.update.dialog.focus, Some(0));
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.ui.dialog, None);
        let _ = shot(&mut model);
        assert!(model.update.dialog.drawn.is_none());
        assert_eq!(model.update.dialog.focus, None);
        // The download survives closing the dialog.
        assert_eq!(model.update.download, DownloadState::Done(SAVED.into()));
    }

    #[test]
    fn a_failed_download_is_tried_again_and_close_closes() {
        let mut model = open(120, 40, UpdateMode::BadZip);
        let _ = model.update.start_download(&mut Vec::new());
        model.update(Msg::Host(HostResult::UpdateDownloaded(Err(check_failed()))));
        let out = shot(&mut model);
        assert!(out.contains("[ Try again ]"));
        assert!(out.contains("The downloaded file does not match"));
        // Left from nothing focused wraps to the last button.
        key(&mut model, KeyCode::Left);
        assert_eq!(model.update.dialog.focus, Some(1));
        key(&mut model, KeyCode::Enter);
        assert!(matches!(
            requests(&mut model).as_slice(),
            [HostRequest::DownloadUpdate(_)]
        ));
        let _ = shot(&mut model);
        key(&mut model, KeyCode::Left);
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.ui.dialog, None);
    }

    #[test]
    fn buttons_the_x_and_the_scrim_answer_the_mouse() {
        let mut model = open(120, 40, UpdateMode::Newer);
        let _ = requests(&mut model);
        let out = shot(&mut model);
        let (x, y) = find(&out, "[ Download ]");
        send(&mut model, click_at(x + 2, y));
        assert_eq!(model.update.download, DownloadState::Downloading);
        assert_eq!(requests(&mut model).len(), 1);

        let surface = model.frame.hit.rect(Target::Dialog).unwrap();
        // Inside, on nothing: stays open.
        send(&mut model, click_at(surface.x + 2, surface.y + 3));
        assert_eq!(model.ui.dialog, Some(Dialog::Update));
        // The `x`.
        send(&mut model, click_at(surface.right() - 2, surface.y + 1));
        assert_eq!(model.ui.dialog, None);

        let _ = model.ui.open_dialog(Some(Dialog::Update));
        let out = shot(&mut model);
        let (x, y) = find(&out, "[ Close ]");
        send(&mut model, click_at(x + 2, y));
        assert_eq!(model.ui.dialog, None);

        let _ = model.ui.open_dialog(Some(Dialog::Update));
        let _ = shot(&mut model);
        send(&mut model, click_at(0, 0));
        assert_eq!(model.ui.dialog, None);
    }

    /// Where `text` starts in a drawn screen, by column and row.
    fn find(out: &str, text: &str) -> (u16, u16) {
        out.lines()
            .enumerate()
            .find_map(|(row, line)| {
                let line = line.trim_start_matches('"');
                line.find(text)
                    .map(|at| (width(&line[..at]) as u16, row as u16))
            })
            .unwrap_or_else(|| panic!("{text:?} not drawn"))
    }

    /// A change log longer than its box.
    fn long_check() -> UpdateCheck {
        let mut check = check(UpdateMode::Newer);
        let entry = check.changelog[0].clone();
        check.changelog = (0..8)
            .map(|i| {
                let mut entry = entry.clone();
                entry.version = format!("1.{}.0", 9 - i);
                entry
            })
            .collect();
        check
    }

    #[test]
    fn the_change_log_scrolls_by_keys_and_wheel() {
        let mut model = test::model(120, 40);
        let _ = model.update.take_check(long_check(), "u".into());
        let _ = model.ui.open_dialog(Some(Dialog::Update));
        let out = shot(&mut model);
        assert!(out.contains("1.9.0"));
        let page = model.update.dialog.page;
        assert_eq!(page as usize, CHANGELOG_ROWS);
        let max = model.update.dialog.max_scroll;
        assert!(max > 0);
        key(&mut model, KeyCode::Char('j'));
        key(&mut model, KeyCode::Down);
        assert_eq!(model.update.dialog.scroll, 2);
        key(&mut model, KeyCode::Up);
        assert_eq!(model.update.dialog.scroll, 1);
        send(
            &mut model,
            press_with(KeyCode::Char('d'), KeyModifiers::CONTROL),
        );
        assert_eq!(model.update.dialog.scroll, 1 + page / 2);
        key(&mut model, KeyCode::Char('G'));
        assert_eq!(model.update.dialog.scroll, max);
        let out = shot(&mut model);
        insta::assert_snapshot!("scrolled_120x40", out);
        assert!(!out.contains("1.9.0  "));
        assert!(out.contains("1.2.0  "));
        key(&mut model, KeyCode::Char('g'));
        assert_eq!(model.update.dialog.scroll, 0);
        key(&mut model, KeyCode::PageDown);
        assert_eq!(model.update.dialog.scroll, page.min(max));
        key(&mut model, KeyCode::Home);
        assert_eq!(model.update.dialog.scroll, 0);

        let log = model.update.dialog.changelog;
        let wheel = |kind, column, row| {
            Event::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            })
        };
        send(
            &mut model,
            wheel(MouseEventKind::ScrollDown, log.x + 1, log.y),
        );
        assert_eq!(model.update.dialog.scroll, 3);
        // Over something else the wheel does nothing.
        send(&mut model, wheel(MouseEventKind::ScrollDown, 0, 0));
        assert_eq!(model.update.dialog.scroll, 3);
        send(
            &mut model,
            wheel(MouseEventKind::ScrollUp, log.x + 1, log.y),
        );
        assert_eq!(model.update.dialog.scroll, 0);
        // A move or a release is nothing either.
        send(
            &mut model,
            wheel(MouseEventKind::Up(MouseButton::Left), 0, 0),
        );
        assert_eq!(model.ui.dialog, Some(Dialog::Update));
    }

    #[test]
    fn the_status_bar_notice_opens_it_and_ctrl_q_still_quits() {
        let mut model = test::model(120, 40);
        let out = shot(&mut model);
        assert!(!out.contains("Update to"));
        let _ = model
            .update
            .take_check(check(UpdateMode::Newer), "u".into());
        let out = shot(&mut model);
        assert!(out.contains("● Update to 1.2.0"));
        let notice = model
            .frame
            .hit
            .rect(Target::Status(crate::model::StatusStop::Update))
            .unwrap();
        send(&mut model, click_at(notice.x + 3, notice.y));
        assert_eq!(model.ui.dialog, Some(Dialog::Update));
        let _ = shot(&mut model);
        send(
            &mut model,
            press_with(KeyCode::Char('q'), KeyModifiers::CONTROL),
        );
        assert!(model.quit);
    }

    #[test]
    fn the_automatic_check_fires_three_seconds_after_loading_and_then_every_six_hours() {
        let mut model = test::model(80, 24);
        let ticks = |model: &mut Model, n: u64| {
            let mut asked = 0;
            for _ in 0..n {
                model.update(Msg::Tick);
                asked += model
                    .take_requests()
                    .iter()
                    .filter(|r| {
                        matches!(
                            r,
                            HostRequest::UpdateCheck {
                                automatic: true,
                                ..
                            }
                        )
                    })
                    .count();
            }
            asked
        };
        // Nothing before the preferences are loaded.
        assert_eq!(ticks(&mut model, 100), 0);
        model.update(Msg::Host(HostResult::UpdateLoaded {
            prefs: Ok(proxyboy_host::update::UpdatePrefs {
                endpoint: "https://updates.example.com".into(),
                auto_check: true,
            }),
            current_version: "1.1.0".into(),
        }));
        // 3 s at 100 ms a tick: not on the 29th tick, on the 30th.
        assert_eq!(ticks(&mut model, 29), 0);
        assert_eq!(ticks(&mut model, 1), 1);
        // Then six hours from the start, not before.
        let six_hours = 6 * 60 * 60 * 10;
        assert_eq!(ticks(&mut model, six_hours - 30 - 1), 0);
        assert_eq!(ticks(&mut model, 1), 1);
        assert_eq!(ticks(&mut model, six_hours - 1), 0);
        assert_eq!(ticks(&mut model, 1), 1);
    }

    #[test]
    fn prose_wraps_by_words_in_its_styles() {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        let lines = wrap_spans(
            &[("Saved to ", Style::new()), ("/a/very/long/path", bold)],
            10,
        );
        let text: Vec<String> = lines.iter().map(ToString::to_string).collect();
        assert_eq!(text, ["Saved to", "/a/very/lo", "ng/path"]);
        assert_eq!(lines[1].spans[0].style, bold);
    }

    #[test]
    fn a_bare_date_is_the_calendar_day_it_names() {
        assert_eq!(
            format_date(Some("2026-11-23")).as_deref(),
            Some("November 23, 2026")
        );
        assert_eq!(
            format_date(Some(" 2026-01-02 ")).as_deref(),
            Some("January 2, 2026")
        );
    }

    fn local_day(utc: &str) -> String {
        DateTime::parse_from_rfc3339(utc)
            .unwrap()
            .with_timezone(&Local)
            .format("%B %-d, %Y")
            .to_string()
    }

    #[test]
    fn the_other_forms_new_date_reads_are_read_too() {
        assert_eq!(
            format_date(Some("2026-11-23T12:28:52Z")),
            Some(local_day("2026-11-23T12:28:52Z"))
        );
        let noon = Some(local_day("2026-11-23T12:28:00Z"));
        assert_eq!(format_date(Some("2026-11-23T12:28Z")), noon);
        assert_eq!(format_date(Some("2026-11-23T12:28+00:00")), noon);
        assert_eq!(format_date(Some("2026-11-23 12:28Z")), noon);
        assert_eq!(
            format_date(Some("Mon, 23 Nov 2026 12:28:52 GMT")),
            Some(local_day("2026-11-23T12:28:52Z"))
        );
        assert_eq!(
            format_date(Some("2026-11")),
            Some(local_day("2026-11-01T00:00:00Z"))
        );
        assert_eq!(
            format_date(Some("2026")),
            Some(local_day("2026-01-01T00:00:00Z"))
        );
        assert_eq!(
            format_date(Some("2026-11-23T12:28")),
            Some("November 23, 2026".to_string())
        );
        assert_eq!(format_date(None), None);
        assert_eq!(format_date(Some("")), None);
        assert_eq!(format_date(Some("soon")), None);
    }
}
