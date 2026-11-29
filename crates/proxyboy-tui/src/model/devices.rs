//! `Devices`: ported from `crates/proxyboy-app/src/model/devices.rs` (devices.ts).
//! Devices pair on their own, when they scan the code, so the list also changes without
//! the terminal doing anything: the devices watch of the host feeds those changes in as
//! `HostResult::Devices`, like the answers to `load`, `remove` and `reset_token`, which
//! are `host.rs` calls here (WP2).

use proxyboy_core::DeviceList;

#[derive(Default)]
pub struct Devices {
    /// The pairing token and the paired devices. None until loaded from the host.
    pub list: Option<DeviceList>,
}

impl Devices {
    #[must_use]
    pub fn set_list(&mut self, list: DeviceList) -> bool {
        self.list = Some(list);
        true
    }
}
