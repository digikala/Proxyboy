//! Trusting the root certificate on this PC.
//!
//! The certificate goes into the current user's "Trusted Root Certification Authorities"
//! store, which needs no administrator rights. Windows shows its own warning with the
//! certificate's thumbprint before adding a root; declining it surfaces as an error.
//!
//! The blocking half of this file uses only `std` and `windows-sys`.

use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_CANCELLED, E_ACCESSDENIED};
use windows_sys::Win32::Security::Cryptography::{
    CertAddEncodedCertificateToStore, CertCloseStore, CertCreateCertificateContext,
    CertFindCertificateInStore, CertFreeCertificateContext, CertOpenSystemStoreW,
    CryptStringToBinaryA, CERT_FIND_EXISTING, CERT_STORE_ADD_REPLACE_EXISTING,
    CRYPT_STRING_BASE64HEADER, HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};

const ENCODING: u32 = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;

/// True when Windows currently trusts the certificate as a root, for this user or for
/// the whole machine.
pub async fn is_trusted(cert: &Path) -> bool {
    let cert: PathBuf = cert.to_path_buf();
    tokio::task::spawn_blocking(move || is_trusted_blocking(&cert).unwrap_or(false))
        .await
        .unwrap_or(false)
}

/// Adds the certificate to the user's trusted roots. Returns once the user has answered
/// Windows' warning.
pub async fn install_and_trust(cert: &Path) -> Result<(), String> {
    let cert: PathBuf = cert.to_path_buf();
    tokio::task::spawn_blocking(move || install_blocking(&cert))
        .await
        .map_err(|e| e.to_string())?
}

/// The user's root store, closed when dropped. Reading it also lists the machine's roots.
struct RootStore(HCERTSTORE);

impl RootStore {
    fn open() -> Result<Self, String> {
        let name: Vec<u16> = "ROOT".encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `name` is a NUL-terminated UTF-16 string.
        let store = unsafe { CertOpenSystemStoreW(0, name.as_ptr()) };
        if store.is_null() {
            Err(format!(
                "Could not open the Windows certificate store: {}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(Self(store))
        }
    }
}

impl Drop for RootStore {
    fn drop(&mut self) {
        // SAFETY: the store was opened by `open` and is closed once.
        unsafe { CertCloseStore(self.0, 0) };
    }
}

/// Reads the PEM file and returns the certificate as DER.
fn read_der(cert: &Path) -> Result<Vec<u8>, String> {
    let pem = std::fs::read(cert).map_err(|e| format!("Cannot read {}: {e}", cert.display()))?;
    let mut size: u32 = 0;
    // SAFETY: `pem` is readable for its length; a null output asks for the size.
    let sized = unsafe {
        CryptStringToBinaryA(
            pem.as_ptr(),
            pem.len() as u32,
            CRYPT_STRING_BASE64HEADER,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if sized == 0 || size == 0 {
        return Err(format!("{} is not a PEM certificate", cert.display()));
    }
    let mut der = vec![0u8; size as usize];
    // SAFETY: `der` is writable for `size` bytes.
    let decoded = unsafe {
        CryptStringToBinaryA(
            pem.as_ptr(),
            pem.len() as u32,
            CRYPT_STRING_BASE64HEADER,
            der.as_mut_ptr(),
            &mut size,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if decoded == 0 {
        return Err(format!("{} is not a PEM certificate", cert.display()));
    }
    der.truncate(size as usize);
    Ok(der)
}

fn is_trusted_blocking(cert: &Path) -> Result<bool, String> {
    let der = read_der(cert)?;
    let store = RootStore::open()?;
    // SAFETY: `der` is readable for its length; every context is freed once.
    unsafe {
        let wanted = CertCreateCertificateContext(ENCODING, der.as_ptr(), der.len() as u32);
        if wanted.is_null() {
            return Err("Windows could not read the certificate".to_string());
        }
        // An exact match of the whole certificate, so an older Proxyboy root with the
        // same name does not count.
        let found = CertFindCertificateInStore(
            store.0,
            ENCODING,
            0,
            CERT_FIND_EXISTING,
            wanted.cast(),
            std::ptr::null(),
        );
        CertFreeCertificateContext(wanted);
        if found.is_null() {
            return Ok(false);
        }
        CertFreeCertificateContext(found);
        Ok(true)
    }
}

fn install_blocking(cert: &Path) -> Result<(), String> {
    let der = read_der(cert)?;
    let store = RootStore::open()?;
    // SAFETY: `der` is readable for its length; no context is asked back.
    let added = unsafe {
        CertAddEncodedCertificateToStore(
            store.0,
            ENCODING,
            der.as_ptr(),
            der.len() as u32,
            CERT_STORE_ADD_REPLACE_EXISTING,
            std::ptr::null_mut(),
        )
    };
    if added != 0 {
        return Ok(());
    }
    // SAFETY: reads the calling thread's last error.
    let code = unsafe { GetLastError() };
    // Answering "No" to the warning is reported as cancelled or as access denied.
    if code == ERROR_CANCELLED || code == E_ACCESSDENIED as u32 {
        Err("The certificate was not trusted: the Windows prompt was declined".to_string())
    } else {
        Err(format!(
            "Windows did not add the certificate: {}",
            std::io::Error::from_raw_os_error(code as i32)
        ))
    }
}
