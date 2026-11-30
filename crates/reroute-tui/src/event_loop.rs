//! The loop (ARCHITECTURE.md D2, PLAN.md section 4): one task owns the terminal and the
//! model, and selects over the terminal's events, the flow batches, the host's answers,
//! what an agent changed, the paired devices and the tick. Draws only when the model is
//! dirty; sends what the model asked of the host after every message.
//!
//! The startup of the app's `main.rs` (`connect`) is here too: load status, rules and
//! settings; once that answered, follow what an agent changes, start the flow stream, log
//! what came up, load the update settings, the paired devices and the MCP status.

use std::io;
use std::time::Duration;

use crossterm::event::EventStream;
use futures::StreamExt as _;
use reroute_core::flow::FlowEvent;
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::MissedTickBehavior;

use crate::frame;
use crate::host::{self, Channels, Host};
use crate::model::app::AppModel;
use crate::model::{Model, TICK_MS};
use crate::msg::{HostRequest, HostResult, Msg};
use crate::terminal::Guard;

/// What the loop does after a message besides drawing: the host calls the model asked
/// for, and whether the first load just succeeded (the rest of the startup follows).
#[derive(Debug, Default)]
pub struct After {
    pub requests: Vec<HostRequest>,
    pub connected: bool,
}

/// Applies one message to the model, with what `connect` of the app does around the
/// first load's answer. Synchronous: everything that needs the host comes back in
/// `After`.
pub fn step(model: &mut Model, msg: Msg) -> After {
    let mut after = After::default();
    let failed_load = match &msg {
        Msg::Host(result) => {
            host::log_answer(result);
            match result {
                HostResult::Loaded(Ok(_)) => {
                    after.connected = true;
                    None
                }
                HostResult::Loaded(Err(error)) => Some(error.clone()),
                _ => None,
            }
        }
        _ => None,
    };
    model.update(msg);
    if let Some(error) = failed_load {
        model.toast(format!("Could not reach the proxy engine: {error}"));
    }
    after.requests = model.take_requests();
    after
}

/// The log line of the app once the window is connected.
pub fn connected_line(app: &AppModel) -> String {
    let status = app.status.as_ref().map(|status| &status.engine);
    let proxy = match status {
        Some(status) if status.running => format!("listening on port {}", status.port),
        _ => format!(
            "not running ({})",
            status
                .and_then(|status| status.error.as_deref())
                .unwrap_or("unknown")
        ),
    };
    let count = |len: fn(&reroute_core::Rules) -> usize| app.rules.as_ref().map_or(0, len);
    format!(
        "UI connected: proxy {proxy}, {} mocks, {} redirects, {} scripts, {} exposed ports",
        count(|rules| rules.mocks.len()),
        count(|rules| rules.redirects.len()),
        count(|rules| rules.scripts.len()),
        count(|rules| rules.exposed_ports.len()),
    )
}

/// Runs until the model says quit or the terminal's event stream ends.
pub async fn run(
    terminal: &mut Guard,
    model: &mut Model,
    host: &Host,
    channels: Channels,
) -> io::Result<()> {
    let Channels {
        mut results,
        mut changes,
        mut devices,
        mut store,
    } = channels;
    // The sender is kept here so the arm stays quiet, not closed, until the stream starts.
    let (flows_tx, mut flows) = unbounded_channel::<Vec<FlowEvent>>();
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(TICK_MS));
    // A busy loop catches up with one tick, not a burst of them.
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // app.ts follows an agent's changes only once `load` has set its state, so a change
    // arriving meanwhile is not overwritten by older values.
    let mut connected = false;

    host.load();
    loop {
        if model.dirty {
            terminal.draw(|f| frame::draw(f, model))?;
            model.dirty = false;
        }
        let msg = tokio::select! {
            event = events.next() => match event {
                Some(event) => Msg::Term(event?),
                None => break,
            },
            Some(mut batch) = flows.recv() => {
                // Whatever queued up while the loop was busy goes in the same update.
                while let Ok(more) = flows.try_recv() {
                    batch.extend(more);
                }
                Msg::Flows(batch)
            }
            Some(result) = results.recv() => Msg::Host(result),
            Some(change) = changes.recv(), if connected => Msg::External(change),
            Some(list) = devices.recv(), if connected => Msg::Host(HostResult::Devices(list)),
            Some(()) = store.recv() => {
                // A script writing on every request: one refresh for the whole burst.
                while store.try_recv().is_ok() {}
                Msg::Host(HostResult::KvChanged)
            }
            _ = tick.tick() => Msg::Tick,
        };
        let after = step(model, msg);
        if after.connected && !connected {
            connected = true;
            host.start_flow_stream(flows_tx.clone());
            Host::log("info", &connected_line(&model.app));
            // Updates are a side matter: trouble here is logged and never shown.
            host.load_update_prefs();
            host.get_devices();
            host.get_mcp_status();
        }
        for request in after.requests {
            host.send(request);
        }
        if model.quit {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use crate::msg::Loaded;
    use reroute_core::engine::EngineStatus;
    use reroute_core::{Rules, Settings};
    use reroute_host::ProxyStatus;

    fn status(running: bool, error: Option<&str>) -> ProxyStatus {
        ProxyStatus {
            engine: EngineStatus {
                running,
                capturing: true,
                port: 9090,
                addresses: vec![],
                networks: vec![],
                error: error.map(str::to_string),
                exposed_listeners: vec![],
            },
            system_proxy_enabled: false,
        }
    }

    fn loaded(status: ProxyStatus) -> Msg {
        Msg::Host(HostResult::Loaded(Ok(Loaded {
            status,
            rules: Rules::default(),
            settings: Settings::default(),
        })))
    }

    #[test]
    fn the_first_load_connects_and_fills_the_model() {
        let mut model = Model::default();
        let after = step(&mut model, loaded(status(true, None)));
        assert!(after.connected);
        assert!(after.requests.is_empty());
        assert!(model.app.status.is_some() && model.app.rules.is_some());
        assert!(model.dirty);
        assert_eq!(
            connected_line(&model.app),
            "UI connected: proxy listening on port 9090, 0 mocks, 0 redirects, 0 scripts, 0 exposed ports"
        );
    }

    #[test]
    fn a_failed_load_says_so_and_does_not_connect() {
        let mut model = Model::default();
        let after = step(
            &mut model,
            Msg::Host(HostResult::Loaded(Err("the engine stopped".into()))),
        );
        assert!(!after.connected);
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Could not reach the proxy engine: the engine stopped")
        );
    }

    #[test]
    fn a_port_in_use_is_shown_not_fatal() {
        let mut model = Model::default();
        let after = step(
            &mut model,
            loaded(status(false, Some("port 9090 is in use"))),
        );
        assert!(after.connected);
        assert_eq!(
            connected_line(&model.app),
            "UI connected: proxy not running (port 9090 is in use), 0 mocks, 0 redirects, 0 scripts, 0 exposed ports"
        );
    }

    #[test]
    fn a_flow_batch_is_drawn_and_requests_come_back_to_the_loop() {
        let mut model = Model {
            dirty: false,
            ..Model::default()
        };
        let after = step(
            &mut model,
            Msg::Flows(vec![FlowEvent::Upsert {
                flows: vec![
                    flow(1, "a.test", "http", Some(200)),
                    flow(2, "b.test", "https", None),
                ],
            }]),
        );
        assert!(!after.connected && after.requests.is_empty());
        assert_eq!(model.flows.order, [1, 2]);
        assert!(model.dirty);

        let after = step(
            &mut model,
            Msg::Host(HostResult::RulesSavedTagged(0, Err("disk full".into()))),
        );
        assert!(matches!(after.requests.as_slice(), [HostRequest::GetRules]));
        assert!(model.take_requests().is_empty());
    }
}
