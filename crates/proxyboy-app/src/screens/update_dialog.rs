//! `UpdateDialog` of `src/features/UpdateDialog.tsx`: what the latest check found, with
//! the change log and the download of the new version. App.tsx's `Dialogs` renders it
//! while `Ui.dialog` is `Dialog::Update` (the frame does, here).

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone as _, Utc};
use gpui::{div, prelude::*, px, App, Div, Entity, FontWeight, SharedString, Window};
use gpui_component::scroll::ScrollableElement as _;

use crate::assets;
use crate::bridge;
use crate::model::ui::{Dialog, Ui};
use crate::model::update::{DownloadState, UpdateModel};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::dialog::dialog;
use proxyboy_logic::format::format_bytes;
use proxyboy_logic::platform::{arch_label, home_relative, FILE_MANAGER, IS_WINDOWS, THIS_MACHINE};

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

#[derive(IntoElement)]
pub struct UpdateDialog {
    ui: Entity<Ui>,
    update: Entity<UpdateModel>,
}

/// App.tsx `Dialogs`: the update dialog while `Ui.dialog` says so.
pub fn dialogs(dialog: Option<Dialog>, ui: &Entity<Ui>, cx: &App) -> Option<UpdateDialog> {
    match dialog? {
        Dialog::Update => Some(UpdateDialog {
            ui: ui.clone(),
            update: UpdateModel::global(cx)?,
        }),
    }
}

/// Text runs of one line of prose, set side by side and wrapping as words would. A space
/// at the edge of a run is kept as a no-break space; gpui would drop it.
fn prose() -> Div {
    div().flex().flex_wrap().items_baseline()
}

fn run(text: impl Into<String>) -> Div {
    let text: String = text.into();
    let edge = |at: bool| if at { "\u{a0}" } else { "" };
    let text = format!(
        "{}{}{}",
        edge(text.starts_with(' ')),
        text.trim_matches(' '),
        edge(text.len() > 1 && text.ends_with(' '))
    );
    div().child(SharedString::from(text))
}

/// `font-mono text-[12px]`
fn mono(text: impl Into<String>) -> Div {
    run(text).font_family(assets::MONO).text_size(px(12.))
}

/// `rounded-[5px] border border-line p-3 text-[13px]`
fn notice(t: &Tokens) -> Div {
    div()
        .rounded(px(5.))
        .border_1()
        .border_color(t.line)
        .p(px(12.))
        .text_size(px(13.))
}

impl RenderOnce for UpdateDialog {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let close = {
            let ui = self.ui.clone();
            move |_: &mut Window, cx: &mut App| ui.update(cx, |ui, cx| ui.open_dialog(None, cx))
        };
        let model = self.update.read(cx);
        let check = model.check.clone().filter(|check| check.update_available);

        let Some(check) = check else {
            let version = model
                .check
                .as_ref()
                .map(|check| check.current_version.clone())
                .unwrap_or_else(|| model.current_version.clone());
            let on_close = close.clone();
            return dialog("update-dialog", "Software update")
                .width(420.)
                .on_close(close)
                .footer(
                    div().flex().w_full().justify_end().child(
                        button("update-close")
                            .on_click(move |_, window, cx| on_close(window, cx))
                            .child("Close"),
                    ),
                )
                .child(
                    prose()
                        .p(px(20.))
                        .text_size(px(13.))
                        .text_color(t.muted)
                        .child(run("Proxyboy "))
                        .child(mono(version).text_color(t.fg))
                        .child(run(" is the latest version.")),
                )
                .into_any_element();
        };

        let download = model.download.clone();
        let latest = check.latest_version.clone().unwrap_or_default();
        let published = format_date(check.published_at.as_deref());
        let file = check.download.clone();
        let reveal = {
            let ui = self.ui.clone();
            move |path: String, cx: &mut App| {
                let revealed = bridge::host(cx).reveal_downloaded_update(path);
                let ui = ui.clone();
                cx.spawn(async move |cx| {
                    if let Err(error) = revealed.await {
                        ui.update(cx, |ui, cx| ui.show_toast(error, cx));
                    }
                })
                .detach();
            }
        };
        let start_download = {
            let update = self.update.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                update.update(cx, |update, cx| update.start_download(cx))
            }
        };

        let footer = {
            let on_close = close.clone();
            div()
                .flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .child(
                    // `min-w-0 flex-1 text-[11px] text-faint`
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .when(
                            file.is_some()
                                && matches!(
                                    download,
                                    DownloadState::Idle | DownloadState::Downloading
                                ),
                            |this| this.child("The zip is saved to your Downloads folder."),
                        ),
                )
                .child(
                    button("update-close")
                        .on_click(move |_, window, cx| on_close(window, cx))
                        .child("Close"),
                )
                .map(|this| match &download {
                    DownloadState::Idle if file.is_some() => this.child(
                        button("update-download")
                            .on_click(start_download.clone())
                            .child("Download"),
                    ),
                    DownloadState::Idle => this,
                    DownloadState::Downloading => this.child(
                        button("update-downloading")
                            .disabled(true)
                            .child("Downloading…"),
                    ),
                    DownloadState::Failed(_) => this.child(
                        button("update-retry")
                            .on_click(start_download.clone())
                            .child("Try again"),
                    ),
                    DownloadState::Done(path) => {
                        let path = path.clone();
                        this.child(
                            button("update-reveal")
                                .variant(ButtonVariant::Signal)
                                .on_click(move |_, _, cx| reveal(path.clone(), cx))
                                .child(format!("Show in {FILE_MANAGER}")),
                        )
                    }
                })
        };

        let heading = div()
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Proxyboy {latest} is available")),
            )
            .child(
                prose()
                    .mt(px(4.))
                    .text_size(px(13.))
                    .text_color(t.muted)
                    .child(run("You have "))
                    .child(mono(check.current_version.clone()))
                    .child(run(" → "))
                    .child(mono(latest.clone()).text_color(t.fg))
                    .when_some(published, |this, published| {
                        this.child(run(format!(" · published {published}")))
                    }),
            );

        // `selectable flex max-h-[240px] flex-col gap-3 overflow-auto border-t border-line
        // pt-2.5 text-[13px] leading-[1.5] break-words`
        // The border stays put while the entries scroll, as on the CSS box.
        let changelog = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pt(px(10.))
            .text_size(px(13.))
            .line_height(gpui::relative(1.5))
            .when(check.changelog.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child("No change log."),
                )
            })
            .children(check.changelog.iter().map(|entry| {
                let released = format_date(entry.date.as_deref());
                div()
                    .child(
                        // `flex items-baseline gap-2`
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .child(mono(entry.version.clone()).text_color(t.fg))
                            .when_some(released, |this, released| {
                                this.child(
                                    div().text_size(px(11.)).text_color(t.faint).child(released),
                                )
                            }),
                    )
                    .when(!entry.changes.is_empty(), |this| {
                        // `mt-1 list-disc pl-5 marker:text-faint`
                        this.child(div().mt(px(4.)).flex().flex_col().children(
                            entry.changes.iter().map(|change| {
                                div()
                                    .flex()
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(20.))
                                            .pr(px(7.))
                                            .flex()
                                            .justify_end()
                                            .text_color(t.faint)
                                            .child("•"),
                                    )
                                    .child(div().flex_1().min_w_0().child(change.clone()))
                            }),
                        ))
                    })
            }));

        let file_part = match &file {
            Some(file) => div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .child(
                            mono(file.file_name.clone())
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis(),
                        )
                        .when_some(file.size, |this, size| {
                            this.child(
                                mono(format_bytes(Some(size)))
                                    .flex_none()
                                    .text_color(t.muted),
                            )
                        }),
                )
                .map(|this| match &download {
                    DownloadState::Done(path) => this.child(
                        notice(&t)
                            .child(
                                prose()
                                    .min_w_0()
                                    .child(run("Saved to ").text_color(t.signal_fg))
                                    // `break-all`: gpui breaks a word that does not
                                    // fit its line, given a width to fit.
                                    .child(mono(home_relative(path)).min_w_0().max_w_full()),
                            )
                            .child(div().mt(px(8.)).text_color(t.muted).child(if IS_WINDOWS {
                                "To install, quit Proxyboy, unzip the file and run the installer inside it."
                            } else {
                                "To install, quit Proxyboy, unzip the file and replace Proxyboy.app in Applications with the new one."
                            })),
                    ),
                    DownloadState::Failed(error) => {
                        this.child(notice(&t).text_color(t.err).child(error.clone()))
                    }
                    DownloadState::Idle | DownloadState::Downloading => this,
                }),
            None => notice(&t).text_color(t.muted).child(format!(
                "This release has no download for {THIS_MACHINE} ({}), so there is nothing to download here.",
                arch_label(&check.arch)
            )),
        };

        dialog("update-dialog", "Software update")
            .width(540.)
            .on_close(close)
            .footer(footer)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .p(px(20.))
                    .child(heading)
                    .child(
                        div().child(caption("What's new").mb(px(6.))).child(
                            div()
                                .border_t_1()
                                .border_color(t.line)
                                .child(changelog.max_h(px(239.)).overflow_y_scrollbar()),
                        ),
                    )
                    .child(file_part),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_moment_is_shown_on_the_local_calendar() {
        let expected = DateTime::parse_from_rfc3339("2026-11-23T12:28:52Z")
            .unwrap()
            .with_timezone(&Local)
            .format("%B %-d, %Y")
            .to_string();
        assert_eq!(format_date(Some("2026-11-23T12:28:52Z")), Some(expected));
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
    }

    #[test]
    fn no_date_or_one_that_does_not_parse_is_left_out() {
        assert_eq!(format_date(None), None);
        assert_eq!(format_date(Some("")), None);
        assert_eq!(format_date(Some("soon")), None);
    }
}
