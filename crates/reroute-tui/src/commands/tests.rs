//! Every command of the README's table parses and does what the table says; the waiting
//! commands go on when the host answers, with the app's toasts.

use super::*;
use crate::model::ui::ToolDraft;
use crate::msg::Msg;
use crate::views::test;
use crate::widgets::test::press_with;
use crossterm::event::{KeyCode, KeyModifiers};
use reroute_core::flow::{FlowDetail, FlowEvent};
use reroute_core::Settings;
use reroute_host::mcp::McpStatus;
use reroute_logic::command::{parse_command, Verb, VERBS};
use reroute_logic::mock_traffic::{Mock, MockOptions};
use reroute_logic::theme::{ThemeChoice, ThemeId};

fn toast(model: &Model) -> Option<&str> {
    model.ui.toast.as_ref().map(|t| t.text.as_str())
}

/// The rows of the README's command table, as written: the first cell and the second.
fn readme_rows() -> Vec<(String, String)> {
    let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md"))
        .expect("README.md at the root of the repository");
    let mut lines = readme
        .lines()
        .skip_while(|line| line.trim() != "| Command | Enter does |")
        .skip(2);
    let mut rows = Vec::new();
    for line in lines.by_ref() {
        let Some(inner) = line
            .trim()
            .strip_prefix('|')
            .and_then(|l| l.strip_suffix('|'))
        else {
            break;
        };
        let (command, does) = inner.split_once(" | ").expect("two cells");
        rows.push((command.trim().to_string(), does.trim().to_string()));
    }
    rows
}

/// What stands in for each placeholder of the table.
fn sample(place: &str) -> &'static str {
    match place {
        "<url>" => "api.shop.test/v1/home",
        "<file or folder>" => "~/mocks/home.json",
        "<host, host:port or url>" => "localhost:3000",
        "<port>" => "7777",
        "<host[:port]>" => "api.test:8443",
        "<#a>" => "#A",
        "<#b>" => "#B",
        "<host>" => "api.test",
        "<text>" => "cart",
        "<key>" => "session:token",
        other => panic!("no sample for {other}"),
    }
}

/// The lines a cell of the table stands for: each backticked form, its `[optional]` part
/// left out and put in, its `a / b / c` choices each in turn, its placeholders filled.
fn examples(cell: &str) -> Vec<String> {
    let forms: Vec<&str> = cell.split('`').skip(1).step_by(2).collect();
    if forms.is_empty() {
        assert_eq!(cell, "any other text");
        return vec!["checkout token".into()];
    }
    let mut lines = Vec::new();
    let mut before: Option<Verb> = None;
    for form in forms {
        // `capture pause` / `resume`: the bare word goes after the verb before it.
        let form = match before {
            Some(verb) if !form.contains(' ') && Verb::from_word(form).is_none() => {
                format!("{} {form}", verb.name())
            }
            _ => form.to_string(),
        };
        let verb = form.split(' ').next().unwrap_or("").to_string();
        before = Verb::from_word(&verb);
        let mut variants = vec![form.clone()];
        // `[port]`, `[text]`, `[mac / android / ios / agents]`: without, then each.
        if let (Some(open), Some(close)) = (form.find('['), form.find(']')) {
            let head = form[..open].trim_end().to_string();
            let inside = &form[open + 1..close];
            variants = vec![head.clone()];
            for word in inside.split(" / ") {
                let word = match word {
                    "port" => "3000",
                    "text" => "cart",
                    word => word,
                };
                variants.push(format!("{head} {word}"));
            }
        } else if form.contains(" / ") {
            // `theme dark / light / …`: the verb with each word.
            let mut words = form.split(" / ");
            let first = words.next().unwrap_or("").to_string();
            variants = vec![first];
            variants.extend(words.map(|word| format!("{verb} {word}")));
        }
        for line in variants {
            let filled: Vec<String> = line
                .split(' ')
                .map(|word| {
                    if word.starts_with('<') {
                        sample(word).to_string()
                    } else {
                        word.to_string()
                    }
                })
                .collect();
            lines.push(filled.join(" "));
        }
    }
    lines
}

/// `<host, host:port or url>` and `<file or folder>` hold spaces, and `<host[:port]>` a
/// bracket: they are filled before the words are split.
fn prefill(cell: &str) -> String {
    cell.replace(
        "<host, host:port or url>",
        sample("<host, host:port or url>"),
    )
    .replace("<file or folder>", sample("<file or folder>"))
    .replace("<host[:port]>", sample("<host[:port]>"))
}

/// `--mock --seed 40 --quiet`: forty flows, the sample rules, and settings, on capture.
pub(crate) fn model_with_flows(width: u16, height: u16) -> Model {
    let mut model = test::model(width, height);
    let mock = Mock::new(
        MockOptions {
            seed: 40,
            quiet: true,
            ..MockOptions::default()
        },
        1_700_000_000_000,
    );
    let events = mock
        .events()
        .try_recv()
        .expect("the mock replays its flows");
    let _ = model.flows.apply(vec![FlowEvent::Cleared]);
    let _ = model.flows.apply(events);
    model.app.settings = Some(Settings::default());
    model
}

fn model() -> Model {
    model_with_flows(120, 40)
}

/// Runs a line as Enter in the bar would, and says whether the command did what the
/// README's table says it does.
fn dispatch(line: &str) -> (Command, Model) {
    let mut model = model();
    // `#A` and `#B` are two captured flows; `diff` with no ids takes them selected.
    let (a, b) = (model.flows.order[0], model.flows.order[1]);
    let line = line
        .replace("#A", &format!("#{a}"))
        .replace("#B", &format!("#{b}"));
    let command = parse_command(&line)
        .command
        .unwrap_or_else(|| panic!("`{line}` is a whole command"));
    let _ = model.ui.select([a, b], Some(b));
    run_command(&mut model, command.clone(), None);
    (command, model)
}

fn assert_does(line: &str, command: &Command, model: &mut Model) {
    let requests = model.take_requests();
    let at = |tool| model.ui.view == View::Rule(tool);
    match command {
        Command::Capture { action } => {
            assert_eq!(model.ui.view, View::Capture, "{line}");
            match action {
                CaptureAction::Pause | CaptureAction::Resume => {
                    let on = *action == CaptureAction::Resume;
                    assert!(
                        matches!(requests.as_slice(), [HostRequest::SetCapturing(c)] if *c == on),
                        "{line}"
                    );
                    assert_eq!(
                        model.app.status.as_ref().unwrap().engine.capturing,
                        on,
                        "{line}"
                    );
                }
                CaptureAction::Clear => assert!(
                    matches!(requests.as_slice(), [HostRequest::ClearFlows(None)]),
                    "{line}"
                ),
                CaptureAction::Show => assert!(requests.is_empty(), "{line}"),
            }
        }
        Command::Find { text } => {
            assert!(model.ui.find_open, "{line}");
            assert_eq!(model.focus, crate::model::Focus::Find, "{line}");
            assert_eq!(model.ui.filter.text.text, *text, "{line}");
            assert_eq!(model.ui.filter.text.field, TextField::Any, "{line}");
        }
        Command::Jump { id } if model.flows.by_id.contains_key(id) => {
            assert_eq!(model.ui.focused_id, Some(*id), "{line}");
            assert_eq!(model.ui.selected(), [*id], "{line}");
        }
        Command::Jump { id } => {
            assert_eq!(
                toast(model),
                Some(format!("No flow #{id}").as_str()),
                "{line}"
            )
        }
        Command::Mock { url: None, .. } => assert!(at(RuleToolView::Mock), "{line}"),
        Command::Mock { path: None, .. } => assert!(
            matches!(
                requests.as_slice(),
                [HostRequest::GetFlow(_) | HostRequest::WriteMockFile(..)]
            ),
            "{line}"
        ),
        Command::Mock { .. } => assert!(
            matches!(requests.as_slice(), [HostRequest::ReadTextFile(path)] if path.ends_with("/mocks/home.json") && !path.starts_with('~')),
            "{line}"
        ),
        Command::Redirect { url: None, .. } => assert!(at(RuleToolView::Redirect), "{line}"),
        Command::Redirect { .. } => {
            let rules = model.app.rules.as_ref().unwrap();
            assert!(rules.redirects_enabled, "{line}");
            assert_eq!(rules.redirects[0].to_host, "localhost", "{line}");
            assert_eq!(rules.redirects[0].to_port, Some(3000), "{line}");
            assert!(
                matches!(requests.as_slice(), [HostRequest::SaveRulesTagged(..)]),
                "{line}"
            );
        }
        Command::Script { url: None } => assert!(at(RuleToolView::Script), "{line}"),
        Command::Script { .. } => {
            let rules = model.app.rules.as_ref().unwrap();
            assert!(rules.scripts_enabled, "{line}");
            assert_eq!(rules.scripts[0].matcher.url, "*://api.shop.test/v1/home");
            assert!(
                matches!(requests.as_slice(), [HostRequest::SaveRulesTagged(..)]),
                "{line}"
            );
        }
        Command::Store { key } => {
            assert!(at(RuleToolView::Script), "{line}");
            assert!(model.store.open, "{line}");
            assert_eq!(model.focus, crate::screens::script::store::FOCUS, "{line}");
            assert_eq!(model.store.want, *key, "{line}");
        }
        Command::ClearStore => {
            assert!(at(RuleToolView::Script) && model.store.open, "{line}");
            assert!(
                requests.iter().any(|r| matches!(r, HostRequest::KvClear)),
                "{line}: {requests:?}"
            );
        }
        Command::Expose { port: None, .. } => assert!(at(RuleToolView::Expose), "{line}"),
        Command::Expose { host, .. } => {
            let port = &model.app.rules.as_ref().unwrap().exposed_ports[0];
            assert_eq!(port.local_port, 7777, "{line}");
            match host {
                None => assert!(port.any_domain && port.paired_only, "{line}"),
                Some(_) => {
                    assert_eq!(port.remote_host, "api.test", "{line}");
                    assert_eq!(port.remote_port, 8443, "{line}");
                }
            }
            assert!(
                matches!(requests.as_slice(), [HostRequest::SaveRulesTagged(..)]),
                "{line}"
            );
        }
        Command::Pair { port } => {
            assert!(at(RuleToolView::Expose), "{line}");
            let request = model.ui.tool_request.as_ref().unwrap();
            assert_eq!(request.pair, Some(PairRequest { port: *port }), "{line}");
        }
        Command::Diff { a, .. } => {
            // Both read from the host first; Diff opens once they are in.
            let asked: Vec<u64> = requests
                .iter()
                .filter_map(|r| match r {
                    HostRequest::GetFlow(id) => Some(*id),
                    _ => None,
                })
                .collect();
            let (x, y) = (model.flows.order[0], model.flows.order[1]);
            assert_eq!(asked, [x.min(y), x.max(y)], "{line}");
            assert!(model.compare.pending_pair.is_some(), "{line} ({a:?})");
        }
        Command::Trace { text } => {
            assert_eq!(model.ui.view, View::Trace, "{line}");
            assert_eq!(model.ui.trace_filter.text, *text, "{line}");
        }
        Command::Connect { card } => {
            assert_eq!(model.ui.view, View::Connect, "{line}");
            assert_eq!(
                model.ui.connect_focus.part,
                card.map(connect_part),
                "{line}"
            );
        }
        Command::Skip { host: None } => {
            assert_eq!(
                model.ui.connect_focus.part,
                Some(ConnectPart::Skip),
                "{line}"
            )
        }
        Command::Skip { .. } => assert!(
            matches!(requests.as_slice(), [HostRequest::SaveSettings(s)] if s.ssl_exclude.contains(&"api.test".to_string())),
            "{line}"
        ),
        Command::Delegate { .. } => {
            assert!(
                matches!(requests.as_slice(), [HostRequest::GetMcpStatus]),
                "{line}"
            )
        }
        Command::Settings => {
            assert_eq!(
                model.ui.connect_focus.part,
                Some(ConnectPart::Settings),
                "{line}"
            )
        }
        Command::Theme { theme } => assert_eq!(model.theme, *theme, "{line}"),
        Command::Layout { layout } => {
            assert_eq!(model.ui.detail_layout, detail_layout(*layout), "{line}")
        }
        Command::Sources => assert!(!model.ui.sources_visible, "{line}"),
        Command::Follow { on } => assert_eq!(model.ui.follow, *on, "{line}"),
        Command::Update => {
            // The saved address is read first, then checked.
            assert!(
                matches!(requests.as_slice(), [HostRequest::LoadUpdatePrefs]),
                "{line}: {requests:?}"
            );
        }
    }
}

#[test]
fn every_command_of_the_readme_table_parses_and_does_what_it_says() {
    let rows = readme_rows();
    assert_eq!(
        rows.len(),
        32,
        "the README's command table changed: {rows:?}"
    );
    let mut verbs_seen: Vec<Verb> = Vec::new();
    let mut lines = 0;
    for (cell, does) in &rows {
        let shown = examples(&prefill(cell));
        assert!(!shown.is_empty(), "{cell}");
        for line in shown {
            let (command, mut model) = dispatch(&line);
            if let Some(verb) = parse_command(&line).verb {
                verbs_seen.push(verb);
            }
            assert_does(&format!("{line} ({does})"), &command, &mut model);
            lines += 1;
        }
    }
    assert!(lines >= 45, "{lines} lines");
    // Every verb the bar lists is in the table, and the table names no other.
    for info in VERBS {
        assert!(
            verbs_seen.contains(&info.verb),
            "{} is not in the README",
            info.verb.name()
        );
    }
}

fn detail(id: u64, model: &Model) -> FlowDetail {
    let summary = model.flows.by_id[&id].clone();
    FlowDetail {
        summary,
        request_headers: vec![],
        response_headers: vec![],
        request_body: None,
        response_body: None,
        status_text: None,
        upstream_url: None,
        requested_url: None,
    }
}

/// The newest answered flow of the mock, its URL without the scheme.
fn answered_flow(model: &Model) -> (u64, String) {
    let id = *model
        .flows
        .order
        .iter()
        .rev()
        .find(|id| {
            let f = &model.flows.by_id[*id];
            f.state == FlowState::Completed && f.status.is_some()
        })
        .unwrap();
    let flow = &model.flows.by_id[&id];
    (
        id,
        format!("{}{}", flow.host, flow.path.split('?').next().unwrap()),
    )
}

#[test]
fn mock_url_saves_the_last_answer_as_a_file_then_opens_the_rule() {
    let mut model = model();
    let (id, url) = answered_flow(&model);
    run_command(
        &mut model,
        Command::Mock {
            url: Some(url.clone()),
            path: None,
        },
        None,
    );
    let asked = model.take_requests();
    let newest = match asked.as_slice() {
        [HostRequest::GetFlow(newest)] => *newest,
        other => panic!("{other:?}"),
    };
    assert!(newest >= id);
    let answer = detail(newest, &model);
    model.update(Msg::Host(HostResult::FlowDetail {
        id: newest,
        detail: Some(Box::new(answer)),
    }));
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::WriteMockFile(_, _, extension)] if !extension.is_empty()
    ));
    model.update(Msg::Host(HostResult::MockFileWritten(Ok(
        "/data/mocks/m.json".into(),
    ))));
    let rules = model.app.rules.clone().unwrap();
    assert!(rules.mocks_enabled);
    let rule = &rules.mocks[0];
    assert_eq!(rule.matcher.url, format!("*://{url}"));
    assert!(
        matches!(&rule.target, MockTarget::File { path, managed: true } if path == "/data/mocks/m.json")
    );
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::SaveRulesTagged(..)]
    ));
    // Nothing opens before the save is through.
    assert_eq!(model.ui.view, View::Capture);
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        model.rules.next_tag,
        Ok(test::status(1)),
    )));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    assert_eq!(
        crate::screens::rules::test::request(&model)
            .unwrap()
            .rule_id
            .as_deref(),
        Some(rule.id.as_str())
    );
    assert_eq!(
        toast(&model),
        Some(format!("Mock on: ANY *://{url} answers with the answer of #{newest}").as_str())
    );
    assert!(model.command.waiting.is_empty());
}

#[test]
fn mock_url_with_nothing_captured_starts_an_empty_file() {
    let mut model = model();
    run_command(
        &mut model,
        Command::Mock {
            url: Some("nothing.test/a".into()),
            path: None,
        },
        Some("GET".into()),
    );
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::WriteMockFile(_, content, _)] if content.is_empty()
    ));
    model.update(Msg::Host(HostResult::MockFileWritten(Err(
        "disk full".into()
    ))));
    assert_eq!(
        toast(&model),
        Some("Could not save the mock's file: disk full")
    );
    assert!(model.command.waiting.is_empty());

    run_command(
        &mut model,
        Command::Mock {
            url: Some("nothing.test/a".into()),
            path: None,
        },
        Some("GET".into()),
    );
    model.update(Msg::Host(HostResult::MockFileWritten(Ok(
        "/m/x.json".into()
    ))));
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        model.rules.next_tag,
        Ok(test::status(1)),
    )));
    assert_eq!(
        toast(&model),
        Some("Mock on: GET *://nothing.test/a answers with an empty file, for now")
    );
}

#[test]
fn mock_to_a_path_tells_a_folder_from_a_file() {
    let mut model = model();
    run_command(
        &mut model,
        Command::Mock {
            url: Some("a.test/static/*".into()),
            path: Some("/srv/static/".into()),
        },
        None,
    );
    // A path ending in `/` is a folder without reading it.
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::SaveRulesTagged(..)]
    ));
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        model.rules.next_tag,
        Ok(test::status(1)),
    )));
    assert_eq!(
        toast(&model),
        Some("Mock on: ANY *://a.test/static/* answers from files in /srv/static")
    );

    run_command(
        &mut model,
        Command::Mock {
            url: Some("a.test/b".into()),
            path: Some("/srv/b".into()),
        },
        None,
    );
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::ReadTextFile(p)] if p == "/srv/b"
    ));
    model.update(Msg::Host(HostResult::TextFile {
        path: "/srv/b".into(),
        result: Err("Is a directory (os error 21)".into()),
    }));
    let rules = model.app.rules.clone().unwrap();
    assert!(matches!(&rules.mocks[0].target, MockTarget::Directory { path } if path == "/srv/b"));
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        model.rules.next_tag,
        Ok(test::status(1)),
    )));
    assert_eq!(
        toast(&model),
        Some("Mock on: ANY *://a.test/b answers from files in /srv/b")
    );
    assert_eq!(
        target_by_reading("/x/a.json".into(), &Err("nope".into())),
        MockTarget::File {
            path: "/x/a.json".into(),
            managed: false
        }
    );
}

#[test]
fn a_failed_save_opens_nothing() {
    let mut model = model();
    run_command(
        &mut model,
        Command::Script {
            url: Some("a.test/x".into()),
        },
        None,
    );
    let _ = model.take_requests();
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        model.rules.next_tag,
        Err("disk full".into()),
    )));
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(toast(&model), Some("Could not save rules: disk full"));
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::GetRules]
    ));
    assert!(model.command.waiting.is_empty());
}

#[test]
fn the_rule_commands_say_what_is_wrong_in_a_toast() {
    let mut model = model();
    run_command(
        &mut model,
        Command::Expose {
            port: Some(9090),
            host: None,
            host_port: None,
        },
        None,
    );
    assert_eq!(toast(&model), Some("Port 9090 is used by the proxy itself"));
    run_command(
        &mut model,
        Command::Expose {
            port: Some(7777),
            host: Some("a.test".into()),
            host_port: None,
        },
        None,
    );
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        model.rules.next_tag,
        Ok(test::status(1)),
    )));
    assert_eq!(toast(&model), Some("Exposed port :7777 → a.test:443"));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Expose));
    run_command(
        &mut model,
        Command::Expose {
            port: Some(7777),
            host: None,
            host_port: None,
        },
        None,
    );
    assert_eq!(toast(&model), Some("Port 7777 is already exposed"));

    run_command(
        &mut model,
        Command::Redirect {
            url: Some("a.test".into()),
            to: Some("   ".into()),
        },
        None,
    );
    assert_eq!(
        toast(&model),
        Some("Say where to send the requests: a host, host:port or a URL")
    );
    run_command(
        &mut model,
        Command::Redirect {
            url: Some("a.test/*".into()),
            to: Some("localhost:3000".into()),
        },
        Some("GET".into()),
    );
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        model.rules.next_tag,
        Ok(test::status(1)),
    )));
    assert_eq!(
        toast(&model),
        Some("Redirect on: GET *://a.test/* → localhost:3000")
    );

    let mut bare = Model::default();
    run_command(
        &mut bare,
        Command::Script {
            url: Some("a.test".into()),
        },
        None,
    );
    assert_eq!(toast(&bare), Some("The rules are not loaded yet"));
    run_command(
        &mut bare,
        Command::Skip {
            host: Some("a.test".into()),
        },
        None,
    );
    assert_eq!(toast(&bare), Some("The settings are not loaded yet"));
    run_command(&mut bare, Command::Jump { id: 9999 }, None);
    assert_eq!(toast(&bare), Some("No flow #9999"));
}

#[test]
fn skip_saves_the_host_without_its_port_and_says_so() {
    let mut model = model();
    run_command(
        &mut model,
        Command::Skip {
            host: Some("bank.test:443".into()),
        },
        None,
    );
    let sent = match model.take_requests().as_slice() {
        [HostRequest::SaveSettings(sent)] => sent.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(sent.ssl_exclude, ["bank.test"]);
    model.update(Msg::Host(HostResult::SettingsSaved {
        settings: sent,
        result: Ok(test::status(1)),
    }));
    assert_eq!(
        toast(&model),
        Some("bank.test is skipped: left encrypted from now on")
    );
    run_command(
        &mut model,
        Command::Skip {
            host: Some("bank.test".into()),
        },
        None,
    );
    assert_eq!(toast(&model), Some("bank.test is already skipped"));
}

fn mcp(enabled: bool, running: bool, error: Option<&str>) -> McpStatus {
    McpStatus {
        enabled,
        port: 9191,
        running,
        url: "http://127.0.0.1:9191/mcp".into(),
        error: error.map(String::from),
    }
}

#[test]
fn delegate_reads_the_endpoint_then_switches_it_and_says_where() {
    let mut model = model();
    run_command(&mut model, Command::Delegate { on: true }, None);
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::GetMcpStatus]
    ));
    model.update(Msg::Host(HostResult::McpStatus(Ok(mcp(
        false, false, None,
    )))));
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::SaveMcpPrefs(McpPrefs {
            enabled: true,
            port: 9191
        })]
    ));
    model.update(Msg::Host(HostResult::McpPrefsSaved(Ok(mcp(
        true, true, None,
    )))));
    assert_eq!(
        toast(&model),
        Some("AI agents connect at http://127.0.0.1:9191/mcp")
    );
    // Loaded now: straight to the save.
    run_command(&mut model, Command::Delegate { on: false }, None);
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::SaveMcpPrefs(McpPrefs { enabled: false, .. })]
    ));
    model.update(Msg::Host(HostResult::McpPrefsSaved(Ok(mcp(
        false, false, None,
    )))));
    assert_eq!(toast(&model), Some("AI agents: off"));
    run_command(&mut model, Command::Delegate { on: true }, None);
    model.update(Msg::Host(HostResult::McpPrefsSaved(Ok(mcp(
        true,
        false,
        Some("Port 9191 is already in use"),
    )))));
    assert_eq!(
        toast(&model),
        Some("AI agents could not start: Port 9191 is already in use")
    );
}

#[test]
fn theme_writes_the_shared_prefs() {
    let dir = std::env::temp_dir().join(format!("reroute-tui-wp10-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut model = Model::new(crate::prefs::Prefs::load(&dir));
    run_command(
        &mut model,
        parse_command("theme dim").command.unwrap(),
        None,
    );
    assert_eq!(model.theme, ThemeChoice::Theme(ThemeId::Dim));
    let again = crate::prefs::Prefs::load(&dir);
    assert_eq!(again.theme_choice(), ThemeChoice::Theme(ThemeId::Dim));
    let _ = std::fs::remove_dir_all(&dir);
}

fn alt(model: &mut Model, c: char) {
    model.update(Msg::Term(press_with(KeyCode::Char(c), KeyModifiers::ALT)));
}

#[test]
fn the_alt_keys_run_the_flow_verbs_for_the_focused_flow() {
    let mut model = model();
    let (id, _) = answered_flow(&model);
    // No flow focused: nothing.
    alt(&mut model, 'r');
    assert_eq!(model.ui.view, View::Capture);

    let _ = model.ui.select([id], Some(id));
    alt(&mut model, 'r');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Redirect));
    // The screen took the request as it opened (WP11).
    let request = crate::screens::rules::test::request(&model).unwrap();
    assert!(matches!(request.draft, Some(ToolDraft::Redirect { .. })));

    // The draft from the flow is not saved: leaving drops it through the bar (WP11).
    crate::screens::rules::test::leave(&mut model);
    alt(&mut model, 'w');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Script));

    // The mock waits for the flow's answer.
    crate::screens::rules::test::leave(&mut model);
    alt(&mut model, 's');
    assert!(model
        .take_requests()
        .iter()
        .any(|r| matches!(r, HostRequest::GetFlow(asked) if *asked == id)));
    let answer = detail(id, &model);
    model.update(Msg::Host(HostResult::FlowDetail {
        id,
        detail: Some(Box::new(answer)),
    }));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));

    // Diff with one flow: its answer goes left and Diff opens.
    crate::screens::rules::test::leave(&mut model);
    let _ = model.ui.select([id], Some(id));
    alt(&mut model, 'd');
    assert_eq!(model.ui.view, View::Diff);
    assert!(model
        .take_requests()
        .iter()
        .any(|r| matches!(r, HostRequest::GetFlow(asked) if *asked == id)));
}

#[test]
fn a_flows_matcher_and_a_typed_url_read_as_the_app_writes_them() {
    let m = matcher("api.test/v1/*", None);
    assert_eq!(m.url, "*://api.test/v1/*");
    assert_eq!(m.method, "ANY");
    assert_eq!(
        described(&matcher("api.test/a", Some("GET".into()))),
        "GET *://api.test/a"
    );
    assert_eq!(skipped_name(" api.test:443 "), "api.test");
    assert_eq!(skipped_name("api.test:"), "api.test:");
    assert!(is_quit(" QUIT "));
    assert!(!is_quit("quit now"));
}
