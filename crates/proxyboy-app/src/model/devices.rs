//! `Devices`: ported from `src/store/devices.ts`. Devices pair on their own, when they
//! scan the code, so the list also changes without the window doing anything: the
//! devices watch of the bridge feeds those changes in through `set_list`.

use gpui::Context;
use proxyboy_core::DeviceList;

use crate::bridge;

#[derive(Default)]
pub struct Devices {
    /// The pairing token and the paired devices. None until loaded from the host.
    pub list: Option<DeviceList>,
}

// The views of later packages call what main does not.
#[allow(dead_code)]
impl Devices {
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let list = bridge::host(cx).get_devices();
        self.set_list(list, cx);
    }

    /// Takes a device off the list; its next request to a paired-only port is refused.
    pub fn remove(&mut self, ip: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let list = bridge::host(cx).remove_device(ip)?;
        self.set_list(list, cx);
        Ok(())
    }

    /// Makes a new pairing code. Codes shown before stop working; paired devices stay.
    pub fn reset_token(&mut self, cx: &mut Context<Self>) {
        let list = bridge::host(cx).reset_pairing_token();
        self.set_list(list, cx);
    }

    pub fn set_list(&mut self, list: DeviceList, cx: &mut Context<Self>) {
        self.list = Some(list);
        cx.notify();
    }
}
