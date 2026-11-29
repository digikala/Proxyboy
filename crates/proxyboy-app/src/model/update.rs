//! `UpdateModel`: ported from `src/store/update.ts`, with `checkForUpdate` of
//! `src/features/commands.ts` (the `update` command and Help ▸ Check for Updates…) and the
//! start of the update checks in `src/App.tsx`.
//!
//! The model is a gpui global as well as an entity: the status bar's "Update to x.y.z"
//! button is drawn under every view, from a builder every screen calls, and React read
//! the store from anywhere. Reading the entity while rendering subscribes the window to
//! it, so nothing has to observe it.

use std::time::Duration;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, Global, Task};
use proxyboy_host::update::{UpdateCheck, UpdatePrefs};

use crate::bridge::{self, Host};
use crate::model::ui::{Dialog, Ui};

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
    /// Version of the running app; empty until loaded.
    pub current_version: String,
    /// Answer of the latest check that succeeded, and the address it came from.
    pub check: Option<UpdateCheck>,
    pub checked_endpoint: String,
    /// Kept here so it survives closing the dialog.
    pub download: DownloadState,
    /// `started` and the timers of `startAutomaticUpdateChecks`.
    checks: Option<Task<()>>,
}

struct GlobalUpdate(Entity<UpdateModel>);

impl Global for GlobalUpdate {}

const FIRST_CHECK_DELAY: Duration = Duration::from_secs(3);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

// The settings screen (WP20) saves the preferences.
#[allow(dead_code)]
impl UpdateModel {
    /// Creates the model and makes it the one `global` finds.
    pub fn init(cx: &mut App) -> Entity<Self> {
        let update = cx.new(|_| Self::default());
        cx.set_global(GlobalUpdate(update.clone()));
        update
    }

    /// The app's model; None only where `init` did not run (the widget gallery, tests).
    pub fn global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalUpdate>()
            .map(|global| global.0.clone())
    }

    pub fn load(&mut self, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        let host = bridge::host(cx);
        let host_core = host.core.clone();
        let mock = host.mock.clone();
        let current_version = host.get_app_version();
        // The file is read on tokio, like every other call to the host (the mock's
        // prefs, under --mock, are `Host::get_update_prefs`).
        let prefs = bridge::run(async move {
            match mock {
                Some(mock) => mock.get_update_prefs(),
                None => host_core.update_prefs(),
            }
        });
        cx.spawn(async move |this, cx| {
            let prefs = prefs.await?;
            this.update(cx, |update, cx| {
                update.prefs = Some(prefs);
                update.current_version = current_version.to_string();
                cx.notify();
            })
            .map_err(|_| "the update settings are gone".to_string())
        })
    }

    /// Fails with the host's message when the address is not usable.
    pub fn save_prefs(
        &mut self,
        prefs: UpdatePrefs,
        cx: &mut Context<Self>,
    ) -> Task<Result<UpdatePrefs, String>> {
        // As update.ts: what was saved before this call, not what another save set since.
        let before = self.prefs.clone();
        let host = bridge::host(cx);
        let core = host.core.clone();
        let mock = host.mock.clone();
        let saved = bridge::run(async move {
            match mock {
                Some(mock) => mock.save_update_prefs(prefs),
                None => core.save_update_prefs(prefs),
            }
        });
        cx.spawn(async move |this, cx| {
            let saved = saved.await??;
            let _ = this.update(cx, |update, cx| {
                update.prefs = Some(saved.clone());
                // An answer from another server says nothing about the one now configured.
                if update.check.is_some()
                    && update.checked_endpoint != saved.endpoint
                    && update.download != DownloadState::Downloading
                {
                    update.check = None;
                    update.checked_endpoint.clear();
                    update.download = DownloadState::Idle;
                }
                let changed = before.as_ref().map(|before| &before.endpoint)
                    != Some(&saved.endpoint)
                    || (saved.auto_check && !before.is_some_and(|before| before.auto_check));
                if changed && update.check.is_none() {
                    update.automatic_check(cx);
                }
                cx.notify();
            });
            Ok(saved)
        })
    }

    /// Asks `endpoint` for the latest release. Fails with a readable message.
    pub fn check_now(
        &mut self,
        endpoint: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<UpdateCheck, String>> {
        let answer = bridge::host(cx).check_for_update(endpoint.clone());
        cx.spawn(async move |this, cx| {
            let check = answer.await?;
            let _ = this.update(cx, |update, cx| {
                update.take_check(check.clone(), endpoint, cx)
            });
            Ok(check)
        })
    }

    fn take_check(&mut self, check: UpdateCheck, endpoint: String, cx: &mut Context<Self>) {
        let same_release = self.check.as_ref().is_some_and(|previous| {
            previous.latest_version == check.latest_version
                && previous.download.as_ref().map(|download| &download.url)
                    == check.download.as_ref().map(|download| &download.url)
        });
        // A different release: what was downloaded, or failed, before no longer applies.
        if !same_release && self.download != DownloadState::Downloading {
            self.download = DownloadState::Idle;
        }
        let newly_available = check.update_available
            && !self
                .check
                .as_ref()
                .is_some_and(|check| check.update_available);
        if newly_available {
            // The status bar's notice appears and its dot pings: `prefers-reduced-motion`
            // as it is now. gpui_base reads the setting once at start and does not follow
            // it on macOS.
            gpui_base::apply_system_reduce_motion(cx);
        }
        self.check = Some(check);
        self.checked_endpoint = endpoint;
        cx.notify();
    }

    pub fn start_download(&mut self, cx: &mut Context<Self>) {
        let Some(download) = self.check.as_ref().and_then(|check| check.download.clone()) else {
            return;
        };
        if self.download == DownloadState::Downloading {
            return;
        }
        self.download = DownloadState::Downloading;
        cx.notify();
        let saved = bridge::host(cx).download_update(download);
        cx.spawn(async move |this, cx| {
            let state = match saved.await {
                Ok(path) => DownloadState::Done(path),
                Err(error) => DownloadState::Failed(error),
            };
            let _ = this.update(cx, |update, cx| {
                update.download = state;
                cx.notify();
            });
        })
        .detach();
    }

    /// A check nobody asked for: it runs only with an address set and the option on, and
    /// a failure goes to the log, never to the screen. The server may simply be out of
    /// reach (VPN off, laptop away from the office).
    fn automatic_check(&mut self, cx: &mut Context<Self>) {
        let Some(endpoint) = self
            .prefs
            .as_ref()
            .filter(|prefs| prefs.auto_check && !prefs.endpoint.is_empty())
            .map(|prefs| prefs.endpoint.clone())
        else {
            return;
        };
        let check = self.check_now(endpoint, cx);
        cx.spawn(async move |_, _| match check.await {
            Ok(check) if check.update_available => Host::log(
                "info",
                &format!(
                    "Update check: {} is available (running {})",
                    check.latest_version.as_deref().unwrap_or("null"),
                    check.current_version
                ),
            ),
            Ok(check) => Host::log(
                "info",
                &format!("Update check: {} is up to date", check.current_version),
            ),
            Err(error) => Host::log("error", &format!("Update check failed: {error}")),
        })
        .detach();
    }

    /// Checks shortly after startup and then every six hours while the app runs.
    fn start_automatic_checks(&mut self, cx: &mut Context<Self>) {
        if self.checks.is_some() {
            return;
        }
        self.checks = Some(cx.spawn(async move |this, cx| {
            // `setTimeout` and `setInterval` set side by side: 3 s, then 6 h, 12 h … from now.
            let timer = |after: Duration, cx: &mut AsyncApp| cx.background_executor().timer(after);
            timer(FIRST_CHECK_DELAY, cx).await;
            if this
                .update(cx, |update, cx| update.automatic_check(cx))
                .is_err()
            {
                return;
            }
            timer(CHECK_INTERVAL - FIRST_CHECK_DELAY, cx).await;
            while this
                .update(cx, |update, cx| update.automatic_check(cx))
                .is_ok()
            {
                timer(CHECK_INTERVAL, cx).await;
            }
        }));
    }
}

/// App.tsx: once the window is connected, load the update settings and start the
/// automatic checks. Updates are a side matter: trouble here is logged and never shown.
pub fn start(cx: &mut App) {
    let Some(update) = UpdateModel::global(cx) else {
        return;
    };
    let loaded = update.update(cx, |update, cx| update.load(cx));
    cx.spawn(async move |cx| match loaded.await {
        Ok(()) => update.update(cx, |update, cx| update.start_automatic_checks(cx)),
        Err(error) => Host::log(
            "error",
            &format!("Could not load the update settings: {error}"),
        ),
    })
    .detach();
}

/// `checkForUpdate` of commands.ts: the `update` command and Help ▸ Check for Updates….
/// It checks the saved address and says what it found in a toast, or opens the dialog.
pub fn check_for_update(ui: Entity<Ui>, cx: &mut App) {
    let Some(update) = UpdateModel::global(cx) else {
        return;
    };
    cx.spawn(async move |cx| {
        let toast = |message: String, cx: &mut AsyncApp| {
            ui.update(cx, |ui, cx| ui.show_toast(message, cx));
        };
        if update.read_with(cx, |update, _| update.prefs.is_none()) {
            let loaded = update.update(cx, |update, cx| update.load(cx));
            // runCommand: a failure is reported in a toast, never thrown.
            if let Err(error) = loaded.await {
                return toast(error, cx);
            }
        }
        let endpoint = update.read_with(cx, |update, _| {
            update
                .prefs
                .as_ref()
                .map(|prefs| prefs.endpoint.clone())
                .unwrap_or_default()
        });
        if endpoint.is_empty() {
            return toast(
                "No update address is set. Type \"settings\" and see Updates and look.".into(),
                cx,
            );
        }
        toast("Checking for an update…".into(), cx);
        let check = match update
            .update(cx, |update, cx| update.check_now(endpoint, cx))
            .await
        {
            Ok(check) => check,
            Err(error) => return toast(format!("Update check failed: {error}"), cx),
        };
        if check.update_available {
            ui.update(cx, |ui, cx| ui.open_dialog(Some(Dialog::Update), cx));
            return;
        }
        toast(
            if check.latest_version.is_none() {
                format!(
                    "Proxyboy {} is up to date: the server has no release yet",
                    check.current_version
                )
            } else {
                format!("Proxyboy {} is up to date", check.current_version)
            },
            cx,
        );
    })
    .detach();
}
