//! The one fixture of the suite: the model as `proxyboy --mock --seed 40 --quiet` starts
//! it (the first load answered, the mock's first batch of flows replayed through the
//! loop's `step`), and a host that answers what the model asks as `host.rs` would under
//! `--mock`, from the same `Mock`. No engine is started.

use std::collections::VecDeque;

use crossterm::event::{Event, KeyCode, KeyModifiers};
use proxyboy_core::Settings;
use proxyboy_host::ProxyStatus;
use proxyboy_logic::mock_traffic::{default_rules, Mock, MockOptions};

use crate::event_loop::step;
use crate::model::Model;
use crate::msg::{HostRequest, HostResult, Loaded, Msg};
use crate::theme::Theme;
use crate::views::test::status;
pub use crate::widgets::test::redact_clock;
use crate::widgets::test::{press, press_with, render, theme};

/// When the mock's flows were made: fixed, so the snapshots are too.
pub const NOW: u64 = 1_700_000_000_000;

/// Forty flows of every kind and the trace lines between them, no live traffic.
pub fn mock() -> Mock {
    Mock::new(
        MockOptions {
            seed: 40,
            quiet: true,
            ..MockOptions::default()
        },
        NOW,
    )
}

/// The host of a test run: the mock's flows, files and searches, the rules as last saved,
/// a Mac on Wi-Fi and a VPN. Answers come back through `step`, as the loop sends them.
pub struct FakeHost {
    pub mock: Mock,
    pub status: ProxyStatus,
    /// Every request the model made, in order, by its variant's name.
    pub asked: Vec<String>,
    queue: VecDeque<HostRequest>,
}

impl FakeHost {
    pub fn new() -> Self {
        FakeHost {
            mock: mock(),
            status: status(2),
            asked: Vec::new(),
            queue: VecDeque::new(),
        }
    }

    /// One message through the loop's `step`, then every host call it led to answered
    /// until the model asks nothing more.
    pub fn send(&mut self, model: &mut Model, msg: Msg) {
        let after = step(model, msg);
        self.queue.extend(after.requests);
        self.drain(model);
    }

    pub fn drain(&mut self, model: &mut Model) {
        // Requests the model made outside `step` (a test poking the model directly).
        self.queue.extend(model.take_requests());
        let mut rounds = 0;
        while let Some(request) = self.queue.pop_front() {
            rounds += 1;
            assert!(rounds < 1000, "the model keeps asking the host");
            self.asked.push(name(&request));
            if let Some(result) = self.answer(request) {
                let after = step(model, Msg::Host(result));
                self.queue.extend(after.requests);
            }
            // What the mock changed (a clear) comes down its stream, as the loop's flow arm.
            while let Ok(batch) = self.mock.events().try_recv() {
                let after = step(model, Msg::Flows(batch));
                self.queue.extend(after.requests);
            }
        }
    }

    /// `host.rs`'s answer under `--mock`; None for calls that answer nothing (capture on
    /// or off, a clear, whose flows come down the stream) and for what no test here needs.
    fn answer(&mut self, request: HostRequest) -> Option<HostResult> {
        let status = self.status.clone();
        Some(match request {
            HostRequest::GetStatus => HostResult::Status(Ok(status)),
            HostRequest::GetFlow(id) => HostResult::FlowDetail {
                id,
                detail: self.mock.get_flow(id).map(Box::new),
            },
            HostRequest::Search { query, scope } => HostResult::Search {
                result: Ok(self.mock.search(&query, scope)),
                query,
                scope,
            },
            HostRequest::SetCapturing(capturing) => {
                self.mock.set_capturing(capturing);
                self.status.engine.capturing = capturing;
                return None;
            }
            HostRequest::ClearFlows(ids) => {
                self.mock.clear(ids);
                return None;
            }
            HostRequest::SaveRulesTagged(rules, tag) => {
                self.mock.set_rules(rules);
                HostResult::RulesSavedTagged(tag, Ok(status))
            }
            HostRequest::WriteMockFile(rule, content, extension) => {
                HostResult::MockFileWritten(Ok(self
                    .mock
                    .write_mock_file(&rule, content, &extension)))
            }
            HostRequest::WriteMockFileTagged(rule, content, extension, tag) => {
                HostResult::MockFileWrittenTagged(
                    tag,
                    Ok(self.mock.write_mock_file(&rule, content, &extension)),
                )
            }
            HostRequest::ReadTextFile(path) => HostResult::TextFile {
                result: self.mock.read_text_file(&path),
                path,
            },
            HostRequest::GetScriptLogs(_) => HostResult::ScriptLogs(Vec::new()),
            HostRequest::GetCaInfo => HostResult::CaInfo(Ok(self.mock.ca_info())),
            HostRequest::ListAndroidDevices => {
                HostResult::AndroidDevices(Ok(self.mock.android_devices()))
            }
            HostRequest::ListIosSimulators => {
                HostResult::IosSimulators(Ok(self.mock.ios_simulators()))
            }
            _ => return None,
        })
    }
}

/// The name of a request's variant, for `FakeHost::asked`.
fn name(request: &HostRequest) -> String {
    let text = format!("{request:?}");
    text.split(['(', ' ', '{'])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// The model of `proxyboy --mock --seed 40 --quiet` at `width` x `height`, started the way
/// the loop starts it, and its host.
pub fn started(width: u16, height: u16) -> (Model, FakeHost) {
    let mut host = FakeHost::new();
    let mut model = Model::default();
    model.app.is_mock = true;
    host.send(&mut model, Msg::Term(Event::Resize(width, height)));
    host.send(
        &mut model,
        Msg::Host(HostResult::Loaded(Ok(Loaded {
            status: host.status.clone(),
            rules: default_rules(),
            settings: Settings::default(),
        }))),
    );
    let first = host
        .mock
        .events()
        .try_recv()
        .expect("the mock replays its flows");
    host.send(&mut model, Msg::Flows(first));
    // Drawn once, so the mouse has its map and the views their sizes.
    let _ = shot(&mut model);
    (model, host)
}

/// `id` focused and its detail loaded: chosen on one tick, asked for on the next.
pub fn with_flow(model: &mut Model, host: &mut FakeHost, id: u64) {
    let _ = model.ui.select([id], Some(id));
    host.send(model, Msg::Tick);
    host.send(model, Msg::Tick);
    assert!(model.inspector.detail.is_some(), "the detail arrived");
}

/// The first flow with a JSON answer of some length: the inspector has the most to show.
pub fn json_flow(host: &FakeHost, model: &Model) -> u64 {
    model
        .flows
        .order
        .iter()
        .copied()
        .find(|id| {
            host.mock.get_flow(*id).is_some_and(|d| {
                let json = d.response_headers.iter().any(|h| {
                    h.name.eq_ignore_ascii_case("content-type") && h.value.contains("json")
                });
                let long = d
                    .response_body
                    .as_ref()
                    .and_then(|b| b.text.as_deref())
                    .is_some_and(|t| t.len() > 40);
                json && long
            })
        })
        .expect("the mock has a JSON answer")
}

/// The frame in the dark theme, the clock redacted.
pub fn shot(model: &mut Model) -> String {
    shot_in(model, &theme())
}

pub fn shot_in(model: &mut Model, theme: &Theme) -> String {
    let (w, h) = model.size;
    redact_clock(&render(w, h, |f| {
        crate::views::frame::draw(f, model, theme)
    }))
}

// ------------------------------------------------------------------ keys, as the loop

pub fn key(model: &mut Model, host: &mut FakeHost, code: KeyCode) {
    host.send(model, Msg::Term(press(code)));
}

pub fn ctrl(model: &mut Model, host: &mut FakeHost, c: char) {
    host.send(
        model,
        Msg::Term(press_with(KeyCode::Char(c), KeyModifiers::CONTROL)),
    );
}

pub fn typed(model: &mut Model, host: &mut FakeHost, text: &str) {
    for c in text.chars() {
        key(model, host, KeyCode::Char(c));
    }
}
