//! Turning Proxyboy into the Windows system HTTP/HTTPS proxy, and undoing it.
//!
//! Windows keeps the setting per user in the registry ("Internet Settings"), so no
//! administrator prompt is involved. As on macOS, the settings in place before enabling
//! are written to a backup file whose existence is the "enabled" flag, so a crash leaves
//! enough behind to restore the user's own settings on the next launch.
//!
//! This file uses only `std`, `serde` and `windows-sys`, so it can be type-checked on its own.

use serde::{Deserialize, Serialize};
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::Networking::WinInet::{
    InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, REG_SZ,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const ENABLE: &str = "ProxyEnable";
const SERVER: &str = "ProxyServer";

/// What the user had before Proxyboy took over.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Backup {
    enabled: bool,
    /// `None` when no proxy server was ever set.
    server: Option<String>,
}

pub fn is_enabled(backup_file: &Path) -> bool {
    backup_file.exists()
}

/// Routes the user's HTTP and HTTPS traffic through `127.0.0.1:port`.
pub fn enable(backup_file: &Path, port: u16) -> Result<(), String> {
    // Keep the first backup: enabling twice (say, after a port change) must not
    // overwrite the user's settings with ours.
    if !backup_file.exists() {
        let backup = Backup {
            enabled: read_dword(ENABLE).unwrap_or(0) != 0,
            server: read_string(SERVER),
        };
        let json = serde_json::to_vec_pretty(&backup).map_err(|e| e.to_string())?;
        std::fs::write(backup_file, json)
            .map_err(|e| format!("Cannot save the current proxy settings: {e}"))?;
    }
    let result = write_string(SERVER, &proxy_server(port)).and_then(|_| write_dword(ENABLE, 1));
    if result.is_err() {
        let _ = disable(backup_file);
    }
    settings_changed();
    result
}

/// Puts back the settings saved by [`enable`]. Does nothing when not enabled.
pub fn disable(backup_file: &Path) -> Result<(), String> {
    let Ok(json) = std::fs::read(backup_file) else {
        return Ok(());
    };
    // An unreadable backup still means the proxy is ours: switch it off.
    let backup: Backup = serde_json::from_slice(&json).unwrap_or_default();
    let server = match &backup.server {
        Some(server) => write_string(SERVER, server),
        None => delete_value(SERVER),
    };
    let result = server.and_then(|_| write_dword(ENABLE, backup.enabled as u32));
    settings_changed();
    if result.is_ok() {
        let _ = std::fs::remove_file(backup_file);
    }
    result
}

/// The `ProxyServer` value for HTTP and HTTPS only, leaving other protocols direct.
fn proxy_server(port: u16) -> String {
    format!("http=127.0.0.1:{port};https=127.0.0.1:{port}")
}

/// Tells running programs to read the settings again; without it they keep the old
/// proxy until they restart.
fn settings_changed() {
    // SAFETY: both options take no buffer.
    unsafe {
        InternetSetOptionW(
            std::ptr::null(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null(),
            0,
        );
        InternetSetOptionW(
            std::ptr::null(),
            INTERNET_OPTION_REFRESH,
            std::ptr::null(),
            0,
        );
    }
}

// ---------------------------------------------------------------- registry

/// A string as NUL-terminated UTF-16.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn failed(what: &str, code: u32) -> String {
    format!(
        "Could not {what} the Windows proxy settings: {}",
        std::io::Error::from_raw_os_error(code as i32)
    )
}

fn read_dword(name: &str) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `value` is writable for `size` bytes; the strings are NUL-terminated.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    (result == ERROR_SUCCESS).then_some(value)
}

fn read_string(name: &str) -> Option<String> {
    let (key, name) = (wide(KEY), wide(name));
    let mut size: u32 = 0;
    // SAFETY: a null buffer asks for the size in bytes, NUL included.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: `buffer` is writable for `size` bytes.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let len = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn write_dword(name: &str, value: u32) -> Result<(), String> {
    // SAFETY: the data is four readable bytes; the strings are NUL-terminated.
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            REG_DWORD,
            (&value as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(failed("change", result))
    }
}

fn write_string(name: &str, value: &str) -> Result<(), String> {
    let data = wide(value);
    // SAFETY: the data is `data.len() * 2` readable bytes, NUL included.
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(failed("change", result))
    }
}

fn delete_value(name: &str) -> Result<(), String> {
    // SAFETY: the strings are NUL-terminated.
    let result =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(KEY).as_ptr(), wide(name).as_ptr()) };
    if result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(failed("restore", result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https_go_through_the_proxy() {
        assert_eq!(
            proxy_server(9090),
            "http=127.0.0.1:9090;https=127.0.0.1:9090"
        );
    }

    #[test]
    fn disable_without_a_backup_is_a_no_op() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("system-proxy.json");
        assert!(!is_enabled(&backup));
        assert_eq!(disable(&backup), Ok(()));
    }
}
