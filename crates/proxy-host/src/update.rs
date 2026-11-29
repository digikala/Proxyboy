//! Update check and download.
//!
//! The app asks an HTTP endpoint (the Proxyboy website, github.com/hexboy/Proxyboy-website,
//! serves it at `/api/latest`) for the latest release and its change log and, when the
//! release is newer than the running version, downloads the app zip into the Downloads
//! folder. The zip may be hosted on any
//! site; the endpoint only gives the link. Nothing here needs the window's state, so the tests
//! drive it against a local server.
//!
//! The app downloads the zip itself instead of handing the link to a browser: the app is
//! not notarized, and a file it writes gets no quarantine flag, so the unzipped app opens
//! without Gatekeeper calling it damaged.

use reqwest::{Client, Response, StatusCode, Url};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// The update endpoint of a fresh install: the website's `/api/latest` on GitHub Pages. The
/// address is requested as it is, so it must include that path; the site's root answers
/// with its HTML page. A saved `update.json` may name it too, so it does not change.
pub const DEFAULT_UPDATE_ENDPOINT: &str = "https://hexboy.github.io/Proxyboy-website/api/latest";

/// The whole check, from connecting to the last byte of the answer.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A download has no total limit (the link may be slow), only one on silence.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
/// Far above any real app zip; keeps a wrong link from filling the disk.
const MAX_DOWNLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// How a zip archive with at least one file in it starts.
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

// ---------------------------------------------------------------- preferences

/// What the user chose under Settings → Updates. Saved as `update.json`; these belong to
/// the app shell, not to the proxy engine, so saving them never touches the proxy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdatePrefs {
    /// URL that answers with the latest release. Empty: updates are not configured.
    pub endpoint: String,
    /// Check shortly after launch and every few hours.
    pub auto_check: bool,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
            auto_check: true,
        }
    }
}

impl UpdatePrefs {
    /// Trims the address and falls back to the built-in one when it is empty, so a file
    /// saved before the default existed picks it up.
    pub fn normalized(mut self) -> Self {
        self.endpoint = self.endpoint.trim().to_string();
        if self.endpoint.is_empty() {
            self.endpoint = DEFAULT_UPDATE_ENDPOINT.to_string();
        }
        self
    }

    /// The preferences as they may be saved: normalized, and the address usable.
    pub fn validated(self) -> Result<Self, String> {
        let prefs = self.normalized();
        if !prefs.endpoint.is_empty() {
            parse_http_url(&prefs.endpoint, "The update server address")?;
        }
        Ok(prefs)
    }
}

// ---------------------------------------------------------------- results

/// Outcome of asking the endpoint for the latest release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub current_version: String,
    /// `None` when the server has not published a release yet.
    pub latest_version: Option<String>,
    pub update_available: bool,
    /// ISO 8601, as the server sent it.
    pub published_at: Option<String>,
    /// What changed in each version newer than the running one, newest first. Empty when
    /// up to date, or when the server sent no change log.
    pub changelog: Vec<ChangelogEntry>,
    /// Architecture a download was looked for (`arm64` or `x64`).
    pub arch: String,
    /// The zip for this Mac, or `None` when the release has none for its architecture.
    pub download: Option<UpdateDownload>,
}

/// One version in the change log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogEntry {
    pub version: String,
    /// Release date as the server sent it (`YYYY-MM-DD`).
    pub date: Option<String>,
    /// One line per change, as plain text.
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownload {
    /// Absolute http(s) URL of the zip.
    pub url: String,
    pub file_name: String,
    /// Size in bytes, when the server said.
    pub size: Option<u64>,
    /// Lowercase hex SHA-256 of the zip, when the server said.
    pub sha256: Option<String>,
}

/// This machine the way release zips are named: on a Mac the architecture alone (Node's
/// `process.arch`), on Windows with the system in front, as in `windows-arm64`.
pub fn machine_arch() -> &'static str {
    match (cfg!(windows), release_arch(std::env::consts::ARCH)) {
        (true, "arm64") => "windows-arm64",
        (true, "x64") => "windows-x64",
        (_, arch) => arch,
    }
}

fn release_arch(arch: &str) -> &str {
    match arch {
        "aarch64" => "arm64",
        "x86_64" | "amd64" => "x64",
        other => other,
    }
}

// ---------------------------------------------------------------- HTTP

/// The client for update traffic.
///
/// It never uses a proxy: Proxyboy may itself be the macOS system proxy, and the check
/// must not loop through the app and show up among the captured requests.
///
/// Certificates are verified by the operating system (reqwest's `rustls` feature uses
/// rustls-platform-verifier with aws-lc-rs, the same pair the proxy engine uses), so a
/// site whose certificate chains to a company CA in the keychain is trusted.
fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(STALL_TIMEOUT)
        .user_agent(concat!("Proxyboy/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|err| format!("Could not set up the HTTP client: {}", root_cause(&err)))
}

fn parse_http_url(text: &str, what: &str) -> Result<Url, String> {
    let text = text.trim();
    let url = Url::parse(text).map_err(|_| format!("{what} is not a valid URL: {text}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(format!(
            "{what} must start with http:// or https://: {text}"
        ));
    }
    Ok(url)
}

/// `host` or `host:port`, for messages.
fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or("the server");
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// The innermost error message: reqwest wraps the useful part ("Connection refused",
/// "invalid peer certificate…") in several layers of "error sending request".
fn root_cause(err: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = err;
    while let Some(next) = cause.source() {
        cause = next;
    }
    cause.to_string()
}

fn describe(err: &reqwest::Error, url: &Url) -> String {
    let host = host_of(url);
    if err.is_timeout() {
        format!("{host} did not answer in time")
    } else if err.is_connect() {
        let cause = root_cause(err);
        // The verifier's wording is technical; say what it means first.
        let hint = if cause.to_ascii_lowercase().contains("certificate") {
            "this Mac does not accept its certificate: "
        } else {
            ""
        };
        format!("Could not connect to {host}: {hint}{cause}")
    } else {
        format!("The request to {host} failed: {}", root_cause(err))
    }
}

/// Reads a response body that is expected to be small.
async fn read_body(response: &mut Response, url: &Url) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|err| describe(&err, url))? {
        if body.len() + chunk.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "{host} sent more than an update description: check the address",
                host = host_of(url)
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

// ---------------------------------------------------------------- check

/// Asks `endpoint` for the latest release and compares it with `current_version`.
///
/// "No release published yet" (the endpoint's 404) is an answer, not an error. `arch` is
/// the architecture to pick a download for, in release naming (see [`machine_arch`]).
pub async fn check(
    endpoint: &str,
    current_version: &str,
    arch: &str,
) -> Result<UpdateCheck, String> {
    check_within(endpoint, current_version, arch, CHECK_TIMEOUT).await
}

async fn check_within(
    endpoint: &str,
    current_version: &str,
    arch: &str,
    timeout: Duration,
) -> Result<UpdateCheck, String> {
    if endpoint.trim().is_empty() {
        return Err("No update server is configured".to_string());
    }
    let url = parse_http_url(endpoint, "The update server address")?;
    let current = parse_version(current_version)
        .map_err(|_| format!("This app has an unusual version number: {current_version}"))?;

    let request = client()?
        .get(url.clone())
        .header("accept", "application/json")
        .timeout(timeout);
    let mut response = request.send().await.map_err(|err| describe(&err, &url))?;
    let status = response.status();
    // Relative download links are relative to where the answer really came from.
    let base = response.url().clone();
    let host = host_of(&url);

    if status == StatusCode::NOT_FOUND {
        let body = read_body(&mut response, &url).await.unwrap_or_default();
        let no_release = serde_json::from_slice::<Value>(&body)
            .is_ok_and(|value| value.get("error").is_some_and(Value::is_string));
        if no_release {
            return Ok(UpdateCheck {
                current_version: current.to_string(),
                latest_version: None,
                update_available: false,
                published_at: None,
                changelog: Vec::new(),
                arch: arch.to_string(),
                download: None,
            });
        }
        return Err(format!(
            "{host} has nothing at this address (HTTP 404): check the update server address"
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "{host} answered with an error (HTTP {})",
            status.as_u16()
        ));
    }

    let body = read_body(&mut response, &url).await?;
    let release: Value = serde_json::from_slice(&body).map_err(|_| {
        format!("{host} did not answer with an update description (not JSON): check the address")
    })?;
    let version_text = release
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("The answer from {host} names no version: check the address"))?;
    let latest = parse_version(version_text).map_err(|_| {
        format!("{host} announced a version that is not a version number: {version_text}")
    })?;

    Ok(UpdateCheck {
        update_available: latest > current,
        current_version: current.to_string(),
        published_at: text_field(&release, "publishedAt"),
        changelog: changelog_since(&release, &current),
        arch: arch.to_string(),
        download: pick_download(&release, &base, arch, &latest),
        latest_version: Some(latest.to_string()),
    })
}

/// Parses a semver version, with or without a leading "v".
fn parse_version(text: &str) -> Result<Version, semver::Error> {
    let text = text.trim();
    Version::parse(text.strip_prefix(['v', 'V']).unwrap_or(text))
}

/// A non-empty string field; anything else counts as absent.
fn text_field(value: &Value, name: &str) -> Option<String> {
    value
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_string)
}

/// The entries of the answer's `changelog` for versions newer than `current`, newest
/// first. Entries that are not usable (no version, not a version number) are left out.
fn changelog_since(release: &Value, current: &Version) -> Vec<ChangelogEntry> {
    let Some(entries) = release.get("changelog").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut newer: Vec<(Version, ChangelogEntry)> = entries
        .iter()
        .filter_map(|entry| {
            let version = parse_version(entry.get("version")?.as_str()?).ok()?;
            if version <= *current {
                return None;
            }
            let changes = entry
                .get("changes")
                .and_then(Value::as_array)
                .map(|changes| {
                    changes
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|change| !change.is_empty())
                        .map(str::to_string)
                        .collect()
                });
            let entry = ChangelogEntry {
                version: version.to_string(),
                date: text_field(entry, "date"),
                changes: changes.unwrap_or_default(),
            };
            Some((version, entry))
        })
        .collect();
    newer.sort_by(|a, b| b.0.cmp(&a.0));
    newer.into_iter().map(|(_, entry)| entry).collect()
}

/// The download for `arch` among the release's `downloads`, with its URL made absolute.
fn pick_download(
    release: &Value,
    base: &Url,
    arch: &str,
    version: &Version,
) -> Option<UpdateDownload> {
    let entry = release.get("downloads")?.as_array()?.iter().find(|entry| {
        entry
            .get("arch")
            .and_then(Value::as_str)
            .is_some_and(|name| release_arch(&name.trim().to_ascii_lowercase()) == arch)
    })?;
    let url = base.join(entry.get("url")?.as_str()?.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    // The server's name is passed on as it is; `download` refuses one that is not plain.
    let file_name = text_field(entry, "fileName")
        .or_else(|| name_from_url(&url).filter(|name| check_file_name(name).is_ok()))
        .unwrap_or_else(|| format!("Proxyboy-{version}-{arch}.zip"));
    Some(UpdateDownload {
        url: url.to_string(),
        file_name,
        size: entry.get("size").and_then(Value::as_u64),
        sha256: text_field(entry, "sha256").map(|hash| hash.trim().to_ascii_lowercase()),
    })
}

// ---------------------------------------------------------------- download

fn name_from_url(url: &Url) -> Option<String> {
    url.path_segments()?
        .next_back()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

/// Accepts only a plain `.zip` file name: the name comes from a server and ends up in
/// the Downloads folder, so it must not be able to point anywhere else.
fn check_file_name(name: &str) -> Result<(), String> {
    let plain = !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
        && Path::new(name).file_name().is_some_and(|file| file == name);
    let stem = name
        .len()
        .checked_sub(4)
        .and_then(|at| name.split_at_checked(at));
    let zip = stem.is_some_and(|(stem, extension)| {
        !stem.is_empty() && extension.eq_ignore_ascii_case(".zip")
    });
    if plain && zip {
        Ok(())
    } else {
        Err(format!(
            "The update server named the download {name:?}, which is not a plain .zip file name"
        ))
    }
}

/// Removes the unfinished file unless the download completed.
struct Partial {
    path: PathBuf,
    keep: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Downloads the zip into `dest_dir` and returns where it was saved.
///
/// The body is streamed to a hidden temporary file that gets its real name only once it
/// is complete and its checksum (when the server gave one) matches; on any failure, or
/// if the download is abandoned, nothing is left behind. An existing file is never
/// replaced: the new one becomes "name (1).zip", "name (2).zip", …
///
/// The link may lead to any site, and a checksum is optional, so the answer is at least
/// required to be a zip archive: a link to a download page or a sign-in form would
/// otherwise be saved as a "zip" that cannot be opened.
pub async fn download(download: &UpdateDownload, dest_dir: &Path) -> Result<PathBuf, String> {
    let url = parse_http_url(&download.url, "The download address")?;
    let file_name = match download.file_name.trim() {
        "" => name_from_url(&url).unwrap_or_default(),
        name => name.to_string(),
    };
    check_file_name(&file_name)?;
    let host = host_of(&url);

    let mut response = client()?
        .get(url.clone())
        .send()
        .await
        .map_err(|err| describe(&err, &url))?;
    if !response.status().is_success() {
        return Err(format!(
            "The download failed: {host} answered HTTP {}",
            response.status().as_u16()
        ));
    }
    let too_large = || {
        format!(
            "The download from {host} is larger than {} GB, which cannot be right",
            MAX_DOWNLOAD_BYTES / 1024 / 1024 / 1024
        )
    };
    if response
        .content_length()
        .is_some_and(|length| length > MAX_DOWNLOAD_BYTES)
    {
        return Err(too_large());
    }

    tokio::fs::create_dir_all(dest_dir)
        .await
        .map_err(|err| format!("Cannot create {}: {err}", dest_dir.display()))?;
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let partial_path = dest_dir.join(format!(
        ".proxyboy-update-{}-{}.part",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let cannot_write =
        |err: std::io::Error| format!("Cannot write to {}: {err}", dest_dir.display());
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial_path)
        .await
        .map_err(cannot_write)?;
    let mut partial = Partial {
        path: partial_path,
        keep: false,
    };

    let not_a_zip = || {
        format!("{host} did not send a zip file (the link may lead to a web page instead of the file), so nothing was kept")
    };
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    // The first bytes, until there are enough of them to recognise a zip archive.
    let mut head: Vec<u8> = Vec::with_capacity(ZIP_MAGIC.len());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("The download stopped early: {}", describe(&err, &url)))?
    {
        received += chunk.len() as u64;
        if received > MAX_DOWNLOAD_BYTES {
            return Err(too_large());
        }
        if head.len() < ZIP_MAGIC.len() {
            head.extend(chunk.iter().take(ZIP_MAGIC.len() - head.len()));
            if head.len() == ZIP_MAGIC.len() && head != ZIP_MAGIC {
                return Err(not_a_zip());
            }
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(cannot_write)?;
    }
    file.flush().await.map_err(cannot_write)?;
    drop(file);
    if head != ZIP_MAGIC {
        return Err(not_a_zip());
    }

    if let Some(expected) = download
        .sha256
        .as_deref()
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
    {
        let actual: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!("The downloaded file does not match the checksum {host} announced, so it was not kept. It may be damaged or may have been changed on the way."));
        }
    } else if let Some(expected) = download.size.filter(|size| *size != received) {
        return Err(format!(
            "The download is incomplete ({received} of {expected} bytes), so it was not kept"
        ));
    }

    let saved = claim_free_name(dest_dir, &file_name).await?;
    if let Err(err) = tokio::fs::rename(&partial.path, &saved).await {
        let _ = tokio::fs::remove_file(&saved).await;
        return Err(format!("Cannot save {}: {err}", saved.display()));
    }
    partial.keep = true;
    Ok(saved)
}

/// Reserves `file_name` in `dir`, or the first free "name (n).zip", by creating it empty.
/// Creating fails if the name is taken, so two downloads can never settle on one name,
/// and the finished file is then moved over its own placeholder.
async fn claim_free_name(dir: &Path, file_name: &str) -> Result<PathBuf, String> {
    let (stem, extension) = file_name.split_at(file_name.len() - 4);
    for n in 0..1000 {
        let candidate = dir.join(if n == 0 {
            file_name.to_string()
        } else {
            format!("{stem} ({n}){extension}")
        });
        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .await
        {
            Ok(_) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("Cannot save {}: {err}", candidate.display())),
        }
    }
    Err(format!(
        "{} already holds too many copies of {file_name}",
        dir.display()
    ))
}

/// Shows a downloaded zip in Finder.
pub async fn reveal_downloaded_update(path: &str) -> Result<(), String> {
    let path = Path::new(path);
    if !path.is_absolute() || !path.is_file() {
        return Err(format!("{} is no longer there", path.display()));
    }
    crate::system::reveal(path).await
}

#[cfg(test)]
mod tests;
