//! `UpdateModel`: ported from `crates/proxyboy-app/src/model/update.rs` (update.ts, with
//! `checkForUpdate` of commands.ts and the start of the update checks in App.tsx).
//!
//! The app's model was a gpui global with timers and tasks. Here every host call it
//! started is a `HostRequest` pushed for the loop to send, every answer comes back as a
//! `HostResult` the `Model` hands to the methods below, and the timers of
//! `startAutomaticUpdateChecks` are ticks.

use proxyboy_host::update::{UpdateCheck, UpdatePrefs};

use ratatui::layout::Rect;

use super::ui::{Dialog, Ui};
use super::TICK_MS;
use crate::msg::HostRequest;
use crate::widgets::dialog::Dialog as DialogWidget;

/// The download of the release in `check`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DownloadState {
    #[default]
    Idle,
    Downloading,
    /// Where the zip was saved.
    Done(String),
    Failed(String),
}

#[derive(Default)]
pub struct UpdateModel {
    /// None until loaded from the host.
    pub prefs: Option<UpdatePrefs>,
    /// Version of the running command; empty until loaded.
    pub current_version: String,
    /// Answer of the latest check that succeeded, and the address it came from.
    pub check: Option<UpdateCheck>,
    pub checked_endpoint: String,
    /// Kept here so it survives closing the dialog.
    pub download: DownloadState,
    /// The update dialog's own state while it is open (`screens/update_dialog.rs`).
    pub dialog: UpdateDialogState,
    /// `started` of `startAutomaticUpdateChecks`: the tick the checks began at, and the
    /// tick of the next one.
    started: Option<u64>,
    next_check: Option<u64>,
    /// The `update` command ran before the preferences were loaded (`checkForUpdate`
    /// loads them first): it goes on once they are.
    check_after_load: bool,
}

/// What a button of the update dialog's footer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateButton {
    Close,
    Download,
    /// "Downloading…", disabled.
    Downloading,
    /// "Try again" after a failed download.
    Retry,
    /// "Show in Finder": the saved zip.
    Reveal(String),
}

/// What the update dialog keeps between draws: where the change log is scrolled to,
/// which footer button has the focus (none when the dialog opens: the app focuses the
/// dialog itself), and the dialog as last drawn, for the mouse.
#[derive(Clone, Debug, Default)]
pub struct UpdateDialogState {
    pub scroll: u16,
    /// The last row the change log can scroll to, and the rows it shows.
    pub max_scroll: u16,
    pub page: u16,
    pub focus: Option<usize>,
    /// The change log's rectangle, for the wheel.
    pub changelog: Rect,
    pub drawn: Option<(DialogWidget, Vec<UpdateButton>)>,
}

/// The first automatic check, 3 s after the preferences loaded.
const FIRST_CHECK_DELAY: u64 = 3 * 1000 / TICK_MS;
/// Then every six hours.
const CHECK_INTERVAL: u64 = 6 * 60 * 60 * 1000 / TICK_MS;

impl UpdateModel {
    /// The answer to `load`: the preferences and the running version.
    #[must_use]
    pub fn loaded(&mut self, prefs: UpdatePrefs, current_version: String) -> bool {
        self.prefs = Some(prefs);
        self.current_version = current_version;
        true
    }

    /// The answer to `save_prefs`. `before` is what was saved before the save was sent,
    /// not what another save set since (update.ts).
    #[must_use]
    pub fn prefs_saved(
        &mut self,
        before: Option<&UpdatePrefs>,
        saved: UpdatePrefs,
        requests: &mut Vec<HostRequest>,
    ) -> bool {
        // An answer from another server says nothing about the one now configured.
        if self.check.is_some()
            && self.checked_endpoint != saved.endpoint
            && self.download != DownloadState::Downloading
        {
            self.check = None;
            self.checked_endpoint.clear();
            self.download = DownloadState::Idle;
        }
        let changed = before.map(|before| &before.endpoint) != Some(&saved.endpoint)
            || (saved.auto_check && !before.is_some_and(|before| before.auto_check));
        self.prefs = Some(saved);
        if changed && self.check.is_none() {
            self.automatic_check(requests);
        }
        true
    }

    /// What `endpoint` answered when asked for the latest release.
    #[must_use]
    pub fn take_check(&mut self, check: UpdateCheck, endpoint: String) -> bool {
        let same_release = self.check.as_ref().is_some_and(|previous| {
            previous.latest_version == check.latest_version
                && previous.download.as_ref().map(|download| &download.url)
                    == check.download.as_ref().map(|download| &download.url)
        });
        // A different release: what was downloaded, or failed, before no longer applies.
        if !same_release && self.download != DownloadState::Downloading {
            self.download = DownloadState::Idle;
        }
        self.check = Some(check);
        self.checked_endpoint = endpoint;
        true
    }

    /// Asks the host for the zip of the release in `check`.
    #[must_use]
    pub fn start_download(&mut self, requests: &mut Vec<HostRequest>) -> bool {
        let Some(download) = self.check.as_ref().and_then(|check| check.download.clone()) else {
            return false;
        };
        if self.download == DownloadState::Downloading {
            return false;
        }
        self.download = DownloadState::Downloading;
        requests.push(HostRequest::DownloadUpdate(download));
        true
    }

    #[must_use]
    pub fn downloaded(&mut self, result: Result<String, String>) -> bool {
        self.download = match result {
            Ok(path) => DownloadState::Done(path),
            Err(error) => DownloadState::Failed(error),
        };
        true
    }

    /// A check nobody asked for: it runs only with an address set and the option on, and
    /// a failure goes to the log, never to the screen. The server may simply be out of
    /// reach (VPN off, laptop away from the office).
    fn automatic_check(&self, requests: &mut Vec<HostRequest>) {
        let Some(endpoint) = self
            .prefs
            .as_ref()
            .filter(|prefs| prefs.auto_check && !prefs.endpoint.is_empty())
            .map(|prefs| prefs.endpoint.clone())
        else {
            return;
        };
        requests.push(HostRequest::UpdateCheck {
            endpoint,
            automatic: true,
        });
    }

    /// Checks shortly after startup and then every six hours while the command runs.
    pub fn start_automatic_checks(&mut self, now: u64) {
        if self.started.is_some() {
            return;
        }
        self.started = Some(now);
        self.next_check = Some(now + FIRST_CHECK_DELAY);
    }

    /// The timers of `startAutomaticUpdateChecks`, on the tick.
    pub fn tick(&mut self, now: u64, requests: &mut Vec<HostRequest>) {
        let (Some(started), Some(at)) = (self.started, self.next_check) else {
            return;
        };
        if at > now {
            return;
        }
        // `setTimeout` and `setInterval` set side by side: 3 s, then 6 h, 12 h … from
        // the start.
        self.next_check = Some(if at == started + FIRST_CHECK_DELAY {
            started + CHECK_INTERVAL
        } else {
            at + CHECK_INTERVAL
        });
        self.automatic_check(requests);
    }

    /// `checkForUpdate` of commands.ts: the `update` command. It checks the saved address
    /// and says what it found in a toast, or opens the dialog (`manual_check_answered`).
    #[must_use]
    pub fn check_for_update(
        &mut self,
        ui: &mut Ui,
        now: u64,
        requests: &mut Vec<HostRequest>,
    ) -> bool {
        let Some(prefs) = &self.prefs else {
            self.check_after_load = true;
            requests.push(HostRequest::LoadUpdatePrefs);
            return false;
        };
        let endpoint = prefs.endpoint.clone();
        if endpoint.is_empty() {
            return ui.show_toast(
                "No update address is set. Type \"settings\" and see Updates and look.",
                now,
            );
        }
        requests.push(HostRequest::UpdateCheck {
            endpoint,
            automatic: false,
        });
        ui.show_toast("Checking for an update…", now)
    }

    /// The preferences arrived (or did not) while the `update` command waited for them.
    #[must_use]
    pub fn after_load(
        &mut self,
        loaded: Result<(), String>,
        ui: &mut Ui,
        now: u64,
        requests: &mut Vec<HostRequest>,
    ) -> bool {
        if !std::mem::take(&mut self.check_after_load) {
            return false;
        }
        match loaded {
            Ok(()) => self.check_for_update(ui, now, requests),
            // runCommand: a failure is reported in a toast, never thrown.
            Err(error) => ui.show_toast(error, now),
        }
    }

    /// The answer to the check the `update` command asked for.
    #[must_use]
    pub fn manual_check_answered(
        &mut self,
        result: Result<UpdateCheck, String>,
        ui: &mut Ui,
        now: u64,
    ) -> bool {
        let check = match result {
            Ok(check) => check,
            Err(error) => return ui.show_toast(format!("Update check failed: {error}"), now),
        };
        if check.update_available {
            return ui.open_dialog(Some(Dialog::Update));
        }
        ui.show_toast(
            if check.latest_version.is_none() {
                format!(
                    "Proxyboy {} is up to date: the server has no release yet",
                    check.current_version
                )
            } else {
                format!("Proxyboy {} is up to date", check.current_version)
            },
            now,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use proxyboy_host::update::UpdateDownload;

    fn prefs(endpoint: &str, auto_check: bool) -> UpdatePrefs {
        UpdatePrefs {
            endpoint: endpoint.into(),
            auto_check,
        }
    }

    fn check(latest: Option<&str>, url: Option<&str>) -> UpdateCheck {
        UpdateCheck {
            current_version: "1.0.0".into(),
            latest_version: latest.map(String::from),
            update_available: latest.is_some(),
            published_at: None,
            changelog: vec![],
            arch: "arm64".into(),
            download: url.map(|url| UpdateDownload {
                url: url.into(),
                file_name: "Proxyboy.zip".into(),
                size: None,
                sha256: None,
            }),
        }
    }

    #[test]
    fn automatic_checks_run_after_three_seconds_and_then_every_six_hours() {
        let mut update = UpdateModel::default();
        let mut requests = Vec::new();
        assert!(update.loaded(prefs("https://u.test", true), "1.0.0".into()));
        update.start_automatic_checks(10);
        update.start_automatic_checks(50);
        for now in 10..40 {
            update.tick(now, &mut requests);
        }
        assert!(requests.is_empty());
        update.tick(40, &mut requests);
        assert!(matches!(
            requests.as_slice(),
            [HostRequest::UpdateCheck { endpoint, automatic: true }] if endpoint == "https://u.test"
        ));
        update.tick(10 + CHECK_INTERVAL - 1, &mut requests);
        assert_eq!(requests.len(), 1);
        update.tick(10 + CHECK_INTERVAL, &mut requests);
        assert_eq!(requests.len(), 2);
        update.tick(10 + 2 * CHECK_INTERVAL, &mut requests);
        assert_eq!(requests.len(), 3);

        // Off, or no address: the tick asks for nothing.
        let mut quiet = UpdateModel::default();
        assert!(quiet.loaded(prefs("https://u.test", false), "1.0.0".into()));
        quiet.start_automatic_checks(0);
        quiet.tick(FIRST_CHECK_DELAY, &mut requests);
        assert_eq!(requests.len(), 3);
    }

    #[test]
    fn a_saved_address_drops_the_old_answer_and_checks_the_new_one() {
        let mut update = UpdateModel::default();
        let mut requests = Vec::new();
        assert!(update.loaded(prefs("https://a.test", true), "1.0.0".into()));
        assert!(update.take_check(
            check(Some("1.1.0"), Some("https://a.test/z")),
            "https://a.test".into()
        ));
        let before = update.prefs.clone();
        assert!(update.prefs_saved(
            before.as_ref(),
            prefs("https://b.test", true),
            &mut requests
        ));
        assert!(update.check.is_none() && update.checked_endpoint.is_empty());
        assert!(matches!(
            requests.as_slice(),
            [HostRequest::UpdateCheck { endpoint, automatic: true }] if endpoint == "https://b.test"
        ));
        // The same address saved again asks for nothing while an answer is kept.
        assert!(update.take_check(check(None, None), "https://b.test".into()));
        let before = update.prefs.clone();
        assert!(update.prefs_saved(
            before.as_ref(),
            prefs("https://b.test", true),
            &mut requests
        ));
        assert_eq!(requests.len(), 1);
    }

    #[test]
    fn a_different_release_forgets_the_download() {
        let mut update = UpdateModel::default();
        let mut requests = Vec::new();
        assert!(!update.start_download(&mut requests));
        assert!(update.take_check(
            check(Some("1.1.0"), Some("https://a.test/1.zip")),
            "a".into()
        ));
        assert!(update.start_download(&mut requests));
        assert!(!update.start_download(&mut requests));
        assert_eq!(requests.len(), 1);
        assert_eq!(update.download, DownloadState::Downloading);
        assert!(update.downloaded(Ok("/tmp/1.zip".into())));
        assert!(update.take_check(
            check(Some("1.1.0"), Some("https://a.test/1.zip")),
            "a".into()
        ));
        assert_eq!(update.download, DownloadState::Done("/tmp/1.zip".into()));
        assert!(update.take_check(
            check(Some("1.2.0"), Some("https://a.test/2.zip")),
            "a".into()
        ));
        assert_eq!(update.download, DownloadState::Idle);
    }

    #[test]
    fn the_update_command_says_what_it_found() {
        let mut ui = Ui::new(&Prefs::unavailable());
        let mut update = UpdateModel::default();
        let mut requests = Vec::new();
        // Before the preferences are loaded the command waits for them.
        assert!(!update.check_for_update(&mut ui, 0, &mut requests));
        assert!(matches!(
            requests.as_slice(),
            [HostRequest::LoadUpdatePrefs]
        ));
        assert!(update.loaded(prefs("", true), "1.0.0".into()));
        assert!(update.after_load(Ok(()), &mut ui, 1, &mut requests));
        assert_eq!(
            ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("No update address is set. Type \"settings\" and see Updates and look.")
        );
        assert!(!update.after_load(Ok(()), &mut ui, 1, &mut requests));

        assert!(update.loaded(prefs("https://u.test", true), "1.0.0".into()));
        assert!(update.check_for_update(&mut ui, 2, &mut requests));
        assert_eq!(
            ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Checking for an update…")
        );
        assert!(matches!(
            requests.last(),
            Some(HostRequest::UpdateCheck {
                automatic: false,
                ..
            })
        ));
        assert!(update.manual_check_answered(Ok(check(None, None)), &mut ui, 3));
        assert_eq!(
            ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Proxyboy 1.0.0 is up to date: the server has no release yet")
        );
        assert!(update.manual_check_answered(Err("no route".into()), &mut ui, 4));
        assert_eq!(
            ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Update check failed: no route")
        );
        assert!(update.manual_check_answered(Ok(check(Some("1.1.0"), None)), &mut ui, 5));
        assert_eq!(ui.dialog, Some(Dialog::Update));
    }
}
