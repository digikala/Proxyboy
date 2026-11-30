//! Ties the pieces together: owns the listeners and applies settings and rule changes.

use crate::ca::{CaError, CertificateAuthority};
use crate::devices::DeviceAccess;
use crate::expose::{self, ExposeHandle};
use crate::forward::{self, ForwardHandle};
use crate::kv::KvStore;
use crate::network::{self, Network};
use crate::pipeline::Pipeline;
use crate::rules::{ExposedPort, Rules};
use crate::store::FlowStore;
use crate::upstream;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub port: u16,
    /// Listen on all interfaces so phones and emulators can connect.
    pub allow_lan: bool,
    /// Hosts (wildcards allowed) that are tunnelled without decrypting.
    pub ssl_exclude: Vec<String>,
    pub ignore_upstream_cert_errors: bool,
    pub max_flows: usize,
    /// Take trace lines that apps send to the proxy's `/trace` page.
    pub accept_trace_lines: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: 9090,
            allow_lan: true,
            ssl_exclude: Vec::new(),
            ignore_upstream_cert_errors: false,
            max_flows: 10_000,
            accept_trace_lines: true,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExposedListenerStatus {
    pub rule_id: String,
    pub local_port: u16,
    /// Why the port is not being served.
    pub error: Option<String>,
    /// The port is served, but requests will fail (for example the remote host does not resolve).
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub running: bool,
    pub capturing: bool,
    pub port: u16,
    /// Addresses a device can use to reach the proxy, best first: those of `networks`, then 127.0.0.1.
    pub addresses: Vec<String>,
    /// The networks other devices can reach this Mac on, best first. Empty while they may not connect.
    pub networks: Vec<Network>,
    pub error: Option<String>,
    pub exposed_listeners: Vec<ExposedListenerStatus>,
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Ca(#[from] CaError),
    #[error("cannot set up TLS: {0}")]
    Tls(String),
}

struct ExposeSlot {
    rule: ExposedPort,
    listener: Result<ExposeHandle, String>,
    /// Set when the remote host could not be resolved at the last check.
    warning: Option<String>,
}

struct Inner {
    settings: Settings,
    rules: Rules,
    forward: Option<ForwardHandle>,
    forward_error: Option<String>,
    exposed: Vec<ExposeSlot>,
}

pub struct Engine {
    ca: CertificateAuthority,
    store: Arc<FlowStore>,
    pipeline: Arc<Pipeline>,
    devices: Arc<DeviceAccess>,
    kv: Arc<KvStore>,
    inner: Mutex<Inner>,
}

impl Engine {
    /// Prepares the engine. Nothing listens until [`Engine::start`].
    /// `data_dir` holds the root certificate and its key.
    pub fn new(
        data_dir: &Path,
        settings: Settings,
        rules: Rules,
    ) -> Result<Arc<Self>, EngineError> {
        // Several TLS stacks share this process; make the provider choice explicit once.
        let _ = hudsucker::rustls::crypto::aws_lc_rs::default_provider().install_default();

        let ca = CertificateAuthority::load_or_create(&data_dir.join("ca"))?;
        let store = Arc::new(FlowStore::new(settings.max_flows));
        let client = upstream::build_client(settings.ignore_upstream_cert_errors)
            .map_err(|e| EngineError::Tls(e.to_string()))?;
        let devices = Arc::new(DeviceAccess::new());
        let kv = Arc::new(KvStore::new());
        let pipeline = Arc::new(Pipeline::new(
            Arc::clone(&store),
            client,
            ca.cert_pem.clone(),
            Arc::clone(&devices),
            Arc::clone(&kv),
        ));
        pipeline.set_rules(&rules);
        pipeline.configure(
            &settings.ssl_exclude,
            settings.port,
            settings.accept_trace_lines,
        );

        Ok(Arc::new(Self {
            ca,
            store,
            pipeline,
            devices,
            kv,
            inner: Mutex::new(Inner {
                settings,
                rules,
                forward: None,
                forward_error: None,
                exposed: Vec::new(),
            }),
        }))
    }

    pub fn ca(&self) -> &CertificateAuthority {
        &self.ca
    }

    pub fn store(&self) -> &Arc<FlowStore> {
        &self.store
    }

    /// The devices paired to use exposed ports, and the token they pair with.
    pub fn devices(&self) -> &Arc<DeviceAccess> {
        &self.devices
    }

    /// The key-value store scripts share. The host loads it from and saves it to
    /// `store.json`.
    pub fn kv(&self) -> &Arc<KvStore> {
        &self.kv
    }

    /// Console output of scripts with a sequence number above `after`.
    pub fn script_logs(&self, after: u64) -> Vec<crate::script::ScriptLogEntry> {
        self.pipeline.script_console().since(after)
    }

    pub fn clear_script_logs(&self) {
        self.pipeline.script_console().clear();
    }

    pub async fn settings(&self) -> Settings {
        self.inner.lock().await.settings.clone()
    }

    pub async fn rules(&self) -> Rules {
        self.inner.lock().await.rules.clone()
    }

    /// Starts the forward proxy and the exposed port listeners. Bind failures are reported
    /// through [`Engine::status`] rather than returned, so one busy port does not block the rest.
    pub async fn start(&self) -> EngineStatus {
        let mut inner = self.inner.lock().await;
        self.start_forward(&mut inner).await;
        self.sync_exposed(&mut inner, true).await;
        self.status_of(&inner)
    }

    pub async fn stop(&self) {
        let mut inner = self.inner.lock().await;
        if let Some(forward) = inner.forward.take() {
            forward.stop().await;
        }
        inner.exposed.clear();
    }

    pub async fn status(&self) -> EngineStatus {
        self.status_of(&*self.inner.lock().await)
    }

    pub async fn apply_settings(&self, settings: Settings) -> EngineStatus {
        let mut inner = self.inner.lock().await;
        let previous = std::mem::replace(&mut inner.settings, settings.clone());

        self.store.set_max_flows(settings.max_flows);
        self.pipeline.configure(
            &settings.ssl_exclude,
            settings.port,
            settings.accept_trace_lines,
        );
        if settings.ignore_upstream_cert_errors != previous.ignore_upstream_cert_errors {
            match upstream::build_client(settings.ignore_upstream_cert_errors) {
                Ok(client) => self.pipeline.set_client(client),
                Err(err) => tracing::error!("keeping the previous upstream client: {err}"),
            }
        }
        let rebind = settings.port != previous.port || settings.allow_lan != previous.allow_lan;
        if rebind || inner.forward.is_none() {
            if let Some(forward) = inner.forward.take() {
                forward.stop().await;
            }
            self.start_forward(&mut inner).await;
        }
        // Exposed port listeners bind to the same interface choice.
        self.sync_exposed(&mut inner, settings.allow_lan != previous.allow_lan)
            .await;
        self.status_of(&inner)
    }

    pub async fn apply_rules(&self, rules: Rules) -> EngineStatus {
        let mut inner = self.inner.lock().await;
        self.pipeline.set_rules(&rules);
        inner.rules = rules;
        self.sync_exposed(&mut inner, false).await;
        self.status_of(&inner)
    }

    fn bind_ip(settings: &Settings) -> IpAddr {
        IpAddr::V4(if settings.allow_lan {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        })
    }

    async fn start_forward(&self, inner: &mut Inner) {
        let addr = SocketAddr::new(Self::bind_ip(&inner.settings), inner.settings.port);
        let started = match TcpListener::bind(addr).await {
            Ok(listener) => forward::spawn(listener, &self.ca, Arc::clone(&self.pipeline)),
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
                Err(format!("Port {} is already in use", addr.port()))
            }
            Err(err) => Err(format!("Cannot listen on port {}: {err}", addr.port())),
        };
        match started {
            Ok(handle) => {
                inner.forward = Some(handle);
                inner.forward_error = None;
            }
            Err(message) => {
                inner.forward = None;
                inner.forward_error = Some(message);
            }
        }
    }

    /// Makes the running exposed port listeners match the enabled rules. Unchanged rules keep
    /// their listener (and open connections) unless `restart_all` is set.
    async fn sync_exposed(&self, inner: &mut Inner, restart_all: bool) {
        let wanted: Vec<ExposedPort> = if inner.rules.exposed_ports_enabled {
            inner
                .rules
                .exposed_ports
                .iter()
                .filter(|r| r.enabled && r.is_servable())
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        let mut kept = Vec::new();
        for slot in std::mem::take(&mut inner.exposed) {
            // Failed slots are retried: the port may have been freed since.
            if !restart_all && slot.listener.is_ok() && wanted.contains(&slot.rule) {
                kept.push(slot);
            }
        }
        // Old listeners are dropped (ports released) before new ones bind.
        let bind_ip = Self::bind_ip(&inner.settings);
        let mut started = Vec::new();
        for rule in wanted {
            if kept.iter().any(|slot| slot.rule == rule) {
                continue;
            }
            let listener = if rule.local_port == inner.settings.port {
                Err(format!(
                    "Port {} is used by the proxy itself",
                    rule.local_port
                ))
            } else {
                expose::spawn(rule.clone(), bind_ip, Arc::clone(&self.pipeline))
                    .await
                    .map_err(|err| match err.kind() {
                        std::io::ErrorKind::AddrInUse => {
                            format!("Port {} is already in use", rule.local_port)
                        }
                        std::io::ErrorKind::PermissionDenied => {
                            format!("No permission to use port {}", rule.local_port)
                        }
                        _ => err.to_string(),
                    })
            };
            started.push(rule.id.clone());
            kept.push(ExposeSlot {
                rule,
                listener,
                warning: None,
            });
        }

        // A misspelt remote host is the commonest mistake and otherwise only shows up as
        // a 502 on the first request, so look each new host up now. Hosts that failed
        // before are looked up again: a VPN may have come up since.
        let checks = kept.iter().map(|slot| {
            let check = slot.listener.is_ok()
                && (slot.warning.is_some() || started.contains(&slot.rule.id));
            async move {
                if check {
                    host_warning(&slot.rule).await
                } else {
                    None
                }
            }
        });
        let warnings = futures::future::join_all(checks).await;
        for (slot, warning) in kept.iter_mut().zip(warnings) {
            slot.warning = warning;
        }
        inner.exposed = kept;
    }

    fn status_of(&self, inner: &Inner) -> EngineStatus {
        let networks = if inner.settings.allow_lan {
            network::networks()
        } else {
            Vec::new()
        };
        let mut addresses: Vec<String> =
            networks.iter().map(|network| network.ip.clone()).collect();
        addresses.push("127.0.0.1".to_string());
        EngineStatus {
            running: inner.forward.is_some(),
            capturing: self.store.capturing(),
            port: inner.settings.port,
            addresses,
            networks,
            error: inner.forward_error.clone(),
            exposed_listeners: inner
                .exposed
                .iter()
                .map(|slot| ExposedListenerStatus {
                    rule_id: slot.rule.id.clone(),
                    local_port: slot.rule.local_port,
                    error: slot.listener.as_ref().err().cloned(),
                    warning: slot.warning.clone(),
                })
                .collect(),
        }
    }
}

/// Returns a warning when any of the rule's remote hosts has no address. Only a definite
/// "no such host" counts; a slow resolver gets the benefit of the doubt.
async fn host_warning(rule: &ExposedPort) -> Option<String> {
    let lookups = rule.remotes().into_iter().map(|remote| async move {
        let lookup = tokio::net::lookup_host((remote.host.as_str(), remote.port));
        let found = match tokio::time::timeout(Duration::from_secs(3), lookup).await {
            Ok(Ok(addresses)) => addresses.count() > 0,
            Ok(Err(_no_such_host)) => false,
            Err(_timed_out) => true,
        };
        (!found).then_some(remote.host)
    });
    let missing: Vec<String> = futures::future::join_all(lookups)
        .await
        .into_iter()
        .flatten()
        .collect();
    (!missing.is_empty()).then(|| format!("Host not found: {}", missing.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A settings.json with trace lines switched off.
    const SETTINGS: &str = r#"{
  "port": 8899,
  "allowLan": false,
  "sslExclude": ["*.apple.com", "*.icloud.com"],
  "ignoreUpstreamCertErrors": true,
  "maxFlows": 5000,
  "acceptTraceLines": false
}"#;

    #[test]
    fn settings_load_and_are_written_back_under_the_same_names() {
        let settings: Settings = serde_json::from_str(SETTINGS).unwrap();
        assert_eq!(
            settings,
            Settings {
                port: 8899,
                allow_lan: false,
                ssl_exclude: vec!["*.apple.com".into(), "*.icloud.com".into()],
                ignore_upstream_cert_errors: true,
                max_flows: 5000,
                accept_trace_lines: false
            }
        );

        let saved = serde_json::to_string_pretty(&settings).unwrap();
        assert!(saved.contains("\"acceptTraceLines\": false"), "{saved}");
        assert_eq!(serde_json::from_str::<Settings>(&saved).unwrap(), settings);
    }
}
