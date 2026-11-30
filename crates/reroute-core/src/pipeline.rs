//! The path every proxied request takes, shared by the forward proxy and the exposed ports:
//! record it, run scripts, apply mocks and redirects, forward upstream, record the response.

use crate::body::{
    collect_capped, collect_limited, empty_body, full_body, BodyEnd, Collected, ProxyBody, TeeBody,
    DEFAULT_BODY_CAP,
};
use crate::client_info::ClientNames;
use crate::devices::DeviceAccess;
use crate::flow::{
    decode_content, CapturedBody, Flow, FlowSource, FlowState, FlowSummary, FlowTag, Header,
};
use crate::kv::KvStore;
use crate::rules::path_target::{self, parse_host_spec};
use crate::rules::redirect::Target;
use crate::rules::{mock, redirect, CompiledRules, ExposedPort, Route, Rules, ScriptRule};
use crate::script::{self, BodyKind, Phase, ScriptConsole, SharedStateWarnings};
use crate::store::FlowStore;
use crate::trace::{self, MAX_TRACE_BODY};
use crate::upstream::UpstreamClient;
use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Body;
use hyper::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, ACCESS_CONTROL_ALLOW_HEADERS,
    ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_MAX_AGE,
    ACCESS_CONTROL_REQUEST_HEADERS, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE,
    COOKIE, HOST, LOCATION, SET_COOKIE,
};
use hyper::http::request::Parts;
use hyper::{Method, Request, Response, StatusCode, Version};
use regex::Regex;
use serde_json::{json, Value};
use std::error::Error as StdError;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Host name that always resolves to the proxy's own pages when requested through it.
/// On an exposed port the same pages sit under `/reroute.gate/`.
pub const INTERNAL_HOST: &str = "reroute.gate";

/// The page that takes trace lines from apps.
pub const TRACE_PATH: &str = "/trace";

/// File name the root certificate is downloaded as, and its address on the proxy.
pub const CERT_DOWNLOAD_NAME: &str = "reroute-ca.pem";

/// Whether `host` names the proxy's own pages.
pub fn is_internal_host(host: &str) -> bool {
    host.eq_ignore_ascii_case(INTERNAL_HOST)
}

/// Per-connection headers that must not be forwarded.
const HOP_BY_HOP: [&str; 9] = [
    "connection",
    "proxy-connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Where a request entered the engine.
#[derive(Clone)]
pub struct RequestContext {
    pub client_addr: SocketAddr,
    /// Set for requests arriving on a exposed port.
    pub exposed: Option<Arc<ExposedPort>>,
}

/// A request whose destination has been worked out.
struct Routed {
    /// The URL as the client sees it.
    original: Target,
    /// Where the request goes when no rule interferes.
    default_target: Target,
}

struct Config {
    ssl_exclude: Vec<Regex>,
    /// Port of the forward proxy, used to recognise requests aimed at the proxy itself.
    proxy_port: u16,
    body_cap: usize,
    /// Whether trace lines sent to `/trace` are taken.
    accept_trace_lines: bool,
}

pub struct Pipeline {
    store: Arc<FlowStore>,
    rules: RwLock<Arc<CompiledRules>>,
    client: RwLock<UpstreamClient>,
    config: RwLock<Arc<Config>>,
    clients: Arc<ClientNames>,
    devices: Arc<DeviceAccess>,
    ca_pem: String,
    console: Arc<ScriptConsole>,
    /// The store scripts share through `reroute.store`.
    kv: Arc<KvStore>,
    /// Which scripts were already told that `context.sharedState` is deprecated.
    shared_state_warnings: Arc<SharedStateWarnings>,
}

impl Pipeline {
    pub fn new(
        store: Arc<FlowStore>,
        client: UpstreamClient,
        ca_pem: String,
        devices: Arc<DeviceAccess>,
        kv: Arc<KvStore>,
    ) -> Self {
        Self {
            store,
            rules: RwLock::new(Arc::new(CompiledRules::default())),
            client: RwLock::new(client),
            config: RwLock::new(Arc::new(Config {
                ssl_exclude: Vec::new(),
                proxy_port: 0,
                body_cap: DEFAULT_BODY_CAP,
                accept_trace_lines: true,
            })),
            clients: Arc::new(ClientNames::default()),
            devices,
            ca_pem,
            console: Arc::new(ScriptConsole::default()),
            kv,
            shared_state_warnings: Arc::new(SharedStateWarnings::default()),
        }
    }

    /// The key-value store scripts share.
    pub fn kv(&self) -> &Arc<KvStore> {
        &self.kv
    }

    /// Output of `console.log` and errors from scripts.
    pub fn script_console(&self) -> &Arc<ScriptConsole> {
        &self.console
    }

    pub fn set_rules(&self, rules: &Rules) {
        *self.rules.write().unwrap() = Arc::new(CompiledRules::new(rules));
    }

    pub fn set_client(&self, client: UpstreamClient) {
        *self.client.write().unwrap() = client;
    }

    pub fn configure(&self, ssl_exclude: &[String], proxy_port: u16, accept_trace_lines: bool) {
        let ssl_exclude = ssl_exclude
            .iter()
            .filter_map(|pattern| host_pattern(pattern))
            .collect();
        let body_cap = self.config.read().unwrap().body_cap;
        *self.config.write().unwrap() = Arc::new(Config {
            ssl_exclude,
            proxy_port,
            body_cap,
            accept_trace_lines,
        });
    }

    /// Hosts on the exclude list are tunnelled without being decrypted.
    pub fn is_ssl_excluded(&self, host: &str) -> bool {
        self.config
            .read()
            .unwrap()
            .ssl_exclude
            .iter()
            .any(|pattern| pattern.is_match(host))
    }

    /// Notes a CONNECT tunnel that is passed through undecrypted.
    pub fn record_tunnel(&self, authority: &str, ctx: &RequestContext) {
        let (host, port) = split_host_port(authority);
        let target = Target {
            scheme: "https".into(),
            host,
            port,
            path: String::new(),
            query: None,
        };
        let mut flow = self.new_flow("CONNECT", &target, Version::HTTP_11, &HeaderMap::new(), ctx);
        flow.summary.state = FlowState::Completed;
        flow.summary.status = Some(200);
        flow.summary.duration_ms = Some(0);
        flow.summary.error = Some("Not decrypted: this host is on the SSL exclude list".into());
        self.insert(flow, ctx);
    }

    /// Notes a WebSocket handshake and points it where a redirect says, so that a socket
    /// follows its server when the requests around it are sent elsewhere (a dev server's
    /// reload and debugger sockets, for one). Frames are relayed by the proxy but not captured.
    pub fn route_websocket(&self, parts: &mut Parts, ctx: &RequestContext) {
        let Some(original) = forward_target(parts) else {
            return;
        };
        let mut flow = self.new_flow(
            parts.method.as_str(),
            &original,
            parts.version,
            &parts.headers,
            ctx,
        );
        flow.summary.is_websocket = true;
        flow.summary.state = FlowState::Completed;
        flow.summary.status = Some(101);
        flow.status_text = Some("Switching Protocols".into());

        // A rule may be written with either spelling of the scheme: http:// or ws://.
        let url = original.url();
        let ws_url = url.replacen("http", "ws", 1);
        let rules = Arc::clone(&self.rules.read().unwrap());
        if let Some(rule) = rules.find_redirect(parts.method.as_str(), &[&url, &ws_url]) {
            let mut target = redirect::apply(rule, &original);
            // The relay tells plain from TLS by http/https, as for any other request.
            target.scheme = if matches!(target.scheme.as_str(), "https" | "wss") {
                "https"
            } else {
                "http"
            }
            .to_string();
            if let Ok(uri) = target.url().parse::<hyper::Uri>() {
                parts.uri = uri;
                if !rule.preserve_host {
                    if let Ok(host) = HeaderValue::from_str(&target.authority()) {
                        parts.headers.insert(HOST, host);
                    }
                }
                flow.summary.touched_by(FlowTag::Redirect, &rule.id);
                flow.upstream_url = Some(target.url());
            }
        }
        self.insert(flow, ctx);
    }

    /// Handles one request end to end and returns the response for the client.
    pub async fn handle<B>(&self, req: Request<B>, ctx: RequestContext) -> Response<ProxyBody>
    where
        B: Body<Data = Bytes> + Send + Sync + Unpin + 'static,
        B::Error: std::fmt::Display,
    {
        let started = Instant::now();
        let config = Arc::clone(&self.config.read().unwrap());
        let (parts, body) = req.into_parts();
        let body: ProxyBody = body
            .map_err(|e| std::io::Error::other(e.to_string()))
            .boxed();

        let Some(rule) = ctx.exposed.clone() else {
            return match forward_target(&parts) {
                Some(target) if !is_internal(&target, config.proxy_port) => {
                    let routed = Routed {
                        original: target.clone(),
                        default_target: target,
                    };
                    self.proxy(parts, body, routed, &ctx, &config, started)
                        .await
                }
                _ => {
                    self.internal_page(parts.uri.path(), "", &parts, body, &ctx, &config)
                        .await
                }
            };
        };

        // A exposed port can serve several remote servers. The request says which
        // one: with the selector header, or on an any-domain port at the start of its path.
        let original = exposed_client_target(&parts, &rule);
        let wanted = parts
            .headers
            .get(rule.target_header_name())
            .and_then(|v| v.to_str().ok());
        let route = rule.route(wanted, &original.path);

        // Pairing is the one thing a device may ask for before it is allowed in.
        if matches!(&route, Ok(Route::Internal { path }) if path == "/pair") {
            return self.pair(&parts, &ctx, &original);
        }
        if rule.paired_only && !self.devices.allows(ctx.client_addr.ip()) {
            // Not recorded: anyone on the network can knock, and the list would fill with strangers.
            let message = format!(
                "Reroute: this device ({}) is not paired with port {}. In Reroute, type \"pair\" in the command bar (⌘K) and scan the code.\n",
                ctx.client_addr.ip().to_canonical(),
                rule.local_port
            );
            return text_response(StatusCode::FORBIDDEN, message);
        }

        let refuse = |listed: &Target, message: String| {
            let mut flow = self.new_flow(
                parts.method.as_str(),
                listed,
                parts.version,
                &parts.headers,
                &ctx,
            );
            flow.summary.touched_by(FlowTag::Expose, &rule.id);
            flow.requested_url = Some(original.url());
            let flow_id = self.insert(flow, &ctx);
            self.fail(flow_id, started, StatusCode::BAD_REQUEST, message)
        };
        let (remote, path, prefix) = match route {
            Ok(Route::Internal { path }) => {
                // Links always use the new prefix, which works for a client that came by the old one.
                let base = format!("/{INTERNAL_HOST}");
                return self
                    .internal_page(&path, &base, &parts, body, &ctx, &config)
                    .await;
            }
            Ok(Route::Server {
                remote,
                path,
                prefix,
            }) => (remote, path, prefix),
            // The client named a target this port does not have. Guessing would send the
            // request to the wrong server, so refuse and say what is accepted.
            Err(message) if rule.any_domain => return refuse(&original, message),
            Err(message) => {
                let remote = rule.default_remote();
                let listed = Target {
                    scheme: remote.scheme.to_string(),
                    host: remote.host,
                    port: Some(remote.port),
                    path: original.path.clone(),
                    query: original.query.clone(),
                };
                return refuse(&listed, message);
            }
        };
        let default_target = Target {
            scheme: remote.scheme.to_string(),
            host: remote.host,
            port: Some(remote.port),
            path,
            query: original.query.clone(),
        };
        if rule.any_domain
            && loops_back(
                &default_target,
                &original,
                rule.local_port,
                config.proxy_port,
            )
        {
            let message = format!(
                "{} is this port of Reroute itself, so the request would go round in a circle",
                default_target.authority()
            );
            return refuse(&default_target, message);
        }

        // A client that named the server in the path believes it is talking to this port,
        // so redirects and cookies have to be put in those terms on the way back.
        let view = prefix.map(|prefix| ClientView {
            prefix,
            seen: default_target.clone(),
        });
        let mut response = self
            .proxy(
                parts,
                body,
                Routed {
                    original,
                    default_target,
                },
                &ctx,
                &config,
                started,
            )
            .await;
        if let Some(view) = view {
            view.apply(response.headers_mut());
        }
        response
    }

    /// Pairs the device that asks, if it has the token from the QR code, and tells it
    /// the address to send its requests to.
    fn pair(&self, parts: &Parts, ctx: &RequestContext, original: &Target) -> Response<ProxyBody> {
        let (mut token, mut name) = (String::new(), String::new());
        for (key, value) in form_urlencoded::parse(parts.uri.query().unwrap_or("").as_bytes()) {
            match key.as_ref() {
                "token" => token = value.into_owned(),
                "name" => name = value.into_owned(),
                _ => {}
            }
        }
        let endpoint = format!("http://{}", original.authority());
        let (status, reply, page) = match self.devices.pair(&token, ctx.client_addr.ip(), &name) {
            Ok(device) => (
                StatusCode::OK,
                json!({ "ok": true, "endpoint": endpoint, "device": device.ip.to_string(), "name": device.name }),
                format!("<h2>This device is paired</h2><p>Reroute now takes requests from {} at <b>{}</b>.</p>", device.ip, escape_html(&endpoint)),
            ),
            Err(message) => (StatusCode::FORBIDDEN, json!({ "ok": false, "error": message }), format!("<h2>Not paired</h2><p>{}</p>", escape_html(&message))),
        };
        // An app reads JSON. A phone's camera opens the address in a browser, which gets a page.
        let mut response = if header_text(&parts.headers, ACCEPT).contains("text/html") {
            let mut response = Response::new(full_body(format!(
                "<!doctype html><meta name=viewport content=\"width=device-width\"><title>Reroute</title><body style=\"font:16px -apple-system,sans-serif;margin:40px\">{page}"
            )));
            response.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            response
        } else {
            let mut response = Response::new(full_body(reply.to_string()));
            response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            response
        };
        *response.status_mut() = status;
        // The address holds the token: keep it out of caches.
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }

    /// Records the request, runs scripts, applies mocks and redirects, forwards it
    /// and records the response.
    async fn proxy(
        &self,
        parts: Parts,
        body: ProxyBody,
        routed: Routed,
        ctx: &RequestContext,
        config: &Config,
        started: Instant,
    ) -> Response<ProxyBody> {
        let Routed {
            original,
            default_target,
        } = routed;
        let client_url = original.url();
        let default_url = default_target.url();
        let candidates: [&str; 2] = [&client_url, &default_url];

        let rules = Arc::clone(&self.rules.read().unwrap());
        let mut parts = parts;
        let mut body = body;

        // ---- Script, request side: may change the method, destination, headers and body.
        let script_rule = rules.find_script(parts.method.as_str(), &candidates);
        let mut scripted_target = None;
        // What `onResponse` later receives as its `request` argument.
        let mut request_for_script = None;
        let mut request_failure = None;
        if let Some(rule) = script_rule.as_ref().filter(|rule| rule.run_on_request) {
            match collect_limited(body, script::BODY_LIMIT).await {
                Collected::Whole(raw) => {
                    let edited = self
                        .script_request(rule, &mut parts, &default_target, &default_url, raw, ctx)
                        .await;
                    body = full_body(edited.body);
                    scripted_target = edited.target;
                    request_for_script = Some(edited.value);
                }
                Collected::TooLarge(rest) => {
                    body = rest;
                    self.console.push(
                        &rule.id,
                        &rule.name,
                        Phase::Request,
                        &default_url,
                        "warn",
                        "The request body is larger than 20 MB, so onRequest was skipped".into(),
                    );
                }
                Collected::Failed(err) => {
                    body = empty_body();
                    request_failure = Some(format!("The request body broke off: {err}"));
                }
            }
        }

        // The flow is listed under the URL of the real server. For a request on an exposed
        // port that is the remote URL; the local one the client used is kept alongside.
        let mut flow = self.new_flow(
            parts.method.as_str(),
            &default_target,
            parts.version,
            &parts.headers,
            ctx,
        );
        if let Some(rule) = &ctx.exposed {
            flow.summary.touched_by(FlowTag::Expose, &rule.id);
            flow.requested_url = Some(client_url.clone());
        }
        if let Some(rule) = &script_rule {
            flow.summary.touched_by(FlowTag::Script, &rule.id);
        }
        if let Some(message) = request_failure {
            let flow_id = self.insert(flow, ctx);
            return self.fail(flow_id, started, StatusCode::BAD_REQUEST, message);
        }

        // ---- Mock: answer from disk, never touching the network.
        if let Some((rule, matched)) = rules.find_mock(parts.method.as_str(), &candidates) {
            // A folder rule maps the path of the URL it was written for: the client's, or
            // the server's when that one matched (they differ on an any-domain port).
            let request_path = if matched == 0 {
                &original.path
            } else {
                &default_target.path
            };
            flow.summary.touched_by(FlowTag::Mock, &rule.id);
            let flow_id = self.insert(flow, ctx);
            let request_body = collect_capped(body, config.body_cap).await;
            if rule.delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(rule.delay_ms)).await;
            }
            let local = mock::respond(rule, request_path).await;
            return self.finish_local(flow_id, request_body, local, started);
        }

        // ---- Redirect: pick a different destination.
        let mut target = scripted_target.unwrap_or(default_target);
        // On an any-domain port the client's Host is this Mac, which no server wants to see.
        let mut preserve_host = ctx
            .exposed
            .as_ref()
            .is_some_and(|rule| rule.preserve_host && !rule.any_domain);
        if let Some(rule) = rules.find_redirect(parts.method.as_str(), &candidates) {
            target = redirect::apply(rule, &target);
            preserve_host = rule.preserve_host;
            flow.summary.touched_by(FlowTag::Redirect, &rule.id);
        }
        let upstream_url = target.url();
        if upstream_url != default_url {
            flow.upstream_url = Some(upstream_url.clone());
        }
        let flow_id = self.insert(flow, ctx);

        // The request body is copied into the flow as it streams out.
        let body: ProxyBody = match flow_id {
            Some(id) => {
                let store = Arc::clone(&self.store);
                TeeBody::new(body, config.body_cap, move |captured, _end| {
                    store.update(id, |flow| {
                        flow.summary.request_size = captured.size;
                        flow.request_body = Some(captured);
                    });
                })
                .boxed()
            }
            None => body,
        };

        // ---- Get a response: from the server, or an empty one for a script that answers without the server.
        let without_server = script_rule
            .as_ref()
            .is_some_and(|rule| rule.answer_without_server);
        let (response_parts, mut response_body): (hyper::http::response::Parts, ProxyBody) =
            if without_server {
                // Nothing is sent anywhere, but the request body is still read so it shows in the flow.
                let _ = body.collect().await;
                (Response::new(()).into_parts().0, empty_body())
            } else {
                let host_header = if preserve_host {
                    original_host(&parts, &original)
                } else {
                    target.authority()
                };
                // The selector header is addressed to the proxy, not to the server behind it.
                let selectors = ctx
                    .exposed
                    .as_ref()
                    .map(|rule| vec![rule.target_header_name()])
                    .unwrap_or_default();
                let upstream_request = match build_upstream_request(
                    &parts,
                    &upstream_url,
                    &host_header,
                    &selectors,
                    body,
                ) {
                    Ok(request) => request,
                    Err(message) => {
                        return self.fail(flow_id, started, StatusCode::BAD_GATEWAY, message)
                    }
                };
                let client = self.client.read().unwrap().clone();
                let response = match client.request(upstream_request).await {
                    Ok(response) => response,
                    Err(err) => {
                        let message = describe_upstream_error(&target, &error_chain(&err));
                        return self.fail(flow_id, started, StatusCode::BAD_GATEWAY, message);
                    }
                };
                let (mut response_parts, response_body) = response.into_parts();
                strip_hop_by_hop(&mut response_parts.headers);
                (
                    response_parts,
                    response_body
                        .map_err(|e| std::io::Error::other(e.to_string()))
                        .boxed(),
                )
            };

        // ---- Script, response side: needs the whole body in hand, so it is not streamed.
        if let Some(rule) = script_rule
            .as_ref()
            .filter(|rule| rule.run_on_response || rule.answer_without_server)
        {
            match collect_limited(response_body, script::BODY_LIMIT).await {
                Collected::Whole(raw) => {
                    let request = request_for_script
                        .unwrap_or_else(|| request_value(&parts, &target, Value::Null));
                    return self
                        .finish_scripted(
                            rule,
                            flow_id,
                            started,
                            &default_url,
                            request,
                            response_parts,
                            raw,
                            config.body_cap,
                            ctx,
                        )
                        .await;
                }
                Collected::TooLarge(rest) => {
                    response_body = rest;
                    self.console.push(
                        &rule.id,
                        &rule.name,
                        Phase::Response,
                        &default_url,
                        "warn",
                        "The response body is larger than 20 MB, so onResponse was skipped".into(),
                    );
                }
                Collected::Failed(err) => {
                    return self.fail(
                        flow_id,
                        started,
                        StatusCode::BAD_GATEWAY,
                        format!("The response body broke off: {err}"),
                    )
                }
            }
        }

        let Some(id) = flow_id else {
            return Response::from_parts(response_parts, response_body);
        };

        let status = response_parts.status;
        let headers = headers_of(&response_parts.headers);
        self.store.update(id, |flow| {
            flow.summary.status = Some(status.as_u16());
            flow.summary.response_content_type = content_type(&response_parts.headers);
            flow.status_text = status.canonical_reason().map(str::to_string);
            flow.response_headers = headers;
        });

        // The flow completes when the last body byte has been relayed to the client.
        let store = Arc::clone(&self.store);
        let body = TeeBody::new(response_body, config.body_cap, move |captured, end| {
            store.update(id, |flow| {
                flow.summary.response_size = Some(captured.size);
                flow.summary.duration_ms = Some(started.elapsed().as_millis() as u64);
                flow.response_body = Some(captured);
                match end {
                    BodyEnd::Error(message) => {
                        flow.summary.state = FlowState::Failed;
                        flow.summary.error =
                            Some(format!("The response body broke off: {message}"));
                    }
                    // A client that hangs up early (cancelled image load) is not a server failure.
                    BodyEnd::Complete | BodyEnd::Dropped => {
                        flow.summary.state = FlowState::Completed
                    }
                }
            });
        });
        Response::from_parts(response_parts, body.boxed())
    }

    /// Calls one script function off the async runtime and files its console output.
    /// Returns `None` when the script failed; the failure is in the console.
    async fn run_script(
        &self,
        rule: &Arc<ScriptRule>,
        phase: Phase,
        url: &str,
        request: Value,
        response: Option<Value>,
        ctx: &RequestContext,
    ) -> Option<script::Outcome> {
        let context =
            json!({ "clientAddress": ctx.client_addr.to_string(), "scriptName": rule.name });
        let input = script::input(phase, context, url, request, response);
        let code = Arc::clone(rule);
        let kv = Arc::clone(&self.kv);
        let warnings = Arc::clone(&self.shared_state_warnings);
        let output = tokio::task::spawn_blocking(move || {
            script::run(&code.code, phase, &input, script::TIMEOUT, &kv, &warnings)
        })
        .await;
        let (result, logs) = match output {
            Ok(output) => (output.result, output.logs),
            Err(err) => (Err(format!("The script engine crashed: {err}")), Vec::new()),
        };
        for (level, message) in logs {
            self.console
                .push(&rule.id, &rule.name, phase, url, &level, message);
        }
        match result {
            Ok(outcome) => Some(outcome),
            Err(message) => {
                self.console
                    .push(&rule.id, &rule.name, phase, url, "error", message);
                None
            }
        }
    }

    /// Runs `onRequest` and applies what it returned to `parts`. When the script fails
    /// or returns something unusable, the request goes on unchanged.
    async fn script_request(
        &self,
        rule: &Arc<ScriptRule>,
        parts: &mut Parts,
        target: &Target,
        url: &str,
        raw: Bytes,
        ctx: &RequestContext,
    ) -> ScriptedRequest {
        let encoding = header_text(&parts.headers, CONTENT_ENCODING);
        let decoded = decode_content(&raw, &encoding);
        let (body_value, kind) = script::body_to_value(
            &decoded,
            parts
                .headers
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
        );
        let request = request_value(parts, target, body_value);

        let Some(outcome) = self
            .run_script(rule, Phase::Request, url, request.clone(), None, ctx)
            .await
        else {
            return ScriptedRequest {
                body: raw,
                target: None,
                value: request,
            };
        };
        match apply_request(&outcome, parts, target, kind) {
            Ok((new_target, new_body)) => ScriptedRequest {
                body: new_body.map(Bytes::from).unwrap_or(raw),
                target: (new_target != *target).then_some(new_target),
                value: outcome.value,
            },
            Err(message) => {
                self.console.push(
                    &rule.id,
                    &rule.name,
                    Phase::Request,
                    url,
                    "error",
                    format!("onRequest returned a request that cannot be sent: {message}"),
                );
                ScriptedRequest {
                    body: raw,
                    target: None,
                    value: request,
                }
            }
        }
    }

    /// Runs `onResponse` on a fully read response and sends the result to the client.
    #[allow(clippy::too_many_arguments)]
    async fn finish_scripted(
        &self,
        rule: &Arc<ScriptRule>,
        flow_id: Option<u64>,
        started: Instant,
        url: &str,
        request: Value,
        mut parts: hyper::http::response::Parts,
        raw: Bytes,
        body_cap: usize,
        ctx: &RequestContext,
    ) -> Response<ProxyBody> {
        let decoded = decode_content(&raw, &header_text(&parts.headers, CONTENT_ENCODING));
        let (body_value, kind) = script::body_to_value(
            &decoded,
            parts
                .headers
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
        );
        let response = json!({ "statusCode": parts.status.as_u16(), "headers": script::headers_to_value(&parts.headers), "body": body_value });

        let mut body = raw;
        if let Some(outcome) = self
            .run_script(rule, Phase::Response, url, request, Some(response), ctx)
            .await
        {
            match apply_response(&outcome, kind).await {
                Ok((status, headers, new_body)) => {
                    parts.status = status;
                    parts.headers = headers;
                    if let Some(new_body) = new_body {
                        body = Bytes::from(new_body);
                        // The replacement is plain bytes, whatever encoding the original had.
                        parts.headers.remove(CONTENT_ENCODING);
                    }
                }
                Err(message) => {
                    self.console.push(
                        &rule.id,
                        &rule.name,
                        Phase::Response,
                        url,
                        "error",
                        format!("onResponse returned a response that cannot be sent: {message}"),
                    );
                }
            }
        }
        // The length is set from the actual body when the response is written.
        parts.headers.remove(CONTENT_LENGTH);
        strip_hop_by_hop(&mut parts.headers);

        if let Some(id) = flow_id {
            let status = parts.status;
            let headers = headers_of(&parts.headers);
            let content_type = content_type(&parts.headers);
            let size = body.len() as u64;
            let captured = CapturedBody {
                data: body.slice(..body.len().min(body_cap)),
                size,
                truncated: body.len() > body_cap,
            };
            self.store.update(id, move |flow| {
                flow.summary.status = Some(status.as_u16());
                flow.summary.state = FlowState::Completed;
                flow.summary.duration_ms = Some(started.elapsed().as_millis() as u64);
                flow.summary.response_size = Some(size);
                flow.summary.response_content_type = content_type;
                flow.status_text = status.canonical_reason().map(str::to_string);
                flow.response_headers = headers;
                flow.response_body = Some(captured);
            });
        }
        Response::from_parts(parts, full_body(body))
    }

    fn new_flow(
        &self,
        method: &str,
        target: &Target,
        version: Version,
        headers: &HeaderMap,
        ctx: &RequestContext,
    ) -> Flow {
        let request_size = headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        Flow {
            summary: FlowSummary {
                id: 0,
                method: method.to_string(),
                url: target.url(),
                scheme: target.scheme.clone(),
                host: target.authority(),
                path: target.path_and_query(),
                client: self.clients.name_for(ctx.client_addr),
                client_addr: ctx.client_addr.to_string(),
                status: None,
                state: FlowState::Pending,
                started_at: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
                duration_ms: None,
                request_size,
                response_size: None,
                request_content_type: content_type(headers),
                response_content_type: None,
                http_version: version_name(version).to_string(),
                source: if ctx.exposed.is_some() {
                    FlowSource::Exposed
                } else {
                    FlowSource::Proxy
                },
                tags: Vec::new(),
                rule_ids: Vec::new(),
                is_websocket: false,
                error: None,
            },
            request_headers: headers_of(headers),
            response_headers: Vec::new(),
            request_body: None,
            response_body: None,
            status_text: None,
            upstream_url: None,
            requested_url: None,
        }
    }

    /// Stores the flow unless capture is paused. Requests are proxied either way.
    fn insert(&self, flow: Flow, ctx: &RequestContext) -> Option<u64> {
        if !self.store.capturing() {
            return None;
        }
        let id = self.store.insert(flow);
        self.clients.resolve_later(ctx.client_addr, id, &self.store);
        Some(id)
    }

    fn finish_local(
        &self,
        flow_id: Option<u64>,
        request_body: CapturedBody,
        local: mock::LocalResponse,
        started: Instant,
    ) -> Response<ProxyBody> {
        let status = StatusCode::from_u16(local.status).unwrap_or(StatusCode::OK);
        let mut response = Response::new(full_body(Bytes::from(local.body.clone())));
        *response.status_mut() = status;
        for (name, value) in &local.headers {
            // A typo in a hand-edited file drops that header instead of failing the mock.
            if let (Ok(name), Ok(value)) = (
                HeaderName::try_from(name.as_str()),
                HeaderValue::try_from(value.as_str()),
            ) {
                response.headers_mut().append(name, value);
            }
        }
        if let Some(id) = flow_id {
            let headers = headers_of(response.headers());
            let content_type = content_type(response.headers());
            let reason = local
                .reason
                .or_else(|| status.canonical_reason().map(str::to_string));
            let size = local.body.len() as u64;
            self.store.update(id, move |flow| {
                flow.summary.request_size = request_body.size;
                flow.request_body = Some(request_body);
                flow.summary.status = Some(status.as_u16());
                flow.summary.state = FlowState::Completed;
                flow.summary.duration_ms = Some(started.elapsed().as_millis() as u64);
                flow.summary.response_size = Some(size);
                flow.summary.response_content_type = content_type;
                flow.status_text = reason;
                flow.response_headers = headers;
                flow.response_body = Some(CapturedBody {
                    data: local.body.into(),
                    size,
                    truncated: false,
                });
            });
        }
        response
    }

    /// Marks the flow failed and tells the client why, in plain text.
    fn fail(
        &self,
        flow_id: Option<u64>,
        started: Instant,
        status: StatusCode,
        message: String,
    ) -> Response<ProxyBody> {
        if let Some(id) = flow_id {
            let error = message.clone();
            self.store.update(id, move |flow| {
                flow.summary.state = FlowState::Failed;
                flow.summary.duration_ms = Some(started.elapsed().as_millis() as u64);
                flow.summary.error = Some(error);
            });
        }
        text_response(status, format!("Reroute: {message}\n"))
    }

    /// Pages served by the proxy itself: the root certificate, the address apps send
    /// their trace lines to, and a short landing page.
    ///
    /// `path` is the page asked for and `base` what the pages sit under: nothing through
    /// the proxy, `/reroute.gate` on a exposed port.
    async fn internal_page(
        &self,
        path: &str,
        base: &str,
        parts: &Parts,
        body: ProxyBody,
        ctx: &RequestContext,
        config: &Config,
    ) -> Response<ProxyBody> {
        match path {
            TRACE_PATH => with_cors(self.receive_trace_line(parts, body, ctx, config).await),
            p if p == "/ssl" || p == "/cert" || p.strip_prefix('/') == Some(CERT_DOWNLOAD_NAME) => {
                let mut response = Response::new(full_body(self.ca_pem.clone()));
                response.headers_mut().insert(
                    CONTENT_TYPE,
                    HeaderValue::from_static("application/x-x509-ca-cert"),
                );
                let disposition = format!("attachment; filename=\"{CERT_DOWNLOAD_NAME}\"");
                response.headers_mut().insert(
                    "content-disposition",
                    HeaderValue::from_str(&disposition).expect("a plain file name"),
                );
                response
            }
            _ => {
                let mut response = Response::new(full_body(format!(
                    "<!doctype html><meta name=viewport content=\"width=device-width\"><title>Reroute</title>\
                     <body style=\"font:16px -apple-system,sans-serif;margin:40px\"><h2>Reroute is running</h2>\
                     <p><a href=\"{base}/ssl\">Download the root certificate</a> to inspect HTTPS traffic from this device.</p>"
                )));
                response.headers_mut().insert(
                    CONTENT_TYPE,
                    HeaderValue::from_static("text/html; charset=utf-8"),
                );
                response
            }
        }
    }
}

impl Pipeline {
    /// Takes one trace line from an app. Web pages may send them too, so the browser's
    /// permission question (the preflight) is answered here as well.
    async fn receive_trace_line(
        &self,
        parts: &Parts,
        body: ProxyBody,
        ctx: &RequestContext,
        config: &Config,
    ) -> Response<ProxyBody> {
        if parts.method == Method::OPTIONS {
            let mut response = Response::new(empty_body());
            *response.status_mut() = StatusCode::NO_CONTENT;
            let headers = response.headers_mut();
            headers.insert(
                ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, OPTIONS"),
            );
            // Whatever headers the page wants to send are fine: none of them is acted on.
            let wanted = parts
                .headers
                .get(ACCESS_CONTROL_REQUEST_HEADERS)
                .cloned()
                .unwrap_or(HeaderValue::from_static("*"));
            headers.insert(ACCESS_CONTROL_ALLOW_HEADERS, wanted);
            // Asked for by browsers when a public page talks to an address on this machine.
            headers.insert(
                "access-control-allow-private-network",
                HeaderValue::from_static("true"),
            );
            headers.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
            return response;
        }
        if !config.accept_trace_lines {
            return text_response(StatusCode::FORBIDDEN, "Reroute: trace lines are switched off. Turn on \"Accept trace lines from apps\" in the Settings of the Connect screen.\n".into());
        }
        let raw = match collect_limited(body, MAX_TRACE_BODY).await {
            Collected::Whole(raw) => raw,
            Collected::TooLarge(_) => {
                return text_response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!(
                        "Reroute: a trace line can be at most {} KB\n",
                        MAX_TRACE_BODY / 1024
                    ),
                )
            }
            Collected::Failed(err) => {
                return text_response(
                    StatusCode::BAD_REQUEST,
                    format!("Reroute: the trace line broke off: {err}\n"),
                )
            }
        };
        let line = match trace::parse(parts.uri.query(), &raw) {
            Ok(line) => line,
            Err(message) => {
                return text_response(
                    StatusCode::BAD_REQUEST,
                    format!("Reroute: the trace line is empty. {message}\n"),
                )
            }
        };
        // Like requests, trace lines are only kept while capture is running.
        let reply = if self.store.capturing() {
            let id = self.store.insert_trace_line(
                line,
                self.clients.name_for(ctx.client_addr),
                ctx.client_addr.to_string(),
            );
            self.clients.resolve_later(ctx.client_addr, id, &self.store);
            json!({ "stored": true, "id": id })
        } else {
            json!({ "stored": false, "reason": "capture is paused" })
        };
        let mut response = Response::new(full_body(reply.to_string()));
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        response
    }
}

/// Lets a web page on any site read the reply, so its `fetch` to `/trace` succeeds.
fn with_cors(mut response: Response<ProxyBody>) -> Response<ProxyBody> {
    response
        .headers_mut()
        .insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    response
}

/// A request after `onRequest` has had its say.
struct ScriptedRequest {
    body: Bytes,
    /// Set when the script sent the request somewhere else.
    target: Option<Target>,
    /// The request object as scripts see it, for `onResponse`.
    value: Value,
}

fn header_text(headers: &HeaderMap, name: HeaderName) -> String {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// The request object handed to scripts.
fn request_value(parts: &Parts, target: &Target, body: Value) -> Value {
    json!({
        "method": parts.method.as_str(),
        "scheme": target.scheme,
        "host": target.host,
        "port": target.port.unwrap_or_else(|| target.default_port()),
        "path": target.path,
        "queries": script::query_to_value(target.query.as_deref()),
        "headers": script::headers_to_value(&parts.headers),
        "body": body,
    })
}

/// Applies the object `onRequest` returned. On success `parts` carries the new method
/// and headers; the new destination and, if the body was edited, its new bytes are returned.
fn apply_request(
    outcome: &script::Outcome,
    parts: &mut Parts,
    target: &Target,
    kind: BodyKind,
) -> Result<(Target, Option<Vec<u8>>), String> {
    let value = &outcome.value;
    let text = |key: &str| value[key].as_str().map(str::trim).filter(|v| !v.is_empty());

    let method = match text("method") {
        Some(method) => Method::from_bytes(method.to_ascii_uppercase().as_bytes())
            .map_err(|_| format!("\"{method}\" is not a valid method"))?,
        None => parts.method.clone(),
    };
    let mut headers = script::value_to_headers(&value["headers"])?;

    let scheme = match text("scheme").map(str::to_ascii_lowercase) {
        Some(scheme) if scheme == "http" || scheme == "https" => scheme,
        Some(other) => return Err(format!("scheme must be http or https, not \"{other}\"")),
        None => target.scheme.clone(),
    };
    let host = text("host")
        .map(str::to_string)
        .unwrap_or_else(|| target.host.clone());
    let port = match &value["port"] {
        Value::Null => (scheme == target.scheme && host == target.host)
            .then_some(target.port)
            .flatten(),
        port => Some(
            port.as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p != 0)
                .ok_or("port must be a number between 1 and 65535")?,
        ),
    };
    let path = match text("path") {
        Some(path) if path.starts_with('/') => path.to_string(),
        Some(path) => format!("/{path}"),
        None => target.path.clone(),
    };
    // Untouched queries keep their exact original spelling instead of being re-encoded.
    let query = if value["queries"] == script::query_to_value(target.query.as_deref()) {
        target.query.clone()
    } else {
        script::value_to_query(&value["queries"])
    };

    let body = outcome
        .body_changed
        .then(|| script::value_to_body(&value["body"], kind));
    if body.is_some() {
        headers.remove(CONTENT_ENCODING);
    }
    // The length is set from the actual body when the request is written.
    headers.remove(CONTENT_LENGTH);

    parts.method = method;
    parts.headers = headers;
    Ok((
        Target {
            scheme,
            host,
            port,
            path,
            query,
        },
        body,
    ))
}

/// Reads the object `onResponse` returned: status, headers and, if it was replaced, the body.
async fn apply_response(
    outcome: &script::Outcome,
    kind: BodyKind,
) -> Result<(StatusCode, HeaderMap, Option<Vec<u8>>), String> {
    let value = &outcome.value;
    let status = value["statusCode"]
        .as_u64()
        .and_then(|code| u16::try_from(code).ok())
        .and_then(|code| StatusCode::from_u16(code).ok())
        .ok_or("statusCode must be a number between 100 and 999")?;
    let headers = script::value_to_headers(&value["headers"])?;
    let body = match value["bodyFilePath"]
        .as_str()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        Some(path) => {
            let path = script::expand_home(path);
            Some(
                tokio::fs::read(&path)
                    .await
                    .map_err(|err| format!("cannot read bodyFilePath {}: {err}", path.display()))?,
            )
        }
        None => outcome
            .body_changed
            .then(|| script::value_to_body(&value["body"], kind)),
    };
    Ok((status, headers, body))
}

fn text_response(status: StatusCode, message: String) -> Response<ProxyBody> {
    let mut response = Response::new(full_body(message));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

/// Target of a request received by the forward proxy. `None` when the request was sent
/// straight to the proxy port instead of through it.
fn forward_target(parts: &Parts) -> Option<Target> {
    let host = parts.uri.host()?;
    let scheme = match parts.uri.scheme_str() {
        Some("https") | Some("wss") => "https",
        _ => "http",
    };
    Some(Target {
        scheme: scheme.to_string(),
        host: host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string(),
        port: parts.uri.port_u16(),
        path: parts.uri.path().to_string(),
        query: parts.uri.query().map(str::to_string),
    })
}

/// The URL a client of an exposed port asked for: its Host header on plain HTTP.
fn exposed_client_target(parts: &Parts, rule: &ExposedPort) -> Target {
    let fallback = format!("localhost:{}", rule.local_port);
    let authority = parts
        .headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| parts.uri.authority().map(|a| a.as_str()))
        .unwrap_or(&fallback);
    let (host, port) = split_host_port(authority);
    Target {
        scheme: "http".to_string(),
        host,
        port: port.or(Some(rule.local_port)),
        path: parts.uri.path().to_string(),
        query: parts.uri.query().map(str::to_string),
    }
}

fn split_host_port(authority: &str) -> (String, Option<u16>) {
    // Bracketed IPv6 literals contain colons of their own.
    if let Some(rest) = authority.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            return (
                host.to_string(),
                tail.strip_prefix(':').and_then(|p| p.parse().ok()),
            );
        }
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => {
            (host.to_string(), port.parse().ok())
        }
        _ => (authority.to_string(), None),
    }
}

/// True for the magic host (either name) and for requests that would loop back into the proxy.
fn is_internal(target: &Target, proxy_port: u16) -> bool {
    if is_internal_host(&target.host) {
        return true;
    }
    let port = target.port.unwrap_or_else(|| target.default_port());
    let loopback = target.host.eq_ignore_ascii_case("localhost")
        || target
            .host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    proxy_port != 0 && port == proxy_port && loopback
}

/// True when an any-domain request names the very port it arrived on (or the proxy's),
/// which would send it round in a circle.
fn loops_back(target: &Target, original: &Target, local_port: u16, proxy_port: u16) -> bool {
    let port = target.port.unwrap_or_else(|| target.default_port());
    if port != local_port && port != proxy_port {
        return false;
    }
    let this_mac = target.host == "localhost"
        || target
            .host
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
    this_mac || target.host.eq_ignore_ascii_case(&original.host)
}

/// How a response has to read for a client that named the server in its path. To that
/// client every server lives under a path prefix of the exposed port, and the
/// port speaks plain HTTP.
struct ClientView {
    /// The prefix the client used, as it sent it (`/api.example.com`).
    prefix: String,
    /// The server that prefix stands for.
    seen: Target,
}

impl ClientView {
    fn apply(&self, headers: &mut HeaderMap) {
        let location = headers
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| self.location(v));
        if let Some(value) = location.and_then(|v| HeaderValue::try_from(v).ok()) {
            headers.insert(LOCATION, value);
        }
        if headers.contains_key(SET_COOKIE) {
            let cookies: Vec<HeaderValue> = headers
                .get_all(SET_COOKIE)
                .iter()
                .map(|value| {
                    value
                        .to_str()
                        .ok()
                        .and_then(|text| HeaderValue::try_from(self.cookie(text)).ok())
                        .unwrap_or_else(|| value.clone())
                })
                .collect();
            headers.remove(SET_COOKIE);
            for cookie in cookies {
                headers.append(SET_COOKIE, cookie);
            }
        }
    }

    /// Points a redirect back at the port. Phones follow redirects below the app's own
    /// code, so one left alone would leave the proxy (or, for `/login`, lose its server).
    /// `None` leaves the value as it is: relative paths already resolve under the prefix,
    /// and other schemes (`myapp://`) are not ours to change.
    fn location(&self, value: &str) -> Option<String> {
        let value = value.trim();
        let (scheme, rest) = if let Some(rest) = value.strip_prefix("//") {
            (self.seen.scheme.as_str(), rest)
        } else if value.starts_with('/') {
            return Some(format!("{}{value}", self.prefix));
        } else if value
            .get(..8)
            .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
        {
            ("https", &value[8..])
        } else if value
            .get(..7)
            .is_some_and(|head| head.eq_ignore_ascii_case("http://"))
        {
            ("http", &value[7..])
        } else {
            return None;
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let spec = parse_host_spec(&rest[..end])?;
        let default_port = if scheme == "https" { 443 } else { 80 };
        let same_server = scheme == self.seen.scheme
            && spec.host == self.seen.host
            && spec.port.unwrap_or(default_port)
                == self.seen.port.unwrap_or_else(|| self.seen.default_port());
        // The same server keeps the client's own spelling, so its cookie paths still match.
        let prefix = if same_server {
            self.prefix.clone()
        } else {
            path_target::prefix_for(scheme, &spec.host, spec.port)
        };
        let tail = &rest[end..];
        Some(if tail.starts_with('/') {
            format!("{prefix}{tail}")
        } else {
            format!("{prefix}/{tail}")
        })
    }

    /// Makes a cookie one the client will keep and send back to the port: no `Domain`
    /// (the client sees an IP address), no `Secure` (the port is plain HTTP), and a path
    /// under the server's prefix so it only goes to that server.
    fn cookie(&self, value: &str) -> String {
        let mut pieces = value.split(';');
        let mut kept = vec![pieces.next().unwrap_or("").trim().to_string()];
        for attribute in pieces {
            let attribute = attribute.trim();
            let (name, setting) = attribute
                .split_once('=')
                .map(|(name, setting)| (name.trim(), setting.trim()))
                .unwrap_or((attribute, ""));
            match name.to_ascii_lowercase().as_str() {
                "" | "domain" | "secure" => {}
                // Only allowed together with Secure.
                "samesite" if setting.eq_ignore_ascii_case("none") => {}
                "path" if setting.starts_with('/') => {
                    kept.push(format!("Path={}{setting}", self.prefix))
                }
                _ => kept.push(attribute.to_string()),
            }
        }
        kept.join("; ")
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The Host value the client originally sent.
fn original_host(parts: &Parts, original: &Target) -> String {
    parts
        .headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| original.authority())
}

/// `drop_headers` are the selector header names the port accepts: all of them are for
/// the proxy, so none is passed on, whichever one picked the server.
fn build_upstream_request(
    parts: &Parts,
    url: &str,
    host_header: &str,
    drop_headers: &[&str],
    body: ProxyBody,
) -> Result<Request<ProxyBody>, String> {
    let mut headers = parts.headers.clone();
    strip_hop_by_hop(&mut headers);
    for name in drop_headers {
        headers.remove(*name);
    }
    // HTTP/2 clients may split cookies over several headers; HTTP/1.1 wants one.
    let cookies: Vec<&[u8]> = headers
        .get_all(COOKIE)
        .iter()
        .map(|v| v.as_bytes())
        .collect();
    if cookies.len() > 1 {
        let joined = cookies.join(&b"; "[..]);
        if let Ok(value) = HeaderValue::from_bytes(&joined) {
            headers.insert(COOKIE, value);
        }
    }
    headers.insert(
        HOST,
        HeaderValue::try_from(host_header)
            .map_err(|_| format!("Invalid Host header: {host_header}"))?,
    );

    let mut request = Request::builder()
        .method(parts.method.clone())
        .uri(url)
        .version(Version::HTTP_11)
        .body(body)
        .map_err(|e| format!("Invalid upstream URL {url}: {e}"))?;
    *request.headers_mut() = headers;
    Ok(request)
}

fn strip_hop_by_hop(headers: &mut HeaderMap) {
    for name in HOP_BY_HOP {
        headers.remove(name);
    }
}

fn headers_of(headers: &HeaderMap) -> Vec<Header> {
    headers
        .iter()
        .map(|(name, value)| Header {
            name: name.as_str().to_string(),
            value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
        })
        .collect()
}

fn content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn version_name(version: Version) -> &'static str {
    match version {
        Version::HTTP_09 => "HTTP/0.9",
        Version::HTTP_10 => "HTTP/1.0",
        Version::HTTP_2 => "HTTP/2",
        Version::HTTP_3 => "HTTP/3",
        _ => "HTTP/1.1",
    }
}

/// Turns a failed upstream request into a message a person can act on.
fn describe_upstream_error(target: &Target, chain: &str) -> String {
    let lower = chain.to_ascii_lowercase();
    if lower.contains("dns error") || lower.contains("failed to lookup address") {
        // By far the usual cause is a misspelt host in a rule, so say that first.
        format!("Server not found: \"{}\" does not resolve to an address. Check the host name for typos (or your VPN, for internal hosts).", target.host)
    } else {
        format!("Could not reach {}: {chain}", target.authority())
    }
}

/// Joins an error with its causes: the top-level client error alone ("client error
/// (Connect)") says nothing about DNS, TLS or refused connections.
fn error_chain(err: &dyn StdError) -> String {
    let mut parts = vec![err.to_string()];
    let mut source = err.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if parts.last() != Some(&text) {
            parts.push(text);
        }
        source = cause.source();
    }
    parts.join(": ")
}

/// Compiles an exclude-list entry such as `*.apple.com` into an anchored, case-insensitive regex.
fn host_pattern(pattern: &str) -> Option<Regex> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return None;
    }
    let body: String = pattern
        .chars()
        .map(|c| {
            if c == '*' {
                ".*".to_string()
            } else {
                regex::escape(c.encode_utf8(&mut [0; 4]))
            }
        })
        .collect();
    Regex::new(&format!("(?i)^{body}$")).ok()
}

/// True when the request is a WebSocket handshake, which the forward proxy relays itself.
pub fn is_websocket_upgrade<B>(req: &Request<B>) -> bool {
    req.method() == Method::GET
        && req
            .headers()
            .get("upgrade")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_hosts_and_ports() {
        assert_eq!(
            split_host_port("localhost:4000"),
            ("localhost".to_string(), Some(4000))
        );
        assert_eq!(
            split_host_port("api.example.com"),
            ("api.example.com".to_string(), None)
        );
        assert_eq!(
            split_host_port("[::1]:8080"),
            ("::1".to_string(), Some(8080))
        );
        assert_eq!(split_host_port("[::1]"), ("::1".to_string(), None));
    }

    #[test]
    fn exclude_patterns_match_whole_host_names() {
        let pattern = host_pattern("*.apple.com").unwrap();
        assert!(pattern.is_match("gs.apple.com"));
        assert!(pattern.is_match("GS.Apple.com"));
        assert!(!pattern.is_match("apple.com.evil.example"));
        assert!(!pattern.is_match("apple.com"));
        assert!(host_pattern("  ").is_none());
    }

    #[test]
    fn requests_to_the_proxy_itself_are_internal() {
        let target = |host: &str, port: Option<u16>| Target {
            scheme: "http".into(),
            host: host.into(),
            port,
            path: "/".into(),
            query: None,
        };
        assert!(is_internal(&target("reroute.gate", None), 9090));
        assert!(is_internal(&target("Reroute.Gate", Some(443)), 9090));
        assert!(!is_internal(
            &target("reroute.gate.example.com", None),
            9090
        ));
        assert!(is_internal(&target("127.0.0.1", Some(9090)), 9090));
        assert!(is_internal(&target("localhost", Some(9090)), 9090));
        assert!(!is_internal(&target("localhost", Some(3000)), 9090));
        assert!(!is_internal(&target("api.example.com", Some(9090)), 9090));
    }

    #[test]
    fn the_host_name_is_matched_without_case() {
        let target = |host: &str| Target {
            scheme: "https".into(),
            host: host.into(),
            port: None,
            path: "/trace".into(),
            query: None,
        };
        assert!(is_internal(&target("reroute.gate"), 9090));
        assert!(is_internal(&target("REROUTE.GATE"), 9090));
        assert!(!is_internal(&target("reroute.gate.example.com"), 9090));
    }

    #[test]
    fn dns_failures_name_the_host_and_suggest_a_typo() {
        let target = Target {
            scheme: "https".into(),
            host: "api.exmaple.com".into(),
            port: Some(443),
            path: "/".into(),
            query: None,
        };
        let message = describe_upstream_error(&target, "client error (Connect): dns error: failed to lookup address information: nodename nor servname provided, or not known");
        assert!(
            message.starts_with("Server not found: \"api.exmaple.com\" does not resolve"),
            "{message}"
        );
        assert!(message.contains("typos"));

        let refused = describe_upstream_error(
            &target,
            "client error (Connect): tcp connect error: Connection refused (os error 61)",
        );
        assert!(
            refused.starts_with("Could not reach api.exmaple.com: client error"),
            "{refused}"
        );
    }

    // ---- exposed ports limited to paired devices. A phone's address cannot be
    // had over loopback, so these call the pipeline with one made up.

    const PHONE: &str = "192.168.1.44:50000";

    fn test_pipeline() -> (Pipeline, Arc<FlowStore>, Arc<DeviceAccess>) {
        let _ = hudsucker::rustls::crypto::aws_lc_rs::default_provider().install_default();
        let store = Arc::new(FlowStore::new(100));
        let devices = Arc::new(DeviceAccess::new());
        let pipeline = Pipeline::new(
            Arc::clone(&store),
            crate::upstream::build_client(false).unwrap(),
            String::new(),
            Arc::clone(&devices),
            Arc::new(KvStore::new()),
        );
        (pipeline, store, devices)
    }

    fn paired_port() -> Arc<ExposedPort> {
        Arc::new(ExposedPort {
            id: "any".into(),
            enabled: true,
            local_port: 8888,
            any_domain: true,
            paired_only: true,
            ..ExposedPort::default()
        })
    }

    async fn get(
        pipeline: &Pipeline,
        rule: &Arc<ExposedPort>,
        from: &str,
        path: &str,
    ) -> (StatusCode, String) {
        let request = Request::builder()
            .uri(path)
            .header(HOST, "192.168.1.10:8888")
            .body(empty_body())
            .unwrap();
        let ctx = RequestContext {
            client_addr: from.parse().unwrap(),
            exposed: Some(Arc::clone(rule)),
        };
        let response = pipeline.handle(request, ctx).await;
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn a_stranger_gets_403_and_leaves_no_flow() {
        let (pipeline, store, _) = test_pipeline();
        let rule = paired_port();
        for path in [
            "/api.example.com/v1/users",
            "/v1/users",
            "/reroute.gate/trace",
            "/reroute.gate/ssl",
        ] {
            let (status, body) = get(&pipeline, &rule, PHONE, path).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
            assert!(
                body.contains("this device (192.168.1.44) is not paired with port 8888"),
                "{body}"
            );
        }
        assert!(store.is_empty());
        assert_eq!(store.trace_line_count(), 0);
    }

    #[tokio::test]
    async fn the_pair_route_answers_before_the_gate() {
        let (pipeline, _, devices) = test_pipeline();
        let rule = paired_port();
        let (status, body) = get(&pipeline, &rule, PHONE, "/reroute.gate/pair?token=wrong").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["ok"], false);
        assert!(devices.snapshot().devices.is_empty());

        let token = devices.snapshot().token;
        let (status, body) = get(
            &pipeline,
            &rule,
            PHONE,
            &format!("/reroute.gate/pair?token={token}&name=Pixel+8"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!({ "ok": true, "endpoint": "http://192.168.1.10:8888", "device": "192.168.1.44", "name": "Pixel 8" })
        );
        let listed = devices.snapshot().devices;
        assert_eq!(
            (
                listed.len(),
                listed[0].ip.to_string(),
                listed[0].name.as_str()
            ),
            (1, "192.168.1.44".to_string(), "Pixel 8")
        );
    }

    #[tokio::test]
    async fn a_paired_device_is_let_through_until_it_is_removed() {
        let (pipeline, store, devices) = test_pipeline();
        let rule = paired_port();
        devices
            .pair(
                &devices.snapshot().token,
                "192.168.1.44".parse().unwrap(),
                "",
            )
            .unwrap();

        // Nothing listens on port 1, so getting as far as trying is the proof.
        let (status, body) = get(&pipeline, &rule, PHONE, "/http://127.0.0.1:1/x").await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
        let flows = store.snapshot();
        assert_eq!(
            (flows.len(), flows[0].url.as_str(), flows[0].client.as_str()),
            (1, "http://127.0.0.1:1/x", "192.168.1.44")
        );
        // Another phone is still a stranger.
        assert_eq!(
            get(
                &pipeline,
                &rule,
                "192.168.1.45:50000",
                "/http://127.0.0.1:1/x"
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );

        devices.remove("192.168.1.44".parse().unwrap());
        assert_eq!(
            get(&pipeline, &rule, PHONE, "/http://127.0.0.1:1/x")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn a_port_open_to_everyone_asks_for_no_pairing() {
        let (pipeline, _, _) = test_pipeline();
        let open = Arc::new(ExposedPort {
            paired_only: false,
            ..(*paired_port()).clone()
        });
        assert_eq!(
            get(&pipeline, &open, PHONE, "/http://127.0.0.1:1/x")
                .await
                .0,
            StatusCode::BAD_GATEWAY
        );
    }

    #[tokio::test]
    async fn a_target_pointing_back_at_the_port_is_refused() {
        let (pipeline, _, _) = test_pipeline();
        let rule = paired_port();
        // By the name the client itself used for the Mac, and by the names for "this machine".
        for path in [
            "/192.168.1.10:8888/x",
            "/http://localhost:8888/x",
            "/127.0.0.1:8888/x",
            "/0.0.0.0:8888/x",
        ] {
            let (status, body) = get(&pipeline, &rule, "127.0.0.1:50000", path).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
            assert!(body.contains("round in a circle"), "{body}");
        }
    }

    #[test]
    fn redirects_and_cookies_point_back_at_the_port() {
        let seen = Target {
            scheme: "https".into(),
            host: "api.example.com".into(),
            port: Some(443),
            path: "/v1/login".into(),
            query: None,
        };
        let view = ClientView {
            prefix: "/api.example.com".into(),
            seen,
        };
        let location = |value: &str| view.location(value);
        // On the same server: the prefix the client used is put back in front.
        assert_eq!(
            location("/home?x=1").as_deref(),
            Some("/api.example.com/home?x=1")
        );
        assert_eq!(
            location("https://api.example.com/home").as_deref(),
            Some("/api.example.com/home")
        );
        assert_eq!(
            location("HTTPS://API.example.com").as_deref(),
            Some("/api.example.com/")
        );
        // To another server, scheme or port: that server's own prefix.
        assert_eq!(
            location("https://auth.example.com/login?next=%2F").as_deref(),
            Some("/auth.example.com/login?next=%2F")
        );
        assert_eq!(
            location("//cdn.example.com/a.js").as_deref(),
            Some("/cdn.example.com/a.js")
        );
        assert_eq!(
            location("http://api.example.com/plain").as_deref(),
            Some("/http://api.example.com/plain")
        );
        assert_eq!(
            location("https://api.example.com:8443?x=1").as_deref(),
            Some("/https://api.example.com:8443/?x=1")
        );
        // Relative paths already resolve under the prefix; other schemes are left alone.
        for untouched in [
            "next",
            "../up",
            "?page=2",
            "myapp://done",
            "mailto:a@example.com",
            "https://user@example.com/x",
        ] {
            assert_eq!(location(untouched), None, "{untouched}");
        }

        assert_eq!(
            view.cookie("id=1; Path=/; Domain=.example.com; Secure; HttpOnly; SameSite=Lax"),
            "id=1; Path=/api.example.com/; HttpOnly; SameSite=Lax"
        );
        assert_eq!(
            view.cookie("id=1; path=/v1; SameSite=None; secure; Max-Age=60"),
            "id=1; Path=/api.example.com/v1; Max-Age=60"
        );
        assert_eq!(
            view.cookie("id=a=b"),
            "id=a=b",
            "a cookie without a path already belongs to the request's own"
        );

        let mut headers = HeaderMap::new();
        headers.insert(LOCATION, HeaderValue::from_static("/home"));
        headers.append(SET_COOKIE, HeaderValue::from_static("a=1; Path=/"));
        headers.append(SET_COOKIE, HeaderValue::from_static("b=2; Secure"));
        view.apply(&mut headers);
        assert_eq!(headers[LOCATION], "/api.example.com/home");
        assert_eq!(
            headers.get_all(SET_COOKIE).iter().collect::<Vec<_>>(),
            ["a=1; Path=/api.example.com/", "b=2"]
        );
    }

    #[test]
    fn error_chain_includes_causes_once() {
        let inner =
            std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "connection refused");
        let outer = std::io::Error::other(inner);
        assert_eq!(error_chain(&outer), "connection refused");
    }
}
