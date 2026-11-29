//! `src/features/connect/useDevices.ts`: the adb devices and booted simulators, and what
//! was done to them. Neither adb nor simctl can say whether a certificate was pushed or
//! installed, so that is remembered here, for as long as the app runs.

use std::collections::{HashMap, HashSet};

use gpui::{App, Global};

/// A list from the host: None while it is asked for, with the reason when asking failed
/// (adb or Xcode missing).
#[derive(Clone, Debug)]
pub struct Listed<T> {
    pub list: Option<Vec<T>>,
    pub error: Option<String>,
    pub busy: bool,
}

impl<T> Listed<T> {
    /// What the screen starts with: asking.
    pub fn asking() -> Self {
        Self {
            list: None,
            error: None,
            busy: true,
        }
    }

    pub fn answered(answer: Result<Vec<T>, String>) -> Self {
        match answer {
            Ok(list) => Self {
                list: Some(list),
                error: None,
                busy: false,
            },
            Err(error) => Self {
                list: None,
                error: Some(error),
                busy: false,
            },
        }
    }
}

/// `useDone`: certificates pushed to Android (serial → path on the device) and installed
/// on simulators (udid). Kept across visits to the screen.
#[derive(Default)]
pub struct Done {
    pub pushed: HashMap<String, String>,
    pub installed: HashSet<String>,
}

impl Global for Done {}

pub fn done(cx: &App) -> Option<&Done> {
    cx.try_global::<Done>()
}

pub fn pushed(cx: &App, serial: &str) -> Option<String> {
    done(cx).and_then(|done| done.pushed.get(serial).cloned())
}

pub fn installed(cx: &App, udid: &str) -> bool {
    done(cx).is_some_and(|done| done.installed.contains(udid))
}

pub fn remember_pushed(cx: &mut App, serial: String, path: String) {
    cx.default_global::<Done>().pushed.insert(serial, path);
}

pub fn remember_installed(cx: &mut App, udid: String) {
    cx.default_global::<Done>().installed.insert(udid);
}
