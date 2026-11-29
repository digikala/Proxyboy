//! What the engine asks Windows directly: the network adapters and the process behind a
//! local connection. On macOS the same answers come from `getifaddrs` and `lsof`.
//!
//! This file uses only `std` and `windows-sys`, so it can be type-checked on its own.

use std::net::Ipv4Addr;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, NO_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetExtendedTcpTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    TCP_TABLE_OWNER_PID_CONNECTIONS,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Interface types of `IP_ADAPTER_ADDRESSES::IfType` (the IANA ifType numbers).
pub const IF_TYPE_ETHERNET: u32 = 6;
pub const IF_TYPE_PPP: u32 = 23;
pub const IF_TYPE_LOOPBACK: u32 = 24;
pub const IF_TYPE_WIFI: u32 = 71;
pub const IF_TYPE_TUNNEL: u32 = 131;

/// One IPv4 address of an adapter that is up.
pub struct Adapter {
    pub ip: Ipv4Addr,
    /// The name Windows shows for the adapter, such as "Wi-Fi" or "Ethernet 2".
    pub name: String,
    pub if_type: u32,
}

/// A buffer of `bytes` bytes aligned for the structures Windows writes into it.
fn aligned_buffer(bytes: u32) -> Vec<u64> {
    vec![0u64; (bytes as usize).div_ceil(8)]
}

/// Every IPv4 address of every adapter that is up, loopback left out.
pub fn adapters() -> Vec<Adapter> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    // Microsoft's advice: start with 15 KB and grow when told to.
    let mut size: u32 = 15 * 1024;
    let mut buffer = aligned_buffer(size);
    let mut filled = false;
    for _ in 0..4 {
        // SAFETY: `buffer` is writable for `size` bytes and aligned for the structure.
        let result = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if result == NO_ERROR {
            filled = true;
            break;
        }
        if result != ERROR_BUFFER_OVERFLOW {
            break;
        }
        buffer = aligned_buffer(size);
    }
    let mut found = Vec::new();
    if !filled {
        return found;
    }

    let mut cursor = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !cursor.is_null() {
        // SAFETY: `cursor` is a node of the list Windows wrote into `buffer`, which is alive.
        let adapter = unsafe { &*cursor };
        cursor = adapter.Next;
        if adapter.OperStatus != IfOperStatusUp || adapter.IfType == IF_TYPE_LOOPBACK {
            continue;
        }
        // SAFETY: `FriendlyName` is a NUL-terminated UTF-16 string inside `buffer`.
        let name = unsafe { wide_string(adapter.FriendlyName) };
        let mut address = adapter.FirstUnicastAddress;
        while !address.is_null() {
            // SAFETY: `address` is a node of the adapter's address list, inside `buffer`.
            let entry = unsafe { &*address };
            address = entry.Next;
            let socket = entry.Address.lpSockaddr;
            if socket.is_null() {
                continue;
            }
            // SAFETY: `lpSockaddr` is non-null, and an AF_INET address is a SOCKADDR_IN.
            let ip = unsafe {
                if (*socket).sa_family != AF_INET {
                    continue;
                }
                Ipv4Addr::from(u32::from_be(
                    (*(socket as *const SOCKADDR_IN)).sin_addr.S_un.S_addr,
                ))
            };
            found.push(Adapter {
                ip,
                name: name.clone(),
                if_type: adapter.IfType,
            });
        }
    }
    found
}

/// Reads a NUL-terminated UTF-16 string.
///
/// # Safety
/// `text` must be null or point at a NUL-terminated UTF-16 string.
unsafe fn wide_string(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *text.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
}

/// The name of the process whose local end of an IPv4 TCP connection is `port`
/// ("chrome", "curl"). The proxy's own end of the same connection is not a match:
/// there `port` is on the remote side.
pub fn process_on_port(port: u16) -> Option<String> {
    let pid = pid_on_port(port)?;
    process_name(pid)
}

fn pid_on_port(port: u16) -> Option<u32> {
    let mut size: u32 = 0;
    let mut buffer: Vec<u64> = Vec::new();
    let mut filled = false;
    for _ in 0..4 {
        // SAFETY: `buffer` is writable for `size` bytes (none on the first call, which
        // only asks for the size) and aligned for the table.
        let result = unsafe {
            GetExtendedTcpTable(
                buffer.as_mut_ptr().cast(),
                &mut size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if result == NO_ERROR {
            filled = !buffer.is_empty();
            break;
        }
        if result != ERROR_INSUFFICIENT_BUFFER {
            break;
        }
        // Connections come and go between the two calls, so leave some room.
        size += 4096;
        buffer = aligned_buffer(size);
    }
    if !filled {
        return None;
    }

    let table = buffer.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
    // SAFETY: Windows wrote a table with `dwNumEntries` rows into `buffer`.
    let rows: &[MIB_TCPROW_OWNER_PID] = unsafe {
        std::slice::from_raw_parts((*table).table.as_ptr(), (*table).dwNumEntries as usize)
    };
    let own = std::process::id();
    // The port is in network byte order in the low 16 bits.
    rows.iter()
        .find(|row| {
            u16::from_be(row.dwLocalPort as u16) == port
                && row.dwOwningPid != own
                && row.dwOwningPid != 0
        })
        .map(|row| row.dwOwningPid)
}

fn process_name(pid: u32) -> Option<String> {
    // SAFETY: plain calls; the handle is checked and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&path[..len as usize]);
        Path::new(&path)
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
    }
}
