//! Generated traffic for developing the UI without a real proxy. Ported from
//! `src/lib/backend.mock.ts` (the templates, the seed, the live ticker, the details, the
//! search and the update server) and from how `src/lib/backend.ts` picks it.
//!
//! The browser picked the mock when `__TAURI_INTERNALS__` was missing and read `?seed=`,
//! `?quiet` and `?update=` from the URL. Here `--mock` picks it and the three parameters
//! are flags of the same names (`--seed 10000` or `--seed=10000`, `--quiet`,
//! `--update none|error|noarch|badzip`); without `--mock` they are ignored, like every
//! other unknown flag. The flags are read by `MockOptions::from_args` (main.rs).
//!
//! What the mock replaces, and what it does not: the flows, their details, the search, the
//! trace lines, clearing, capture on/off, the mock file the sample rule points at, and the
//! update server (prefs, check, download). The engine itself still runs, on a scratch data
//! folder (`scratch_data_dir`) that `prepare_data_dir` fills with the mock's starting rules
//! and paired phone, so rules, settings, status and the devices screen are the real ones.
//! `bridge::Host` consults `Host::mock` for the operations above.
//!
//! Pure except for `Mock::start_live` (a tokio task) and `prepare_data_dir` (three files):
//! time is a parameter, so the tests pin it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use reroute_core::flow::{
    BodyData, FlowDetail, FlowEvent, FlowSource, FlowState, FlowSummary, FlowTag, Header,
};
use reroute_core::rules::redirect;
use reroute_core::{DeviceList, Rules, SearchScope, TraceLevel, TraceLine};
use reroute_host::system::adb::AndroidDevice;
use reroute_host::system::simctl::IosSimulator;
use reroute_host::update::{ChangelogEntry, UpdateCheck, UpdateDownload, UpdatePrefs};
use reroute_host::CaInfo;
use serde_json::{json, Value};

use crate::filters::matches_url;

/// `MOCK_VERSION`: the mock's own idea of "this app", not tied to Cargo.toml.
pub const MOCK_VERSION: &str = "1.1.0";
const MOCK_LATEST_VERSION: &str = "1.2.0";
const DEFAULT_UPDATE_ENDPOINT: &str = "https://reroute.example.com/api/latest";
/// The one file the sample mock rule points at, so the editor has something to open.
const SAMPLE_MOCK_PATH: &str = "/mock/mocks/application-info.json";
const SAMPLE_MOCK_FILE: &str = "HTTP/1.1 200 OK\nContent-Type: application/json\nCache-Control: no-store\n\n{\n  \"minimumBuild\": 3100,\n  \"forceUpdate\": false,\n  \"flags\": {\n    \"newCheckout\": true\n  }\n}\n";

/// How the pretend update server behaves (`?update=`). Any other value of the parameter
/// is a newer version, as in the original (`updateMode` was compared to four strings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateMode {
    /// A newer version (no parameter).
    #[default]
    Newer,
    /// `none`: up to date.
    None,
    /// `error`: the check fails.
    Error,
    /// `noarch`: the release has no zip for this Mac.
    NoArch,
    /// `badzip`: the download fails.
    BadZip,
}

impl UpdateMode {
    fn parse(value: &str) -> Self {
        match value {
            "none" => Self::None,
            "error" => Self::Error,
            "noarch" => Self::NoArch,
            "badzip" => Self::BadZip,
            _ => Self::Newer,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MockOptions {
    /// Flows generated before the window opens (`?seed=`, 40 by default). The original
    /// read `Number(...)`: a value that is not a number made a loop that never ran, so an
    /// unreadable count is no seed.
    pub seed: usize,
    /// No live traffic (`?quiet`).
    pub quiet: bool,
    pub update: UpdateMode,
}

impl Default for MockOptions {
    fn default() -> Self {
        Self {
            seed: 40,
            quiet: false,
            update: UpdateMode::Newer,
        }
    }
}

impl MockOptions {
    /// `None` unless `--mock` is among the arguments (the program name is not).
    pub fn from_args<I, S>(args: I) -> Option<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let args: Vec<String> = args
            .into_iter()
            .map(|arg| arg.as_ref().to_string())
            .collect();
        if !args.iter().any(|arg| arg == "--mock") {
            return None;
        }
        let mut options = Self::default();
        let mut index = 0;
        while index < args.len() {
            let arg = args[index].as_str();
            // `--name value` takes the next argument unless it is a flag itself.
            let mut value_of = |name: &str| -> Option<String> {
                if let Some(value) = arg.strip_prefix(&format!("{name}=")) {
                    return Some(value.to_string());
                }
                if arg == name {
                    return Some(match args.get(index + 1) {
                        Some(next) if !next.starts_with("--") => {
                            index += 1;
                            next.clone()
                        }
                        _ => String::new(),
                    });
                }
                None
            };
            if let Some(value) = value_of("--seed") {
                options.seed = js_number_count(&value);
            } else if let Some(value) = value_of("--update") {
                options.update = UpdateMode::parse(&value);
            } else if arg == "--quiet" || arg.starts_with("--quiet=") {
                // `params.has('quiet')`: any value, or none.
                options.quiet = true;
            }
            index += 1;
        }
        Some(options)
    }
}

/// `Number(text)` as the seed loop used it: how many times `for (i = 0; i < n; i++)` runs.
/// An empty text is 0, hex, octal and binary prefixes and exponents are numbers, a
/// fraction rounds up (10.5 runs 11 times), and NaN, a negative or Infinity runs none
/// (Infinity would never end, so it is treated as unreadable).
fn js_number_count(text: &str) -> usize {
    let text = text.trim();
    let radix = |prefix: &[&str], radix: u32| {
        prefix
            .iter()
            .find_map(|p| text.strip_prefix(p))
            .and_then(|digits| u64::from_str_radix(digits, radix).ok())
            .map(|n| n as f64)
    };
    let number = radix(&["0x", "0X"], 16)
        .or_else(|| radix(&["0o", "0O"], 8))
        .or_else(|| radix(&["0b", "0B"], 2))
        .or_else(|| {
            let plain = text
                .chars()
                .all(|c| c.is_ascii_digit() || "+-.eE".contains(c));
            if plain {
                text.parse::<f64>().ok()
            } else {
                None
            }
        })
        .unwrap_or(if text.is_empty() { 0.0 } else { f64::NAN });
    if number.is_finite() && number > 0.0 {
        number.ceil() as usize
    } else {
        0
    }
}

/// Where the mock's engine keeps its files: apart from the real data folder, kept between
/// runs like the original's localStorage.
pub fn scratch_data_dir() -> PathBuf {
    std::env::temp_dir().join("reroute-mock")
}

/// Milliseconds since the Unix epoch (`Date.now()`).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

struct Template {
    client: &'static str,
    method: &'static str,
    url: &'static str,
    status: u16,
    content_type: Option<&'static str>,
    req_type: Option<&'static str>,
    /// Set for a sample that came in through an exposed port: the local URL the client used.
    exposed: Option<&'static str>,
}

const fn template(
    client: &'static str,
    method: &'static str,
    url: &'static str,
    status: u16,
    content_type: Option<&'static str>,
    req_type: Option<&'static str>,
    exposed: Option<&'static str>,
) -> Template {
    Template {
        client,
        method,
        url,
        status,
        content_type,
        req_type,
        exposed,
    }
}

const JSON: Option<&str> = Some("application/json");

const TEMPLATES: [Template; 20] = [
    template("adb", "GET", "https://api.shop.example.com/v1/assets/total/", 200, JSON, None, None),
    template("adb", "GET", "https://api.shop.example.com/v2/plans/?action=direct_purchase", 200, JSON, None, None),
    template("adb", "POST", "https://api.shop.example.com/v1/user/logout/?logout_action=button_press", 200, JSON, JSON, None),
    template("adb", "POST", "https://api.shop.example.com/v1/user/update-push-token/?version_code=3.2.4", 200, JSON, Some("application/x-www-form-urlencoded"), None),
    template("adb", "GET", "https://api.shop.example.com/v1/address/reverse-geo-code/?latitude=35.7013&longitude=51.3371", 200, JSON, None, None),
    template("adb", "GET", "https://api.shop.example.com/v1/search/?page=1&discount%5Bmin%5D=1&has_ship_by_seller=1&sort=4", 200, JSON, None, None),
    template("adb", "GET", "https://api.shop.example.com/v1/application/info?clientBuildNumber=3204&platform=android", 200, JSON, None, None),
    template("adb", "GET", "https://static.shop.example.com/images/banner-1280.webp", 200, Some("image/webp"), None, None),
    template("adb", "POST", "https://tracker.example.net/collect", 204, None, JSON, None),
    template("adb", "GET", "http://connectivitycheck.example.org/generate_204", 204, None, None, None),
    template("Safari", "GET", "https://www.example.com/", 200, Some("text/html; charset=utf-8"), None, None),
    template("Safari", "GET", "https://www.example.com/assets/app.3f9a.js", 200, Some("application/javascript"), None, None),
    template("Safari", "GET", "https://www.example.com/assets/app.11c0.css", 304, Some("text/css"), None, None),
    template("Safari", "POST", "https://www.example.com/graphql", 200, JSON, JSON, None),
    template("curl", "GET", "https://stage.example.com/v1/discovery/home", 200, JSON, None, Some("http://localhost:4000/v1/discovery/home")),
    // A paired phone on an any-domain exposed port: named by its address.
    template("192.168.1.44", "GET", "https://api.shop.example.com/v1/cart/", 200, JSON, None, Some("http://192.168.1.20:8888/https://api.shop.example.com/v1/cart/")),
    template("curl", "DELETE", "https://api.shop.example.com/v1/cart/items/8812", 404, JSON, None, None),
    template("Simulator", "PUT", "https://api.shop.example.com/v1/profile/address/default/", 500, Some("text/plain"), JSON, None),
    template("Simulator", "GET", "https://feeds.example.org/rss.xml", 200, Some("application/xml"), None, None),
    template("Simulator", "GET", "https://www.example.com/old-path", 301, Some("text/html"), None, None),
];

struct TraceTemplate {
    client: &'static str,
    level: TraceLevel,
    tag: Option<&'static str>,
    message: &'static str,
    data: fn() -> Option<Value>,
}

/// Trace lines a debugged app might send; the mock sprinkles them between its requests.
const TRACE_LINE_TEMPLATES: [TraceTemplate; 6] = [
    TraceTemplate {
        client: "adb",
        level: TraceLevel::Info,
        tag: Some("flags"),
        message: "new_checkout is on",
        data: || {
            Some(json!({ "flag": "new_checkout", "enabled": true, "source": "remote config" }))
        },
    },
    TraceTemplate {
        client: "adb",
        level: TraceLevel::Debug,
        tag: Some("cart"),
        message: "cart restored from disk",
        data: || Some(json!({ "items": 3, "total": 1250000 })),
    },
    TraceTemplate {
        client: "adb",
        level: TraceLevel::Warn,
        tag: Some("checkout"),
        message: "address missing, falling back to the default one",
        data: || None,
    },
    TraceTemplate {
        client: "Safari",
        level: TraceLevel::Error,
        tag: Some("payment"),
        message:
            "payment declined\n  at submitOrder (checkout.js:214)\n  at onClick (button.js:31)",
        data: || Some(json!({ "code": "card_declined", "retry": false })),
    },
    TraceTemplate {
        client: "node",
        level: TraceLevel::Info,
        tag: None,
        message: "feature flag sync finished in 182 ms",
        data: || None,
    },
    TraceTemplate {
        client: "adb",
        level: TraceLevel::Info,
        tag: Some("flags"),
        message: "{\"flag\":\"plans_v2\",\"enabled\":false}",
        data: || Some(json!({ "flag": "plans_v2", "enabled": false })),
    },
];

/// `DEFAULT_RULES`: a few rules written against the sample traffic, so there are touched
/// flows, live rules and something to open.
pub fn default_rules() -> Rules {
    let matcher = |url: &str, method: &str| json!({ "url": url, "method": method, "mode": "wildcard", "includeSubpaths": false });
    serde_json::from_value(json!({
        "mocksEnabled": true,
        "mocks": [{
            "id": "mock-app-info",
            "name": "Untitled",
            "enabled": true,
            "matcher": matcher("https://api.shop.example.com/v1/application/info*", "GET"),
            "delayMs": 0,
            "target": { "kind": "file", "path": SAMPLE_MOCK_PATH, "managed": true },
        }],
        "redirectsEnabled": true,
        "redirects": [{
            "id": "mock-redirect-search",
            "name": "Untitled",
            "enabled": true,
            "matcher": matcher("https://api.shop.example.com/v1/search/*", "ANY"),
            "toScheme": "http",
            "toHost": "localhost",
            "toPort": 3000,
            "toPath": "",
            "toQuery": "",
            "preserveHost": false,
        }],
        "exposedPortsEnabled": true,
        "exposedPorts": [
            { "id": "mock-expose-4000", "name": "Untitled", "enabled": true, "localPort": 4000, "remoteHost": "stage.example.com", "remotePort": 443, "preserveHost": false, "forceSsl": false, "targetHeader": "", "targets": [], "anyDomain": false, "pairedOnly": false },
            { "id": "mock-expose-8888", "name": "Untitled", "enabled": true, "localPort": 8888, "remoteHost": "", "remotePort": 443, "preserveHost": false, "forceSsl": false, "targetHeader": "", "targets": [], "anyDomain": true, "pairedOnly": true },
        ],
        "scriptsEnabled": true,
        "scripts": [{
            "id": "mock-script-cart",
            "name": "cart-flags",
            "enabled": true,
            "matcher": matcher("https://api.shop.example.com/v1/cart/*", "ANY"),
            "runOnRequest": false,
            "runOnResponse": true,
            "answerWithoutServer": false,
            "code": "async function onResponse(context, url, request, response) {\n  response.body.flags = { newCheckout: true };\n  return response;\n}\n",
        }],
    }))
    .expect("the mock's rules are valid")
}

/// Writes what the scratch data folder starts from: the sample rules if there are none
/// yet (the original kept the preview's copy in localStorage), and on every run the phone
/// that is paired from the start, since nothing can scan a code shown by the mock.
pub fn prepare_data_dir(dir: &Path, now: u64, rng: &mut Rng) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("Cannot create {}: {err}", dir.display()))?;
    let rules = dir.join("rules.json");
    if !rules.exists() {
        reroute_host::files::save_json(&rules, &default_rules())?;
    }
    // In memory in the original: a fresh token and a phone paired 42 minutes ago on every
    // load, so a removed phone comes back.
    let devices = dir.join("devices.json");
    {
        let list: DeviceList = serde_json::from_value(json!({
            "token": mock_token(rng),
            "devices": [{ "ip": "192.168.1.44", "name": "Pixel 8", "pairedAt": now - 42 * 60_000 }],
        }))
        .map_err(|err| err.to_string())?;
        reroute_host::files::save_json(&devices, &list)?;
    }
    Ok(())
}

/// `mockToken`: 22 characters of base 36 pairs.
pub fn mock_token(rng: &mut Rng) -> String {
    let token: String = (0..16)
        .map(|_| format!("{:0>2}", to_base36(rng.next() % 256)))
        .collect();
    token.chars().take(22).collect()
}

fn to_base36(mut value: u64) -> String {
    if value == 0 {
        return "0".into();
    }
    let mut digits = Vec::new();
    while value > 0 {
        digits.push(char::from_digit((value % 36) as u32, 36).unwrap());
        value /= 36;
    }
    digits.iter().rev().collect()
}

/// A small generator for the delay of a live request and the token; nothing here needs
/// quality, and a crate for it would be the only reason to add one.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11
    }

    /// `Math.random()`: [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.next() as f64) / ((1u64 << 53) as f64)
    }
}

fn sample_json(id: u64) -> String {
    let products: Vec<Value> = (0..6 + id % 5)
        .map(|i| {
            let badges = &["fast_delivery", "official"][..((i % 2) + 1) as usize];
            json!({
                "id": id * 100 + i,
                "title": format!("Sample product {}", i + 1),
                "status": if i % 3 == 0 { "out_of_stock" } else { "marketable" },
                "order_limit": 5,
                "rating": { "rate": 80 + ((id + i) % 20), "count": 12 * (i + 1) },
                "properties": { "is_ship_by_seller": i % 2 == 0, "has_similar_variants": true },
                "price": { "selling_price": 125000 * (i + 1), "discount_percent": (i * 7) % 40 },
                "badges": badges,
            })
        })
        .collect();
    json!({ "status": 200, "data": { "pager": { "current_page": 1, "total_pages": 12 }, "products": products } }).to_string()
}

fn body_of(text: Option<String>) -> Option<BodyData> {
    text.map(|text| BodyData {
        size: text.len() as u64,
        text: Some(text),
        base64: None,
        truncated: false,
    })
}

fn response_text(t: &Template, id: u64) -> Option<String> {
    let kind = t.content_type?;
    if t.status == 204 || t.status == 304 {
        return None;
    }
    if kind.contains("json") {
        return Some(if t.status >= 400 {
            json!({ "status": t.status, "error": "Not found", "trace_id": format!("mock-{id}") })
                .to_string()
        } else {
            sample_json(id)
        });
    }
    if kind.contains("html") {
        return Some("<!doctype html>\n<html>\n  <head><title>Example</title></head>\n  <body><h1>Hello</h1></body>\n</html>\n".into());
    }
    if kind.contains("javascript") {
        return Some("export function hello(name) {\n  return `Hello ${name}`;\n}\n".into());
    }
    if kind.contains("css") {
        return Some("body {\n  margin: 0;\n  font-family: system-ui;\n}\n".into());
    }
    if kind.contains("xml") {
        return Some("<?xml version=\"1.0\"?>\n<rss version=\"2.0\"><channel><title>Feed</title><item><title>One</title></item></channel></rss>\n".into());
    }
    if kind.contains("text") {
        return Some("Internal Server Error".into());
    }
    None
}

fn request_text(t: &Template) -> Option<String> {
    let kind = t.req_type?;
    Some(if kind.contains("json") {
        if t.url.contains("graphql") {
            json!({ "operationName": "Home", "query": "query Home { viewer { id name } }", "variables": {} }).to_string()
        } else {
            json!({ "device_id": "e399f5bccaa9bec7", "push_enabled": true }).to_string()
        }
    } else {
        "token=abc123&platform=android&version=3204".into()
    })
}

/// `new URL(...).host`: the name, and the port when it is not the scheme's default.
fn host_of(url: &url::Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// `toUTCString()`.
fn utc_string(ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(ms as i64)
        .map(|time| time.format("%a, %d %b %Y %H:%M:%S GMT").to_string())
        .unwrap_or_default()
}

fn mock_ca() -> CaInfo {
    CaInfo {
        cert_path: "~/Library/Application Support/Reroute/ca/reroute-ca.pem".into(),
        common_name: "Reroute CA".into(),
        fingerprint: "4A:1F:9C:22:7B:E0:53:D8:0C:61:AA:34:19:F7:2E:85:6D:90:BB:01:C3:58:7A:E4:2F:16:9D:40:B7:63:E8:15".into(),
        not_after: "2036-11-22".into(),
        trusted_on_mac: false,
    }
}

struct State {
    next_id: u64,
    capturing: bool,
    accept_trace_lines: bool,
    flows: HashMap<u64, FlowSummary>,
    /// Flow ids in the order they were made, which is the order of the events.
    flow_order: Vec<u64>,
    /// Trace lines take their ids from the same counter as flows, as in the engine.
    trace_lines: HashMap<u64, TraceLine>,
    templates: HashMap<u64, usize>,
    rules: Rules,
    files: HashMap<String, String>,
    update_prefs: UpdatePrefs,
    update_downloads: u32,
    ca: CaInfo,
    system_proxy: bool,
    android: Vec<AndroidDevice>,
    /// Where `files` is kept between runs (`FILES_KEY` in localStorage), if anywhere.
    files_path: Option<PathBuf>,
}

impl State {
    fn make_flow(&mut self, started_at: u64, completed: bool) -> FlowSummary {
        let id = self.next_id;
        self.next_id += 1;
        let index = (id as usize * 7) % TEMPLATES.len();
        let t = &TEMPLATES[index];
        self.templates.insert(id, index);
        let url = url::Url::parse(t.url).expect("the templates are URLs");
        let res = response_text(t, id);
        let req = request_text(t);

        let mut tags = Vec::new();
        let mut rule_ids = Vec::new();
        let rules = &self.rules;
        // As the engine does: the exposed port first, then the first rule of each tool
        // that matches.
        if let Some(exposed) = t.exposed {
            let port = url::Url::parse(exposed).ok().and_then(|url| url.port());
            let rule = rules
                .exposed_ports
                .iter()
                .find(|rule| Some(rule.local_port) == port);
            tags.push(FlowTag::Expose);
            rule_ids.push(rule.map_or("gone", |rule| rule.id.as_str()).to_string());
        }
        macro_rules! matching {
            ($enabled:expr, $list:expr) => {
                if $enabled {
                    $list.iter().find(|rule| {
                        rule.enabled
                            && (rule.matcher.method == "ANY" || rule.matcher.method == t.method)
                            && matches_url(
                                &rule.matcher.url,
                                rule.matcher.mode,
                                rule.matcher.include_subpaths,
                                t.url,
                            )
                    })
                } else {
                    None
                }
            };
        }
        if let Some(script) = matching!(rules.scripts_enabled, rules.scripts) {
            tags.push(FlowTag::Script);
            rule_ids.push(script.id.clone());
        }
        let mock = matching!(rules.mocks_enabled, rules.mocks);
        let redirect = if mock.is_some() {
            None
        } else {
            matching!(rules.redirects_enabled, rules.redirects)
        };
        if let Some(mock) = mock {
            tags.push(FlowTag::Mock);
            rule_ids.push(mock.id.clone());
        }
        if let Some(redirect) = redirect {
            tags.push(FlowTag::Redirect);
            rule_ids.push(redirect.id.clone());
        }

        let client_ip = if t.client.starts_with(|c: char| c.is_ascii_digit()) {
            t.client
        } else {
            "127.0.0.1"
        };
        let https = url.scheme() == "https";
        let flow = FlowSummary {
            id,
            method: t.method.to_string(),
            url: t.url.to_string(),
            scheme: url.scheme().to_string(),
            host: host_of(&url),
            path: format!(
                "{}{}",
                url.path(),
                url.query()
                    .map(|query| format!("?{query}"))
                    .unwrap_or_default()
            ),
            client: t.client.to_string(),
            client_addr: format!("{client_ip}:{}", 50000 + id % 9000),
            status: completed.then_some(t.status),
            state: if completed {
                FlowState::Completed
            } else {
                FlowState::Pending
            },
            started_at,
            duration_ms: completed.then_some(30 + (id * 37) % 400),
            request_size: req.as_ref().map_or(0, |text| text.len() as u64),
            response_size: completed.then(|| match &res {
                Some(text) => text.len() as u64,
                None if t.content_type.is_some_and(|kind| kind.starts_with("image")) => 48211,
                None => 0,
            }),
            request_content_type: t.req_type.map(String::from),
            response_content_type: if completed {
                t.content_type.map(String::from)
            } else {
                None
            },
            http_version: if https { "HTTP/2" } else { "HTTP/1.1" }.to_string(),
            source: if t.exposed.is_some() {
                FlowSource::Exposed
            } else {
                FlowSource::Proxy
            },
            tags,
            rule_ids,
            is_websocket: false,
            error: None,
        };
        self.flows.insert(id, flow.clone());
        self.flow_order.push(id);
        flow
    }

    fn make_trace_line(&mut self, time: u64) -> TraceLine {
        let id = self.next_id;
        self.next_id += 1;
        let t = &TRACE_LINE_TEMPLATES[id as usize % TRACE_LINE_TEMPLATES.len()];
        let line = TraceLine {
            id,
            time,
            level: t.level,
            tag: t.tag.map(String::from),
            message: t.message.to_string(),
            data: (t.data)(),
            client: t.client.to_string(),
            client_addr: format!("127.0.0.1:{}", 50000 + id % 9000),
        };
        self.trace_lines.insert(id, line.clone());
        line
    }

    fn detail_of(&self, id: u64) -> Option<FlowDetail> {
        let flow = self.flows.get(&id)?;
        let t = &TEMPLATES[*self.templates.get(&id)?];
        let header = |name: &str, value: &str| Header {
            name: name.into(),
            value: value.into(),
        };
        let mut request_headers = vec![
            header("host", &flow.host),
            header("client", "android"),
            header("applicationversion", "3204"),
            header("accept", "application/json"),
            header("accept-encoding", "gzip"),
            header("authorization", "Bearer mock.token.value"),
            header("cookie", "session=abc123; theme=dark; ab_bucket=7"),
            header("user-agent", "Mozilla/5.0 (Linux; Android 15; sdk_gphone64_arm64) AppleWebKit/537.36 Mobile Safari/537.36"),
        ];
        if let Some(kind) = t.req_type {
            request_headers.push(header("content-type", kind));
        }
        let completed = flow.state == FlowState::Completed;
        let mut response_headers = Vec::new();
        if completed {
            if let Some(kind) = t.content_type {
                response_headers.push(header("content-type", kind));
            }
            response_headers.extend([
                header("date", &utc_string(flow.started_at)),
                header("server", "mock"),
                header("cache-control", "no-store"),
                header("set-cookie", "session=abc123; Path=/; HttpOnly"),
                header("x-request-id", &format!("mock-{id}")),
            ]);
        }
        let response_body = if !completed {
            None
        } else if t.content_type.is_some_and(|kind| kind.starts_with("image")) {
            Some(BodyData {
                text: None,
                base64: Some("UklGRiQAAABXRUJQVlA4IBgAAAAwAQCdASoBAAEAAwA0JaQAA3AA/vuUAAA=".into()),
                size: 48211,
                truncated: false,
            })
        } else {
            body_of(response_text(t, id))
        };
        let upstream_url = flow
            .tags
            .iter()
            .position(|tag| *tag == FlowTag::Redirect)
            .and_then(|at| flow.rule_ids.get(at))
            .and_then(|rule_id| self.rules.redirects.iter().find(|rule| &rule.id == rule_id))
            .and_then(|rule| redirect::preview(rule, &flow.url).ok());
        Some(FlowDetail {
            summary: flow.clone(),
            request_headers,
            response_headers,
            request_body: body_of(request_text(t)),
            response_body,
            status_text: match flow.status {
                Some(200) => Some("OK".into()),
                Some(404) => Some("Not Found".into()),
                _ => None,
            },
            upstream_url,
            requested_url: t.exposed.map(String::from),
        })
    }
}

/// The mock backend's state, shared between the window (through `bridge::Host`) and the
/// task that makes live traffic. What changes is sent as events down `events`, which
/// `bridge::start_flow_stream` reads in place of the engine's store.
pub struct Mock {
    pub options: MockOptions,
    state: Mutex<State>,
    events_tx: async_channel::Sender<Vec<FlowEvent>>,
    events_rx: async_channel::Receiver<Vec<FlowEvent>>,
}

impl Mock {
    /// Generates the seed: oldest first, every sixth flow preceded by a trace line.
    /// Used by the app's tests too, so not `cfg(test)`: that gate stops at the crate.
    pub fn new(options: MockOptions, now: u64) -> Self {
        Self::starting_from(options, now, default_rules(), true)
    }

    /// As `new`, from the rules and the "accept trace lines" setting the engine loaded
    /// (the original read both from its stored state before the first flow).
    pub fn starting_from(
        options: MockOptions,
        now: u64,
        rules: Rules,
        accept_trace_lines: bool,
    ) -> Self {
        let mut state = State {
            next_id: 1,
            capturing: true,
            accept_trace_lines,
            flows: HashMap::new(),
            flow_order: Vec::new(),
            trace_lines: HashMap::new(),
            templates: HashMap::new(),
            rules,
            files: HashMap::from([(SAMPLE_MOCK_PATH.to_string(), SAMPLE_MOCK_FILE.to_string())]),
            update_prefs: UpdatePrefs {
                endpoint: DEFAULT_UPDATE_ENDPOINT.to_string(),
                auto_check: true,
            },
            update_downloads: 0,
            ca: mock_ca(),
            files_path: None,
            system_proxy: false,
            android: vec![AndroidDevice {
                serial: "emulator-5554".into(),
                model: "sdk_gphone64_arm64".into(),
                state: "device".into(),
                is_emulator: true,
                proxy: String::new(),
            }],
        };
        let seed = options.seed as u64;
        for i in 0..seed {
            if i % 6 == 2 {
                state.make_trace_line(now.saturating_sub((seed - i) * 900 + 300));
            }
            state.make_flow(now.saturating_sub((seed - i) * 900), true);
        }
        let (events_tx, events_rx) = async_channel::unbounded();
        let mock = Self {
            options,
            state: Mutex::new(state),
            events_tx,
            events_rx,
        };
        // `subscribeFlows`: the first event replays everything already captured.
        mock.emit(mock.replay());
        mock
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit(&self, events: Vec<FlowEvent>) {
        if !events.is_empty() {
            // Closed only when the app is quitting.
            let _ = self.events_tx.try_send(events);
        }
    }

    fn replay(&self) -> Vec<FlowEvent> {
        let state = self.state();
        let flows = state
            .flow_order
            .iter()
            .filter_map(|id| state.flows.get(id).cloned())
            .collect();
        let mut lines: Vec<TraceLine> = state.trace_lines.values().cloned().collect();
        lines.sort_by_key(|line| line.id);
        vec![FlowEvent::Upsert { flows }, FlowEvent::TraceLines { lines }]
    }

    /// What the window reads its flow events from.
    pub fn events(&self) -> async_channel::Receiver<Vec<FlowEvent>> {
        self.events_rx.clone()
    }

    pub fn set_capturing(&self, capturing: bool) {
        self.state().capturing = capturing;
    }

    pub fn set_accept_trace_lines(&self, accept: bool) {
        self.state().accept_trace_lines = accept;
    }

    pub fn get_flow(&self, id: u64) -> Option<FlowDetail> {
        self.state().detail_of(id)
    }

    /// Everything, or the given flows and trace lines.
    pub fn clear(&self, ids: Option<Vec<u64>>) {
        let event = {
            let mut state = self.state();
            match ids {
                None => {
                    state.flows.clear();
                    state.flow_order.clear();
                    state.trace_lines.clear();
                    state.templates.clear();
                    FlowEvent::Cleared
                }
                Some(ids) => {
                    for id in &ids {
                        state.flows.remove(id);
                        state.trace_lines.remove(id);
                        state.templates.remove(id);
                    }
                    state.flow_order.retain(|id| !ids.contains(id));
                    FlowEvent::Removed { ids }
                }
            }
        };
        self.emit(vec![event]);
    }

    /// Ids of flows whose URL, headers or bodies contain the text, case-insensitively.
    pub fn search(&self, query: &str, scope: SearchScope) -> Vec<u64> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let state = self.state();
        let has = |text: Option<&str>| text.unwrap_or_default().to_lowercase().contains(&needle);
        let in_headers = |headers: &[Header]| {
            headers
                .iter()
                .any(|h| has(Some(&format!("{}: {}", h.name, h.value))))
        };
        let text_of = |body: &Option<BodyData>| body.as_ref().and_then(|body| body.text.clone());
        state
            .flow_order
            .iter()
            .filter(|id| {
                let Some(d) = state.detail_of(**id) else {
                    return false;
                };
                let request_body = || has(text_of(&d.request_body).as_deref());
                let response_body = || has(text_of(&d.response_body).as_deref());
                match scope {
                    SearchScope::RequestHeader => in_headers(&d.request_headers),
                    SearchScope::ResponseHeader => in_headers(&d.response_headers),
                    SearchScope::RequestBody => request_body(),
                    SearchScope::ResponseBody => response_body(),
                    SearchScope::Any => {
                        has(Some(&d.summary.url))
                            || in_headers(&d.request_headers)
                            || in_headers(&d.response_headers)
                            || request_body()
                            || response_body()
                    }
                }
            })
            .copied()
            .collect()
    }

    /// Every later flow is tagged against the rules as last saved, as `makeFlow` read
    /// `rules`; flows already made keep their tags.
    pub fn set_rules(&self, rules: Rules) {
        self.state().rules = rules;
    }

    /// Keeps the mock's files in `path` between runs: the rules persist in the scratch
    /// folder, so the files they point at must too (the original kept both in
    /// localStorage). What is stored there wins over the sample, as `load` merged it.
    pub fn persist_files_in(&self, path: PathBuf) {
        let stored: HashMap<String, String> = reroute_host::files::load_json(&path);
        let mut state = self.state();
        state.files.extend(stored);
        state.files_path = Some(path);
    }

    /// `writeMockFile`: into the same map `read_text_file` reads.
    pub fn write_mock_file(&self, rule_id: &str, content: String, extension: &str) -> String {
        let path = format!("~/Library/Application Support/Reroute/mocks/{rule_id}.{extension}");
        let mut state = self.state();
        state.files.insert(path.clone(), content);
        if let Some(file) = &state.files_path {
            // Storage can be unavailable; the mock still works in memory.
            let _ = reroute_host::files::save_json(file, &state.files);
        }
        path
    }

    // ------------------------------------------------- what would touch the machine

    pub fn ca_info(&self) -> CaInfo {
        self.state().ca.clone()
    }

    /// `installCaOnMac`: only the flag changes, the keychain is not touched.
    pub fn install_ca_on_mac(&self) -> CaInfo {
        let mut state = self.state();
        state.ca.trusted_on_mac = true;
        state.ca.clone()
    }

    pub fn system_proxy_enabled(&self) -> bool {
        self.state().system_proxy
    }

    /// `setSystemProxy`: a flag only, macOS network settings are not touched.
    pub fn set_system_proxy(&self, enabled: bool) {
        self.state().system_proxy = enabled;
    }

    pub fn android_devices(&self) -> Vec<AndroidDevice> {
        self.state().android.clone()
    }

    /// `setAndroidProxy`: the proxy of the fake emulator follows the proxy's port.
    pub fn set_android_proxy(&self, serial: &str, enabled: bool, port: u16) -> Vec<AndroidDevice> {
        let mut state = self.state();
        for device in state.android.iter_mut().filter(|d| d.serial == serial) {
            device.proxy = if enabled {
                format!("localhost:{port}")
            } else {
                String::new()
            };
        }
        state.android.clone()
    }

    pub fn install_ca_on_android(&self) -> String {
        "/sdcard/Download/reroute-ca.crt".into()
    }

    pub fn ios_simulators(&self) -> Vec<IosSimulator> {
        vec![IosSimulator {
            udid: "A1B2C3D4-0000-1111-2222-333344445555".into(),
            name: "iPhone 17 Pro".into(),
            runtime: "iOS 27.0".into(),
        }]
    }

    pub fn read_text_file(&self, path: &str) -> Result<String, String> {
        self.state()
            .files
            .get(path)
            .cloned()
            .ok_or_else(|| format!("File not found: {path}"))
    }

    /// One beat of the live traffic: perhaps a trace line, then a pending request.
    /// Returns the events and the id of the request to finish after 150 to 750 ms. `None`
    /// while capture is off. `tick` counts the trace lines' turns: every third time one
    /// comes just before the request, as from code that logs and then calls.
    pub fn begin_live(&self, now: u64, tick: &mut u64) -> Option<(Vec<FlowEvent>, u64)> {
        let mut state = self.state();
        if !state.capturing {
            return None;
        }
        let mut events = Vec::new();
        if state.accept_trace_lines {
            // The counter only moves while lines are accepted, as `tick++` after `&&`.
            let turn = *tick;
            *tick += 1;
            if turn.is_multiple_of(3) {
                events.push(FlowEvent::TraceLines {
                    lines: vec![state.make_trace_line(now)],
                });
            }
        }
        let pending = state.make_flow(now, false);
        let id = pending.id;
        events.push(FlowEvent::Upsert {
            flows: vec![pending],
        });
        Some((events, id))
    }

    /// The answer to a pending request; `None` if it was cleared meanwhile. As in the
    /// original, a live image answers with a size of 0 (the seed says 48211).
    pub fn finish_live(&self, id: u64, now: u64) -> Option<FlowEvent> {
        let mut state = self.state();
        let current = state.flows.get(&id)?.clone();
        let t = &TEMPLATES[*state.templates.get(&id)?];
        let done = FlowSummary {
            status: Some(t.status),
            state: FlowState::Completed,
            duration_ms: Some(now.saturating_sub(current.started_at)),
            response_size: Some(response_text(t, id).map_or(0, |text| text.len() as u64)),
            response_content_type: t.content_type.map(String::from),
            ..current
        };
        state.flows.insert(id, done.clone());
        Some(FlowEvent::Upsert { flows: vec![done] })
    }

    /// Starts the live traffic on tokio (a pending request every 1.4 s, answered after
    /// 150 to 750 ms) unless the mock is quiet. Spawned on `runtime` (the caller's tokio handle).
    pub fn start_live(self: &std::sync::Arc<Self>, runtime: &tokio::runtime::Handle) {
        if self.options.quiet {
            return;
        }
        let mock = self.clone();
        runtime.spawn(async move {
            let mut tick = 0;
            let mut rng = Rng::new(now_ms());
            loop {
                tokio::time::sleep(Duration::from_millis(1400)).await;
                let Some((events, id)) = mock.begin_live(now_ms(), &mut tick) else {
                    continue;
                };
                mock.emit(events);
                let delay = 150.0 + rng.unit() * 600.0;
                let mock = mock.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(delay as u64)).await;
                    if let Some(event) = mock.finish_live(id, now_ms()) {
                        mock.emit(vec![event]);
                    }
                });
            }
        });
    }

    // ---------------------------------------------------------------- updates

    pub fn get_update_prefs(&self) -> UpdatePrefs {
        self.state().update_prefs.clone()
    }

    /// As the app: an empty address goes back to the built-in one.
    pub fn save_update_prefs(&self, next: UpdatePrefs) -> Result<UpdatePrefs, String> {
        let endpoint = next.endpoint.trim();
        if !endpoint.is_empty() && !has_http_scheme(endpoint) {
            return Err(format!(
                "The update server address must start with http:// or https://: {endpoint}"
            ));
        }
        let prefs = UpdatePrefs {
            endpoint: if endpoint.is_empty() {
                DEFAULT_UPDATE_ENDPOINT.to_string()
            } else {
                endpoint.to_string()
            },
            auto_check: next.auto_check,
        };
        self.state().update_prefs = prefs.clone();
        Ok(prefs)
    }

    /// The answer of the pretend update server. The caller waits 500 ms first, as the
    /// original did (`CHECK_DELAY`).
    pub fn check_for_update(&self, endpoint: &str) -> Result<UpdateCheck, String> {
        if endpoint.trim().is_empty() {
            return Err("No update server is configured".into());
        }
        let host = url::Url::parse(endpoint)
            .map(|url| host_of(&url))
            .map_err(|_| format!("The update server address is not a valid URL: {endpoint}"))?;
        let mode = self.options.update;
        if mode == UpdateMode::Error {
            return Err(format!(
                "Could not connect to {host}: Connection refused (os error 61)"
            ));
        }
        let up_to_date = mode == UpdateMode::None;
        let version = if up_to_date {
            MOCK_VERSION
        } else {
            MOCK_LATEST_VERSION
        };
        let file_name = format!("Reroute-{version}-arm64.zip");
        Ok(UpdateCheck {
            current_version: MOCK_VERSION.into(),
            latest_version: Some(version.into()),
            update_available: !up_to_date,
            published_at: Some("2026-11-23".into()),
            changelog: if up_to_date {
                Vec::new()
            } else {
                mock_changelog()
            },
            arch: "arm64".into(),
            download: (mode != UpdateMode::NoArch).then(|| UpdateDownload {
                url: format!("https://files.example.com/reroute/{file_name}"),
                file_name,
                size: Some(8_327_434),
                sha256: Some(
                    "9f2c7a1e5b3d48c6a0e4f7b2d1c3958e6a7b0c4d2e1f3a5b7c9d0e2f4a6b8c1d".into(),
                ),
            }),
        })
    }

    /// The path a download is saved to, or why it failed. The caller waits 1.2 s first
    /// (`DOWNLOAD_DELAY`).
    pub fn download_update(&self, download: &UpdateDownload) -> Result<String, String> {
        if self.options.update == UpdateMode::BadZip {
            let host = url::Url::parse(&download.url)
                .map(|url| host_of(&url))
                .unwrap_or_default();
            return Err(format!("The downloaded file does not match the checksum {host} announced, so it was not kept. It may be damaged or may have been changed on the way."));
        }
        // Like the app: a second download does not replace the first.
        let mut state = self.state();
        let copy = state.update_downloads;
        state.update_downloads += 1;
        let name = if copy == 0 {
            download.file_name.clone()
        } else {
            let stem = download
                .file_name
                .strip_suffix(".zip")
                .unwrap_or(&download.file_name);
            format!("{stem} ({copy}).zip")
        };
        Ok(format!("/Users/me/Downloads/{name}"))
    }
}

/// `/^https?:\/\/[^/]/i`.
fn has_http_scheme(endpoint: &str) -> bool {
    let lower = endpoint.to_ascii_lowercase();
    ["http://", "https://"]
        .iter()
        .find_map(|scheme| lower.strip_prefix(scheme))
        .is_some_and(|rest| rest.chars().next().is_some_and(|c| c != '/'))
}

/// Two versions ahead of the mock app, so the dialog shows a change log with more than
/// one entry.
fn mock_changelog() -> Vec<ChangelogEntry> {
    vec![
        ChangelogEntry {
            version: "1.2.0".into(),
            date: Some("2026-11-23".into()),
            changes: vec![
                "Updates: the app tells you when a newer version is out and downloads it for you."
                    .into(),
                "Mock: a mock can now answer with a different file per HTTP method.".into(),
                "Fixed: an exposed port with an IPv6 remote host could not be saved.".into(),
            ],
        },
        ChangelogEntry {
            version: "1.1.1".into(),
            date: Some("2026-11-23".into()),
            changes: vec!["Fixed: the flow table kept its scroll position after Clear.".into()],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    fn mock(seed: usize) -> Mock {
        Mock::new(
            MockOptions {
                seed,
                ..MockOptions::default()
            },
            NOW,
        )
    }

    fn flows_of(mock: &Mock) -> Vec<FlowSummary> {
        let state = mock.state();
        state
            .flow_order
            .iter()
            .map(|id| state.flows[id].clone())
            .collect()
    }

    /// An id whose template is the given one: `(id * 7) % 20`.
    fn id_of(template: usize) -> u64 {
        (1..200u64)
            .find(|id| (*id as usize * 7) % 20 == template)
            .unwrap()
    }

    fn args(list: &[&str]) -> Option<MockOptions> {
        MockOptions::from_args(list.iter().copied())
    }

    #[test]
    fn without_the_flag_there_is_no_mock() {
        assert_eq!(args(&[]), None);
        assert_eq!(args(&["--seed", "10"]), None);
        assert_eq!(args(&["--help"]), None);
    }

    #[test]
    fn the_flags_are_the_url_parameters() {
        assert_eq!(
            args(&["--mock"]),
            Some(MockOptions {
                seed: 40,
                quiet: false,
                update: UpdateMode::Newer
            })
        );
        assert_eq!(
            args(&["--mock", "--seed", "10000", "--quiet"])
                .unwrap()
                .seed,
            10000
        );
        assert!(args(&["--mock", "--seed=5", "--quiet"]).unwrap().quiet);
        assert_eq!(args(&["--mock", "--seed=5"]).unwrap().seed, 5);
        assert_eq!(
            args(&["--mock", "--update", "none"]).unwrap().update,
            UpdateMode::None
        );
        assert_eq!(
            args(&["--mock", "--update=error"]).unwrap().update,
            UpdateMode::Error
        );
        assert_eq!(
            args(&["--mock", "--update=noarch"]).unwrap().update,
            UpdateMode::NoArch
        );
        assert_eq!(
            args(&["--mock", "--update=badzip"]).unwrap().update,
            UpdateMode::BadZip
        );
        // Any other value is a newer version, as in the original.
        assert_eq!(
            args(&["--mock", "--update=whatever"]).unwrap().update,
            UpdateMode::Newer
        );
        // A seed that is not a number runs no loop (Number('abc') is NaN).
        assert_eq!(args(&["--mock", "--seed=abc"]).unwrap().seed, 0);
        // A flag that follows is not the value.
        let options = args(&["--mock", "--seed", "--quiet"]).unwrap();
        assert!(options.quiet);
        assert_eq!(options.seed, 0);
        // Unknown flags are ignored.
        assert_eq!(
            args(&["--mock", "--other"]).unwrap(),
            MockOptions::default()
        );
    }

    #[test]
    fn the_seed_is_forty_flows_with_a_trace_line_before_every_sixth() {
        let mock = mock(40);
        let state = mock.state();
        // i = 2, 8, 14, ... 38: seven lines.
        assert_eq!(state.flows.len(), 40);
        assert_eq!(state.trace_lines.len(), 7);
        assert_eq!(state.next_id, 48);
        // The first line comes before the third flow and shares its counter: flows 1, 2,
        // then line 3, then flow 4.
        assert!(state.flows.contains_key(&1) && state.flows.contains_key(&2));
        assert!(state.trace_lines.contains_key(&3));
        assert!(state.flows.contains_key(&4));
        assert_eq!(state.trace_lines[&3].time, NOW - (40 - 2) * 900 - 300);
        assert_eq!(state.flows[&1].started_at, NOW - 40 * 900);
        assert_eq!(state.flows[&4].started_at, NOW - 38 * 900);
        assert_eq!(
            state
                .flows
                .values()
                .filter(|f| f.state != FlowState::Completed)
                .count(),
            0
        );
    }

    #[test]
    fn seed_zero_makes_nothing_and_a_large_seed_makes_that_many() {
        assert!(mock(0).state().flows.is_empty());
        assert_eq!(mock(1000).state().flows.len(), 1000);
    }

    #[test]
    fn the_first_event_replays_what_was_seeded() {
        let mock = mock(10);
        let batch = mock.events().try_recv().unwrap();
        assert_eq!(batch.len(), 2);
        match (&batch[0], &batch[1]) {
            (FlowEvent::Upsert { flows }, FlowEvent::TraceLines { lines }) => {
                assert_eq!(flows.len(), 10);
                assert_eq!(lines.len(), 2);
                assert!(flows.windows(2).all(|pair| pair[0].id < pair[1].id));
            }
            other => panic!("unexpected replay: {other:?}"),
        }
    }

    #[test]
    fn a_flow_takes_its_template_from_its_id() {
        let mock = mock(3);
        let flows = flows_of(&mock);
        // ids 1, 2, 4 (3 is a trace line): templates 7, 14, 8.
        let urls: Vec<&str> = flows.iter().map(|f| f.url.as_str()).collect();
        assert_eq!(
            urls,
            [TEMPLATES[7].url, TEMPLATES[14].url, TEMPLATES[8].url]
        );
        let banner = &flows[0];
        assert_eq!(banner.method, "GET");
        assert_eq!(banner.scheme, "https");
        assert_eq!(banner.host, "static.shop.example.com");
        assert_eq!(banner.path, "/images/banner-1280.webp");
        assert_eq!(banner.client, "adb");
        assert_eq!(banner.client_addr, "127.0.0.1:50001");
        assert_eq!(banner.status, Some(200));
        assert_eq!(banner.state, FlowState::Completed);
        assert_eq!(banner.duration_ms, Some(30 + 37));
        assert_eq!(banner.request_size, 0);
        assert_eq!(banner.response_size, Some(48211));
        assert_eq!(banner.response_content_type.as_deref(), Some("image/webp"));
        assert_eq!(banner.http_version, "HTTP/2");
        assert_eq!(banner.source, FlowSource::Proxy);
        assert!(banner.tags.is_empty());
        // Template 14 came in through exposed port 4000.
        let exposed = &flows[1];
        assert_eq!(exposed.source, FlowSource::Exposed);
        assert_eq!(exposed.tags, [FlowTag::Expose]);
        assert_eq!(exposed.rule_ids, ["mock-expose-4000"]);
        // Template 8 posts JSON with no response body.
        let tracker = &flows[2];
        assert_eq!(tracker.method, "POST");
        assert_eq!(tracker.status, Some(204));
        assert_eq!(
            tracker.request_content_type.as_deref(),
            Some("application/json")
        );
        assert_eq!(
            tracker.request_size,
            r#"{"device_id":"e399f5bccaa9bec7","push_enabled":true}"#.len() as u64
        );
        assert_eq!(tracker.response_size, Some(0));
        assert_eq!(tracker.response_content_type, None);
    }

    #[test]
    fn a_phone_on_an_address_is_named_by_it() {
        let mock = mock(40);
        let phone = flows_of(&mock)
            .into_iter()
            .find(|f| f.client == "192.168.1.44")
            .unwrap();
        assert!(phone.client_addr.starts_with("192.168.1.44:"));
        assert_eq!(phone.tags, [FlowTag::Expose, FlowTag::Script]);
        assert_eq!(phone.rule_ids, ["mock-expose-8888", "mock-script-cart"]);
    }

    #[test]
    fn tags_follow_the_sample_rules_in_the_engines_order() {
        let mock = mock(40);
        let flows = flows_of(&mock);
        let info = flows
            .iter()
            .find(|f| f.url.contains("application/info"))
            .unwrap();
        assert_eq!(info.tags, [FlowTag::Mock]);
        assert_eq!(info.rule_ids, ["mock-app-info"]);
        let search = flows
            .iter()
            .find(|f| f.url.contains("/v1/search/"))
            .unwrap();
        assert_eq!(search.tags, [FlowTag::Redirect]);
        assert_eq!(search.rule_ids, ["mock-redirect-search"]);
    }

    #[test]
    fn a_disabled_tool_or_rule_touches_nothing_and_a_mock_beats_a_redirect() {
        let mock = mock(0);
        let make = |template: usize| {
            mock.state().next_id = id_of(template);
            mock.state().make_flow(NOW, true)
        };
        // Template 5 is the search request, matched by the redirect alone.
        assert_eq!(make(5).tags, [FlowTag::Redirect]);
        mock.state().rules.redirects_enabled = false;
        assert!(make(5).tags.is_empty());
        // With a mock matching the same URL as the redirect, the redirect is skipped.
        {
            let mut state = mock.state();
            state.rules.redirects_enabled = true;
            state.rules.mocks[0].matcher.url = "https://api.shop.example.com/v1/search/*".into();
        }
        let both = make(5);
        assert_eq!(
            (both.tags, both.rule_ids),
            (vec![FlowTag::Mock], vec!["mock-app-info".to_string()])
        );
        // A disabled mock tool lets the redirect through again.
        mock.state().rules.mocks_enabled = false;
        assert_eq!(make(5).tags, [FlowTag::Redirect]);
        // A rule for a missing exposed port is named "gone".
        mock.state().rules.exposed_ports.clear();
        assert_eq!(make(14).rule_ids, ["gone"]);
    }

    #[test]
    fn a_pending_flow_has_no_answer_yet() {
        let mock = mock(0);
        let flow = mock.state().make_flow(NOW, false);
        assert_eq!(flow.state, FlowState::Pending);
        assert_eq!(
            (
                flow.status,
                flow.duration_ms,
                flow.response_size,
                flow.response_content_type
            ),
            (None, None, None, None)
        );
        let detail = mock.get_flow(flow.id).unwrap();
        assert!(detail.response_headers.is_empty());
        assert!(detail.response_body.is_none());
    }

    #[test]
    fn response_texts_follow_the_content_type() {
        let find = |kind: &str, status: u16| Template {
            content_type: Some(Box::leak(kind.to_string().into_boxed_str())),
            status,
            ..template("x", "GET", "https://a.test/", status, None, None, None)
        };
        assert_eq!(
            response_text(&find("text/html", 301), 1)
                .unwrap()
                .lines()
                .next(),
            Some("<!doctype html>")
        );
        assert_eq!(
            response_text(&find("text/plain", 500), 1).as_deref(),
            Some("Internal Server Error")
        );
        assert_eq!(response_text(&find("text/css", 304), 1), None);
        assert_eq!(
            response_text(&find("application/json", 404), 7).as_deref(),
            Some(r#"{"status":404,"error":"Not found","trace_id":"mock-7"}"#)
        );
        assert_eq!(response_text(&find("image/webp", 200), 1), None);
        assert!(response_text(&find("application/xml", 200), 1)
            .unwrap()
            .starts_with("<?xml"));
        assert!(response_text(&find("application/javascript", 200), 1)
            .unwrap()
            .starts_with("export function"));
        assert!(response_text(&find("text/css", 200), 1)
            .unwrap()
            .starts_with("body {"));
        let none = Template {
            content_type: None,
            ..template("x", "GET", "https://a.test/", 200, None, None, None)
        };
        assert_eq!(response_text(&none, 1), None);
    }

    #[test]
    fn the_sample_json_is_what_the_original_stringified() {
        let text = sample_json(3);
        let value: Value = serde_json::from_str(&text).unwrap();
        // 6 + 3 % 5 products.
        assert_eq!(value["data"]["products"].as_array().unwrap().len(), 9);
        assert!(text.starts_with(r#"{"status":200,"data":{"pager":{"current_page":1,"total_pages":12},"products":[{"id":300,"title":"Sample product 1","status":"out_of_stock","order_limit":5,"rating":{"rate":83,"count":12},"properties":{"is_ship_by_seller":true,"has_similar_variants":true},"price":{"selling_price":125000,"discount_percent":0},"badges":["fast_delivery"]},{"id":301,"#));
        assert_eq!(
            value["data"]["products"][1]["badges"],
            json!(["fast_delivery", "official"])
        );
        assert_eq!(value["data"]["products"][1]["price"]["discount_percent"], 7);
    }

    #[test]
    fn a_request_body_depends_on_the_url_and_type() {
        let graphql = &TEMPLATES[13];
        assert_eq!(
            request_text(graphql).unwrap(),
            r#"{"operationName":"Home","query":"query Home { viewer { id name } }","variables":{}}"#
        );
        assert_eq!(
            request_text(&TEMPLATES[3]).unwrap(),
            "token=abc123&platform=android&version=3204"
        );
        assert_eq!(request_text(&TEMPLATES[0]), None);
    }

    #[test]
    fn a_detail_has_headers_bodies_and_the_exposed_url() {
        let mock = mock(0);
        // Id 13 is template 91 % 20 = 11? Pick ids by template instead.
        let id_of = |template: usize| {
            (1..200u64)
                .find(|id| (*id as usize * 7) % 20 == template)
                .unwrap()
        };
        mock.state().next_id = id_of(15);
        let flow = mock.state().make_flow(NOW, true);
        let detail = mock.get_flow(flow.id).unwrap();
        assert_eq!(
            detail.requested_url.as_deref(),
            Some("http://192.168.1.20:8888/https://api.shop.example.com/v1/cart/")
        );
        assert_eq!(detail.status_text.as_deref(), Some("OK"));
        let names: Vec<&str> = detail
            .request_headers
            .iter()
            .map(|h| h.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "host",
                "client",
                "applicationversion",
                "accept",
                "accept-encoding",
                "authorization",
                "cookie",
                "user-agent"
            ]
        );
        assert_eq!(detail.request_headers[0].value, "api.shop.example.com");
        let names: Vec<&str> = detail
            .response_headers
            .iter()
            .map(|h| h.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "content-type",
                "date",
                "server",
                "cache-control",
                "set-cookie",
                "x-request-id"
            ]
        );
        assert_eq!(detail.response_headers[1].value, utc_string(NOW));
        assert_eq!(
            detail.response_headers[5].value,
            format!("mock-{}", flow.id)
        );
        let body = detail.response_body.unwrap();
        assert_eq!(body.size, body.text.as_ref().unwrap().len() as u64);
        assert_eq!(detail.upstream_url, None);

        // A POST adds its content type; a 404 is "Not Found"; an image has base64.
        mock.state().next_id = id_of(2);
        let post = mock.state().make_flow(NOW, true);
        let detail = mock.get_flow(post.id).unwrap();
        assert_eq!(
            detail.request_headers.last().unwrap().value,
            "application/json"
        );
        assert!(detail
            .request_body
            .unwrap()
            .text
            .unwrap()
            .contains("push_enabled"));
        mock.state().next_id = id_of(16);
        let missing = mock.state().make_flow(NOW, true);
        assert_eq!(
            mock.get_flow(missing.id).unwrap().status_text.as_deref(),
            Some("Not Found")
        );
        mock.state().next_id = id_of(7);
        let image = mock.state().make_flow(NOW, true);
        let body = mock.get_flow(image.id).unwrap().response_body.unwrap();
        assert_eq!((body.text, body.size), (None, 48211));
        assert!(body.base64.unwrap().starts_with("UklGR"));
        assert!(mock.get_flow(9999).is_none());
    }

    #[test]
    fn a_redirected_flow_reports_where_it_went() {
        let mock = mock(0);
        let id = id_of(5);
        mock.state().next_id = id;
        let flow = mock.state().make_flow(NOW, true);
        let detail = mock.get_flow(flow.id).unwrap();
        assert_eq!(detail.upstream_url.as_deref(), Some("http://localhost:3000/v1/search/?page=1&discount%5Bmin%5D=1&has_ship_by_seller=1&sort=4"));
    }

    #[test]
    fn the_date_header_is_toutcstring() {
        // Sunday, 15 January 2023 10:20:30 UTC.
        assert_eq!(
            utc_string(1_673_778_030_000),
            "Sun, 15 Jan 2023 10:20:30 GMT"
        );
    }

    #[test]
    fn live_traffic_adds_a_pending_flow_and_then_answers_it() {
        let mock = mock(0);
        let mut tick = 0;
        let (events, id) = mock.begin_live(NOW, &mut tick).unwrap();
        // The first turn brings a trace line before the request.
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], FlowEvent::TraceLines { .. }));
        let FlowEvent::Upsert { flows } = &events[1] else {
            panic!()
        };
        assert_eq!((flows[0].id, flows[0].state), (id, FlowState::Pending));
        assert_eq!(id, 2);
        // The second and third turns have none; the fourth does again.
        assert_eq!(mock.begin_live(NOW, &mut tick).unwrap().0.len(), 1);
        assert_eq!(mock.begin_live(NOW, &mut tick).unwrap().0.len(), 1);
        assert_eq!(mock.begin_live(NOW, &mut tick).unwrap().0.len(), 2);

        let FlowEvent::Upsert { flows } = mock.finish_live(id, NOW + 321).unwrap() else {
            panic!()
        };
        let done = &flows[0];
        let t = &TEMPLATES[(id as usize * 7) % TEMPLATES.len()];
        assert_eq!(
            (done.state, done.status, done.duration_ms),
            (FlowState::Completed, Some(t.status), Some(321))
        );
        assert_eq!(mock.state().flows[&id].state, FlowState::Completed);
    }

    #[test]
    fn live_traffic_pauses_with_capture_and_skips_lines_when_they_are_off() {
        let mock = mock(0);
        let mut tick = 0;
        mock.set_capturing(false);
        assert!(mock.begin_live(NOW, &mut tick).is_none());
        assert_eq!(tick, 0);
        mock.set_capturing(true);
        mock.set_accept_trace_lines(false);
        let (events, _) = mock.begin_live(NOW, &mut tick).unwrap();
        assert_eq!(events.len(), 1);
        // The counter did not move, so the next accepted turn is still the first.
        assert_eq!(tick, 0);
    }

    #[test]
    fn a_flow_cleared_before_its_answer_stays_gone() {
        let mock = mock(0);
        let mut tick = 0;
        let (_, id) = mock.begin_live(NOW, &mut tick).unwrap();
        mock.clear(Some(vec![id]));
        assert!(mock.finish_live(id, NOW + 10).is_none());
        assert!(mock.get_flow(id).is_none());
    }

    #[test]
    fn a_live_image_answers_with_size_zero_as_the_original_did() {
        let mock = mock(0);
        let id = id_of(7);
        mock.state().next_id = id;
        let pending = mock.state().make_flow(NOW, false);
        let FlowEvent::Upsert { flows } = mock.finish_live(pending.id, NOW + 5).unwrap() else {
            panic!()
        };
        assert_eq!(flows[0].response_size, Some(0));
    }

    #[test]
    fn clearing_everything_or_some_is_announced() {
        let mock = mock(5);
        let _ = mock.events().try_recv();
        mock.clear(Some(vec![1, 2]));
        assert_eq!(mock.state().flows.len(), 3);
        assert!(
            matches!(&mock.events().try_recv().unwrap()[0], FlowEvent::Removed { ids } if ids == &[1, 2])
        );
        mock.clear(None);
        assert!(mock.state().flows.is_empty() && mock.state().trace_lines.is_empty());
        assert!(matches!(
            mock.events().try_recv().unwrap()[0],
            FlowEvent::Cleared
        ));
        // Nothing was replayed again, and the ids keep counting.
        assert!(mock.events().try_recv().is_err());
    }

    #[test]
    fn search_looks_where_the_scope_says() {
        let mock = mock(40);
        assert!(mock.search("   ", SearchScope::Any).is_empty());
        let by = |query: &str, scope| mock.search(query, scope).len();
        // Every flow carries the mock's cookie in its request headers, none in a body.
        assert_eq!(by("ab_bucket", SearchScope::RequestHeader), 40);
        assert_eq!(by("AB_BUCKET", SearchScope::Any), 40);
        assert_eq!(by("ab_bucket", SearchScope::ResponseHeader), 0);
        assert_eq!(by("ab_bucket", SearchScope::RequestBody), 0);
        // "mock-1" is also the start of mock-10 to mock-19 and mock-1x of the later ids.
        let expected = mock
            .state()
            .flow_order
            .iter()
            .filter(|id| id.to_string().starts_with('1'))
            .count();
        assert_eq!(
            by("x-request-id: mock-1", SearchScope::ResponseHeader),
            expected
        );
        assert!(by("card_declined", SearchScope::ResponseBody) == 0);
        assert!(by("sample product 1", SearchScope::ResponseBody) > 0);
        assert_eq!(by("sample product 1", SearchScope::RequestBody), 0);
        assert!(by("push_enabled", SearchScope::RequestBody) > 0);
        assert!(by("banner-1280", SearchScope::Any) > 0);
        // The ids come back in order.
        let ids = mock.search("sample product", SearchScope::Any);
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn the_sample_mock_file_can_be_opened_and_others_cannot() {
        let mock = mock(0);
        assert!(mock
            .read_text_file(SAMPLE_MOCK_PATH)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\nContent-Type: application/json"));
        assert_eq!(
            mock.read_text_file("/nope").unwrap_err(),
            "File not found: /nope"
        );
    }

    #[test]
    fn the_default_rules_are_the_originals() {
        let rules = default_rules();
        assert_eq!(
            (
                rules.mocks.len(),
                rules.redirects.len(),
                rules.exposed_ports.len(),
                rules.scripts.len()
            ),
            (1, 1, 2, 1)
        );
        assert_eq!(rules.mocks[0].id, "mock-app-info");
        assert_eq!(rules.mocks[0].matcher.method, "GET");
        assert_eq!(rules.redirects[0].to_port, Some(3000));
        assert_eq!(rules.redirects[0].to_host, "localhost");
        assert_eq!(rules.exposed_ports[0].local_port, 4000);
        assert_eq!(rules.exposed_ports[0].remote_host, "stage.example.com");
        assert!(rules.exposed_ports[1].any_domain && rules.exposed_ports[1].paired_only);
        assert!(rules.scripts[0].run_on_response && !rules.scripts[0].run_on_request);
        assert!(rules.scripts[0]
            .code
            .starts_with("async function onResponse"));
    }

    #[test]
    fn the_scratch_folder_starts_with_the_rules_and_a_paired_phone() {
        let dir = std::env::temp_dir().join(format!("reroute-mock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut rng = Rng::new(7);
        prepare_data_dir(&dir, NOW, &mut rng).unwrap();
        assert_eq!(reroute_host::files::load_rules(&dir), default_rules());
        let devices = reroute_host::files::load_devices(&dir);
        assert_eq!(devices.token.len(), 22);
        assert_eq!(devices.devices.len(), 1);
        assert_eq!(devices.devices[0].name, "Pixel 8");
        assert_eq!(devices.devices[0].paired_at, NOW - 42 * 60_000);
        // Rules the preview saved are kept; the phone is fresh on every run.
        let mut rules = default_rules();
        rules.mocks.clear();
        reroute_host::files::save_json(&dir.join("rules.json"), &rules).unwrap();
        prepare_data_dir(&dir, NOW, &mut rng).unwrap();
        assert!(reroute_host::files::load_rules(&dir).mocks.is_empty());
        let again = reroute_host::files::load_devices(&dir);
        assert_eq!(again.devices.len(), 1);
        assert_ne!(again.token, devices.token);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_token_is_twenty_two_characters_of_base_36() {
        let mut rng = Rng::new(1);
        for _ in 0..20 {
            let token = mock_token(&mut rng);
            assert_eq!(token.len(), 22);
            assert!(token
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()));
        }
        assert_eq!(to_base36(255), "73");
        assert_eq!(format!("{:0>2}", to_base36(5)), "05");
    }

    #[test]
    fn the_random_unit_stays_below_one() {
        let mut rng = Rng::new(42);
        assert!((0..1000)
            .map(|_| rng.unit())
            .all(|x| (0.0..1.0).contains(&x)));
    }

    // ---------------------------------------------------------------- updates

    fn with_update(update: UpdateMode) -> Mock {
        Mock::new(
            MockOptions {
                seed: 0,
                quiet: true,
                update,
            },
            NOW,
        )
    }

    #[test]
    fn the_default_check_offers_a_newer_version_with_a_change_log() {
        let check = with_update(UpdateMode::Newer)
            .check_for_update(DEFAULT_UPDATE_ENDPOINT)
            .unwrap();
        assert_eq!(check.current_version, "1.1.0");
        assert_eq!(check.latest_version.as_deref(), Some("1.2.0"));
        assert!(check.update_available);
        assert_eq!(check.published_at.as_deref(), Some("2026-11-23"));
        assert_eq!(check.changelog.len(), 2);
        assert_eq!(check.changelog[0].changes.len(), 3);
        assert_eq!(check.arch, "arm64");
        let download = check.download.unwrap();
        assert_eq!(download.file_name, "Reroute-1.2.0-arm64.zip");
        assert_eq!(
            download.url,
            "https://files.example.com/reroute/Reroute-1.2.0-arm64.zip"
        );
        assert_eq!(download.size, Some(8_327_434));
        assert_eq!(download.sha256.as_deref().map(str::len), Some(64));
    }

    #[test]
    fn none_means_up_to_date() {
        let check = with_update(UpdateMode::None)
            .check_for_update(DEFAULT_UPDATE_ENDPOINT)
            .unwrap();
        assert!(!check.update_available);
        assert_eq!(check.latest_version.as_deref(), Some("1.1.0"));
        assert!(check.changelog.is_empty());
        assert_eq!(check.download.unwrap().file_name, "Reroute-1.1.0-arm64.zip");
    }

    #[test]
    fn error_fails_the_check_naming_the_host() {
        let error = with_update(UpdateMode::Error)
            .check_for_update("https://updates.test:8443/latest")
            .unwrap_err();
        assert_eq!(
            error,
            "Could not connect to updates.test:8443: Connection refused (os error 61)"
        );
    }

    #[test]
    fn noarch_leaves_out_the_zip() {
        let check = with_update(UpdateMode::NoArch)
            .check_for_update(DEFAULT_UPDATE_ENDPOINT)
            .unwrap();
        assert!(check.update_available);
        assert!(check.download.is_none());
    }

    #[test]
    fn an_empty_or_unreadable_endpoint_is_refused_before_anything_else() {
        let mock = with_update(UpdateMode::Error);
        assert_eq!(
            mock.check_for_update("  ").unwrap_err(),
            "No update server is configured"
        );
        assert_eq!(
            mock.check_for_update("not a url").unwrap_err(),
            "The update server address is not a valid URL: not a url"
        );
    }

    #[test]
    fn badzip_fails_the_download_and_others_save_without_overwriting() {
        let download = UpdateDownload {
            url: "https://files.example.com/reroute/Reroute-1.2.0-arm64.zip".into(),
            file_name: "Reroute-1.2.0-arm64.zip".into(),
            size: None,
            sha256: None,
        };
        let bad = with_update(UpdateMode::BadZip)
            .download_update(&download)
            .unwrap_err();
        assert_eq!(bad, "The downloaded file does not match the checksum files.example.com announced, so it was not kept. It may be damaged or may have been changed on the way.");
        let mock = with_update(UpdateMode::Newer);
        assert_eq!(
            mock.download_update(&download).unwrap(),
            "/Users/me/Downloads/Reroute-1.2.0-arm64.zip"
        );
        assert_eq!(
            mock.download_update(&download).unwrap(),
            "/Users/me/Downloads/Reroute-1.2.0-arm64 (1).zip"
        );
        assert_eq!(
            mock.download_update(&download).unwrap(),
            "/Users/me/Downloads/Reroute-1.2.0-arm64 (2).zip"
        );
    }

    #[test]
    fn the_update_prefs_are_validated_and_an_empty_address_resets() {
        let mock = with_update(UpdateMode::Newer);
        assert_eq!(
            mock.get_update_prefs(),
            UpdatePrefs {
                endpoint: DEFAULT_UPDATE_ENDPOINT.into(),
                auto_check: true
            }
        );
        let saved = mock
            .save_update_prefs(UpdatePrefs {
                endpoint: " https://u.test/latest ".into(),
                auto_check: false,
            })
            .unwrap();
        assert_eq!(
            saved,
            UpdatePrefs {
                endpoint: "https://u.test/latest".into(),
                auto_check: false
            }
        );
        assert_eq!(mock.get_update_prefs(), saved);
        let error = mock
            .save_update_prefs(UpdatePrefs {
                endpoint: "ftp://u.test".into(),
                auto_check: true,
            })
            .unwrap_err();
        assert_eq!(
            error,
            "The update server address must start with http:// or https://: ftp://u.test"
        );
        assert!(mock
            .save_update_prefs(UpdatePrefs {
                endpoint: "https:///".into(),
                auto_check: true
            })
            .is_err());
        assert!(mock
            .save_update_prefs(UpdatePrefs {
                endpoint: "HTTP://u.test".into(),
                auto_check: true
            })
            .is_ok());
        let reset = mock
            .save_update_prefs(UpdatePrefs {
                endpoint: "".into(),
                auto_check: true,
            })
            .unwrap();
        assert_eq!(reset.endpoint, DEFAULT_UPDATE_ENDPOINT);
    }

    #[test]
    fn the_seed_reads_numbers_as_javascript_does() {
        let seed = |text: &str| args(&["--mock", &format!("--seed={text}")]).unwrap().seed;
        assert_eq!(seed("1e3"), 1000);
        assert_eq!(seed("10.5"), 11);
        assert_eq!(seed("0x10"), 16);
        assert_eq!(seed("0b11"), 3);
        assert_eq!(seed(" 7 "), 7);
        assert_eq!(seed(""), 0);
        assert_eq!(seed("-5"), 0);
        assert_eq!(seed("Infinity"), 0);
        assert_eq!(seed("NaN"), 0);
        assert_eq!(seed("12px"), 0);
    }

    #[test]
    fn quiet_is_set_by_any_value() {
        assert!(args(&["--mock", "--quiet=1"]).unwrap().quiet);
        assert!(args(&["--mock", "--quiet="]).unwrap().quiet);
    }

    #[test]
    fn a_mock_file_written_can_be_read_back() {
        let mock = mock(0);
        let path = mock.write_mock_file("rule-1", "hello".into(), "json");
        assert_eq!(
            path,
            "~/Library/Application Support/Reroute/mocks/rule-1.json"
        );
        assert_eq!(mock.read_text_file(&path).unwrap(), "hello");
    }

    #[test]
    fn flows_are_tagged_against_the_rules_last_saved() {
        let mock = mock(0);
        let mut rules = default_rules();
        rules.mocks.clear();
        mock.set_rules(rules);
        mock.state().next_id = id_of(6);
        assert!(mock.state().make_flow(NOW, true).tags.is_empty());
        // Started from loaded rules, seeded flows use them too.
        let mut none = default_rules();
        none.scripts.clear();
        none.exposed_ports.clear();
        let started = Mock::starting_from(MockOptions::default(), NOW, none, false);
        assert!(flows_of(&started)
            .iter()
            .all(|f| f.tags.iter().all(|t| *t != FlowTag::Script)));
        assert!(!started.state().accept_trace_lines);
    }

    #[test]
    fn what_would_touch_the_machine_is_a_flag_in_the_mock() {
        let mock = mock(0);
        assert!(!mock.ca_info().trusted_on_mac);
        assert!(mock.install_ca_on_mac().trusted_on_mac);
        assert!(mock.ca_info().trusted_on_mac);
        assert!(!mock.system_proxy_enabled());
        mock.set_system_proxy(true);
        assert!(mock.system_proxy_enabled());
        let devices = mock.android_devices();
        assert_eq!(
            (devices[0].serial.as_str(), devices[0].proxy.as_str()),
            ("emulator-5554", "")
        );
        assert_eq!(
            mock.set_android_proxy("emulator-5554", true, 9090)[0].proxy,
            "localhost:9090"
        );
        assert_eq!(
            mock.set_android_proxy("emulator-5554", false, 9090)[0].proxy,
            ""
        );
        assert_eq!(
            mock.install_ca_on_android(),
            "/sdcard/Download/reroute-ca.crt"
        );
        assert_eq!(mock.ios_simulators()[0].name, "iPhone 17 Pro");
    }

    #[test]
    fn the_default_rules_mock_file_reads_back_through_the_hosts_call() {
        // The Mocks screen passes the rule's target path as it is saved.
        let mock = mock(0);
        let rules = default_rules();
        let reroute_core::rules::MockTarget::File { path, .. } = &rules.mocks[0].target else {
            panic!("the sample mock answers with a file");
        };
        assert!(mock
            .read_text_file(path)
            .unwrap()
            .contains("\"minimumBuild\": 3100"));
    }

    #[test]
    fn written_mock_files_survive_a_restart_like_the_rules_that_point_at_them() {
        let dir = std::env::temp_dir().join(format!("reroute-mock-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mock-files.json");
        let first = mock(0);
        first.persist_files_in(file.clone());
        let path = first.write_mock_file("bc4c5d9efac0", "HTTP/1.1 200 OK\n".into(), "http");
        let second = mock(0);
        second.persist_files_in(file);
        assert_eq!(second.read_text_file(&path).unwrap(), "HTTP/1.1 200 OK\n");
        assert!(second.read_text_file(SAMPLE_MOCK_PATH).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------------ Persian text

    /// A mock answer in Persian, as a shop's API sends one: a product title, a price in
    /// Persian digits with the Persian thousands separator (U+066C), and a word joined by a
    /// zero-width non-joiner (U+200C), which must come back where it was.
    const PERSIAN_MOCK_FILE: &str = "HTTP/1.1 200 OK\nContent-Type: application/json; charset=utf-8\n\n{\n  \"title\": \"گوشی موبایل سامسونگ\",\n  \"price\": \"۱۲۵٬۰۰۰ تومان\",\n  \"note\": \"می\u{200c}خواهم\"\n}\n";

    #[test]
    fn a_persian_mock_file_reads_back_as_written() {
        let mock = mock(0);
        let path = mock.write_mock_file("rule-fa", PERSIAN_MOCK_FILE.into(), "http");
        let read = mock.read_text_file(&path).unwrap();
        assert_eq!(read, PERSIAN_MOCK_FILE);
        assert!(read.contains("می\u{200c}خواهم"));
    }

    #[test]
    fn persian_mock_files_survive_a_restart_as_utf8() {
        let dir =
            std::env::temp_dir().join(format!("reroute-mock-files-fa-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mock-files.json");
        let first = mock(0);
        first.persist_files_in(file.clone());
        let path = first.write_mock_file("rule-fa", PERSIAN_MOCK_FILE.into(), "http");
        // On disk the letters are UTF-8 as they are, not \u escapes or a code page's guess.
        let on_disk = std::fs::read_to_string(&file).unwrap();
        assert!(on_disk.contains("گوشی موبایل سامسونگ"));
        assert!(on_disk.contains("۱۲۵٬۰۰۰ تومان"));
        let second = mock(0);
        second.persist_files_in(file);
        assert_eq!(second.read_text_file(&path).unwrap(), PERSIAN_MOCK_FILE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_persian_body_is_sized_in_bytes_not_letters() {
        // Four letters, two bytes each in UTF-8: the size column shows what goes on the wire.
        let body = body_of(Some("سلام".into())).unwrap();
        assert_eq!(body.size, 8);
        assert_eq!(body.text.as_deref(), Some("سلام"));
        // Six Persian digits and the separator are two bytes each, the space one, ت two.
        assert_eq!(
            body_of(Some("۱۲۵٬۰۰۰ ت".into())).unwrap().size,
            2 * 7 + 1 + 2
        );
    }

    #[test]
    fn persian_queries_find_nothing_in_the_english_traffic_and_do_not_panic() {
        let mock = mock(40);
        for scope in [
            SearchScope::Any,
            SearchScope::RequestHeader,
            SearchScope::ResponseHeader,
            SearchScope::RequestBody,
            SearchScope::ResponseBody,
        ] {
            assert!(mock.search("گوشی", scope).is_empty());
            assert!(mock.search("  می\u{200c}خواهم  ", scope).is_empty());
            assert!(mock.search("۱۲۳", scope).is_empty());
        }
        // A query half Persian, half English matches only where both halves are together.
        assert!(mock
            .search("sample product گوشی", SearchScope::Any)
            .is_empty());
        assert!(!mock.search("sample product", SearchScope::Any).is_empty());
    }
}
