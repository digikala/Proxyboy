//! The root certificate authority used to sign per-host certificates.

use hudsucker::rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use hudsucker::rustls::pki_types::{pem::PemObject, CertificateDer};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use time::{Duration, OffsetDateTime};

/// File the root certificate is kept in, inside the CA folder.
pub const CERT_FILE: &str = "reroute-ca.pem";
/// File its private key is kept in, readable by the owner only.
pub const KEY_FILE: &str = "reroute-ca.key";
/// Added to a file that is moved out of the way instead of being overwritten.
const SET_ASIDE_SUFFIX: &str = "orphaned";
const VALIDITY_DAYS: i64 = 3650;
/// Subject of a certificate made by this version.
const COMMON_NAME: &str = "Reroute CA";
/// The name the certificate carried before the product was renamed. A pair with it is
/// set aside like an orphan and a new one made, so the name devices see is the product's.
const RETIRED_COMMON_NAME: &str = "Proxyboy CA";
const ORGANIZATION: &str = "Reroute";

#[derive(Debug, thiserror::Error)]
pub enum CaError {
    #[error("cannot access the certificate files: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot create or read the certificate: {0}")]
    Certificate(String),
}

#[derive(Clone)]
pub struct CertificateAuthority {
    pub cert_pem: String,
    key_pem: String,
    pub cert_path: PathBuf,
    /// SHA-256 of the DER certificate, upper-case hex pairs separated by colons.
    pub fingerprint: String,
    /// Expiry date as YYYY-MM-DD.
    pub not_after: String,
    /// The subject's common name, read from the certificate itself: an install keeps the
    /// certificate it was created with, so the name can differ from what a new one gets.
    /// Empty when it cannot be read.
    pub common_name: String,
}

impl CertificateAuthority {
    /// Loads the CA from `dir`, creating a new one on first use (see [`settle_files`]).
    pub fn load_or_create(dir: &Path) -> Result<Self, CaError> {
        std::fs::create_dir_all(dir)?;
        let (cert_path, key_path) = match settle_files(dir)? {
            Some(paths) => paths,
            None => {
                let (cert_path, key_path) = (dir.join(CERT_FILE), dir.join(KEY_FILE));
                let (cert_pem, key_pem) = generate()?;
                write_private(&key_path, &key_pem)?;
                std::fs::write(&cert_path, &cert_pem)?;
                (cert_path, key_path)
            }
        };

        let cert_pem = std::fs::read_to_string(&cert_path)?;
        let key_pem = std::fs::read_to_string(&key_path)?;
        let der = CertificateDer::from_pem_slice(cert_pem.as_bytes())
            .map_err(|e| CaError::Certificate(e.to_string()))?;
        let fingerprint = Sha256::digest(der.as_ref())
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":");
        let not_after = expiry_of(&der).unwrap_or_else(|| "unknown".to_string());

        let common_name = common_name_of(&der).unwrap_or_default();

        let ca = Self {
            cert_pem,
            key_pem,
            cert_path,
            fingerprint,
            not_after,
            common_name,
        };
        // Fail now, not on the first HTTPS request, if the pair on disk is unusable.
        ca.issuer()?;
        Ok(ca)
    }

    /// The signer handed to the proxy for minting per-host certificates.
    pub fn issuer(&self) -> Result<Issuer<'static, KeyPair>, CaError> {
        let key =
            KeyPair::from_pem(&self.key_pem).map_err(|e| CaError::Certificate(e.to_string()))?;
        Issuer::from_ca_cert_pem(&self.cert_pem, key)
            .map_err(|e| CaError::Certificate(e.to_string()))
    }
}

/// Finds the certificate and key to use in `dir`. `None` means there is no usable pair
/// and a new one is to be made; by then nothing is left at a name the new files would take.
///
/// A certificate that devices trust can never be made again, so no file is overwritten:
/// one without its partner cannot sign or be signed with, and is moved aside to
/// `<name>.orphaned` before a new pair is made. Moving a file aside is logged. If it
/// fails, loading fails: making a new pair would otherwise mean overwriting it.
fn settle_files(dir: &Path) -> Result<Option<(PathBuf, PathBuf)>, CaError> {
    let (cert, key) = (dir.join(CERT_FILE), dir.join(KEY_FILE));
    if cert.exists() && key.exists() && !carries_retired_name(&cert) {
        return Ok(Some((cert, key)));
    }
    set_aside(&cert)?;
    set_aside(&key)?;
    Ok(None)
}

/// Whether the certificate at `path` still names the product by its old name. A file
/// that cannot be read or parsed is not: the load reports that on its own.
fn carries_retired_name(path: &Path) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|pem| CertificateDer::from_pem_slice(&pem).ok())
        .and_then(|der| common_name_of(&der))
        .is_some_and(|name| name == RETIRED_COMMON_NAME)
}

/// Moves a file that has lost its partner out of the way, keeping its bytes, to
/// `<name>.orphaned` (or `<name>.orphaned-2` and so on when that is taken).
fn set_aside(path: &Path) -> Result<(), CaError> {
    if !path.exists() {
        return Ok(());
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut aside = path.with_file_name(format!("{name}.{SET_ASIDE_SUFFIX}"));
    let mut n = 2;
    while aside.exists() {
        aside = path.with_file_name(format!("{name}.{SET_ASIDE_SUFFIX}-{n}"));
        n += 1;
    }
    std::fs::rename(path, &aside)?;
    tracing::warn!(
        "{} has no matching certificate or key; moved it to {} and making a new root certificate",
        path.display(),
        aside.display()
    );
    Ok(())
}

fn generate() -> Result<(String, String), CaError> {
    let mut params = CertificateParams::default();
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, COMMON_NAME);
    name.push(DnType::OrganizationName, ORGANIZATION);
    params.distinguished_name = name;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    let now = OffsetDateTime::now_utc();
    // Backdated a day so devices with a slightly wrong clock accept it.
    params.not_before = now - Duration::days(1);
    params.not_after = now + Duration::days(VALIDITY_DAYS);

    let key = KeyPair::generate().map_err(|e| CaError::Certificate(e.to_string()))?;
    let cert = params
        .self_signed(&key)
        .map_err(|e| CaError::Certificate(e.to_string()))?;
    Ok((cert.pem(), key.serialize_pem()))
}

/// Writes the private key readable by the current user only.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(contents.as_bytes())
}

/// Reads notAfter from the certificate: the second time value in the validity sequence.
/// A tiny DER scan is enough here and avoids pulling in a full X.509 parser.
fn expiry_of(der: &[u8]) -> Option<String> {
    let mut times = Vec::new();
    let mut i = 0;
    while i + 2 < der.len() && times.len() < 2 {
        let (tag, len) = (der[i], der[i + 1] as usize);
        // UTCTime "YYMMDDHHMMSSZ" (0x17, 13 bytes) or GeneralizedTime "YYYYMMDDHHMMSSZ" (0x18, 15 bytes).
        let digits = match (tag, len) {
            (0x17, 13) => 2,
            (0x18, 15) => 4,
            _ => 0,
        };
        if digits > 0 && i + 2 + len <= der.len() {
            let text = std::str::from_utf8(&der[i + 2..i + 2 + len]).ok()?;
            if text.ends_with('Z') && text[..len - 1].bytes().all(|b| b.is_ascii_digit()) {
                let year = if digits == 2 {
                    // RFC 5280: two-digit years below 50 are 20xx.
                    let yy: u32 = text[..2].parse().ok()?;
                    if yy < 50 {
                        2000 + yy
                    } else {
                        1900 + yy
                    }
                } else {
                    text[..4].parse().ok()?
                };
                times.push(format!(
                    "{year}-{}-{}",
                    &text[digits..digits + 2],
                    &text[digits + 2..digits + 4]
                ));
                i += 2 + len;
                continue;
            }
        }
        i += 1;
    }
    times.into_iter().nth(1)
}

/// Splits one DER element off the front of `input`: its tag, its content and what follows.
fn der_element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (first as usize, rest)
    } else {
        let count = (first & 0x7f) as usize;
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        (
            rest[..count]
                .iter()
                .fold(0usize, |acc, b| (acc << 8) | *b as usize),
            &rest[count..],
        )
    };
    if rest.len() < len {
        return None;
    }
    Some((tag, &rest[..len], &rest[len..]))
}

/// Reads the subject's commonName by walking TBSCertificate down to the subject field,
/// so the issuer's name is never taken for it. Same reason as `expiry_of` for staying small.
fn common_name_of(der: &[u8]) -> Option<String> {
    const COMMON_NAME_OID: [u8; 3] = [0x55, 0x04, 0x03];
    let (_, certificate, _) = der_element(der)?;
    let (_, tbs, _) = der_element(certificate)?;
    let mut rest = tbs;
    let (tag, _, after) = der_element(rest)?;
    // The optional explicit version comes first.
    if tag == 0xA0 {
        rest = after;
    }
    // serial, signature algorithm, issuer, validity, then the subject.
    for _ in 0..4 {
        rest = der_element(rest)?.2;
    }
    let (_, subject, _) = der_element(rest)?;
    let mut name = None;
    let mut rdns = subject;
    while !rdns.is_empty() {
        let (_, rdn, next) = der_element(rdns)?;
        rdns = next;
        let mut attributes = rdn;
        while !attributes.is_empty() {
            let (_, attribute, next) = der_element(attributes)?;
            attributes = next;
            let (_, oid, value) = der_element(attribute)?;
            if oid == COMMON_NAME_OID {
                let (tag, text, _) = der_element(value)?;
                // UTF8String, PrintableString, IA5String; anything else is not read as text.
                if matches!(tag, 0x0C | 0x13 | 0x16) {
                    name = std::str::from_utf8(text).ok().map(str::to_owned);
                }
            }
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_once_and_reloads_the_same_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let first = CertificateAuthority::load_or_create(dir.path()).unwrap();
        let second = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_eq!(first.fingerprint.split(':').count(), 32);
        assert!(first.cert_pem.starts_with("-----BEGIN CERTIFICATE-----"));
    }

    #[test]
    fn expiry_is_about_ten_years_out() {
        let dir = tempfile::tempdir().unwrap();
        let ca = CertificateAuthority::load_or_create(dir.path()).unwrap();
        let year: i32 = ca.not_after[..4].parse().expect("a year");
        let this_year = OffsetDateTime::now_utc().year();
        assert!(
            (this_year + 9..=this_year + 10).contains(&year),
            "not_after = {}",
            ca.not_after
        );
    }

    #[test]
    fn a_new_certificate_reports_the_common_name_it_was_created_with() {
        let dir = tempfile::tempdir().unwrap();
        let ca = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(ca.common_name, COMMON_NAME);
    }

    #[test]
    fn a_reloaded_certificate_reports_the_same_common_name() {
        let dir = tempfile::tempdir().unwrap();
        let first = CertificateAuthority::load_or_create(dir.path()).unwrap();
        let second = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(second.common_name, first.common_name);
        assert!(!second.common_name.is_empty());
    }

    #[test]
    fn the_common_name_comes_from_the_certificate_not_from_the_constant() {
        let dir = tempfile::tempdir().unwrap();
        let mut params = CertificateParams::default();
        params
            .distinguished_name
            .push(DnType::CommonName, "Older Name CA");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let cert = params.self_signed(&key).unwrap();
        std::fs::write(dir.path().join(CERT_FILE), cert.pem()).unwrap();
        std::fs::write(dir.path().join(KEY_FILE), key.serialize_pem()).unwrap();
        let ca = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(ca.common_name, "Older Name CA");
    }

    #[test]
    fn a_certificate_with_the_retired_name_is_set_aside_for_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let (old_cert, _) = write_pair(dir.path(), CERT_FILE, KEY_FILE, RETIRED_COMMON_NAME);
        let ca = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(ca.common_name, COMMON_NAME);
        assert_ne!(ca.cert_pem, old_cert);
        assert_eq!(read(dir.path(), "reroute-ca.pem.orphaned"), old_cert);
        assert!(dir.path().join("reroute-ca.key.orphaned").exists());
        // The new pair is kept from then on.
        let again = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(again.cert_pem, ca.cert_pem);
    }

    #[cfg(unix)]
    #[test]
    fn private_key_is_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(mode_of(&dir.path().join(KEY_FILE)), 0o600);
    }

    // ---- the files on disk

    /// Writes a certificate and its key under the given file names.
    fn write_pair(
        dir: &Path,
        cert_file: &str,
        key_file: &str,
        common_name: &str,
    ) -> (String, String) {
        let mut params = CertificateParams::default();
        params
            .distinguished_name
            .push(DnType::CommonName, common_name);
        params
            .distinguished_name
            .push(DnType::OrganizationName, ORGANIZATION);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let cert = params.self_signed(&key).unwrap();
        let (cert_pem, key_pem) = (cert.pem(), key.serialize_pem());
        std::fs::write(dir.join(cert_file), &cert_pem).unwrap();
        write_private(&dir.join(key_file), &key_pem).unwrap();
        (cert_pem, key_pem)
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_new_install_gets_the_new_file_names_and_common_name() {
        let dir = tempfile::tempdir().unwrap();
        let ca = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(files_in(dir.path()), [KEY_FILE, CERT_FILE]);
        assert_eq!(ca.cert_path, dir.path().join("reroute-ca.pem"));
        assert_eq!(ca.common_name, "Reroute CA");
        let der = CertificateDer::from_pem_slice(ca.cert_pem.as_bytes()).unwrap();
        assert!(der
            .windows(ORGANIZATION.len())
            .any(|w| w == ORGANIZATION.as_bytes()));
    }

    #[test]
    fn a_lone_certificate_is_moved_aside_and_a_new_pair_made() {
        let dir = tempfile::tempdir().unwrap();
        let (orphan, _) = write_pair(dir.path(), CERT_FILE, KEY_FILE, "Reroute CA");
        std::fs::remove_file(dir.path().join(KEY_FILE)).unwrap();

        let ca = CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_ne!(ca.cert_pem, orphan);
        assert_eq!(
            read(dir.path(), "reroute-ca.pem.orphaned"),
            orphan,
            "kept, not overwritten"
        );
        assert_eq!(
            files_in(dir.path()),
            [KEY_FILE, CERT_FILE, "reroute-ca.pem.orphaned"]
        );
    }

    #[test]
    fn a_lone_new_key_is_kept_aside_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let (_, orphan) = write_pair(dir.path(), CERT_FILE, KEY_FILE, "Reroute CA");
        std::fs::remove_file(dir.path().join(CERT_FILE)).unwrap();
        // Two leftovers already set aside earlier: the next free name is used.
        std::fs::write(dir.path().join("reroute-ca.key.orphaned"), "earlier").unwrap();

        CertificateAuthority::load_or_create(dir.path()).unwrap();
        assert_eq!(read(dir.path(), "reroute-ca.key.orphaned-2"), orphan);
        assert_eq!(read(dir.path(), "reroute-ca.key.orphaned"), "earlier");
        assert_ne!(read(dir.path(), KEY_FILE), orphan);
        #[cfg(unix)]
        assert_eq!(
            mode_of(&dir.path().join("reroute-ca.key.orphaned-2")),
            0o600,
            "a key moved aside stays private"
        );
    }
}
