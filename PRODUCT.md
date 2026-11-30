# Product

## Platform

macOS desktop (native app)

## Users

Developers debugging their own app's API traffic on macOS and QA / mobile testers working with phones, emulators, and paired devices are the primary audiences, in equal measure. They come to Reroute while building or testing an app whose traffic they need to see, replay, or change — often before a server behavior exists, or while a device is on the local network.

## Product Purpose

Reroute is a macOS HTTP(S) debugging proxy: "the gate your app's traffic runs through." It captures an app's API calls as flows, answers matching requests from local files, sends them to other servers, changes them with JavaScript scripts, exposes remote servers on local ports, and lets coding agents inspect traffic and manage rules. Success is seeing and controlling an app's traffic without changing the app or its server, with rules and captured evidence available in one window.

The desktop app is one native Rust program (macOS 13+): a GPUI and gpui-component window (`crates/reroute-app`) on the shell logic (`crates/reroute-host`) and the engine (`crates/reroute-core`). Windows builds are paused. The website, under `site/` in this repository and published at https://digikala.github.io/reroute/, is part of the same product: landing page, user guide at `/docs`, and update endpoint at `/api/latest`.

## Positioning

- Every tool is a verb, and the verb is also its command in the ⌘K command bar: `capture`, `find`, `mock`, `redirect`, `script`, `expose`, `pair`, `diff`, `trace`, `connect`, `skip`, `delegate`, `settings`. A rule can be made from a captured flow in one command.
- Capture is the home view; tools open as screens in the same window frame, with a live rules strip showing active tools. The inspector shows which rules touched a flow.
- Trace lines sent by an app are listed together with flows in event order, so a line such as "new checkout is on" sits above the calls it led to.
- Exposed ports need no certificate on the client: a port can serve one remote host, several hosts selected by a request header, or any host named in the request path, optionally restricted to devices paired by QR code.
- An opt-in MCP endpoint (`http://127.0.0.1:9191/mcp`) lets coding agents read traffic and save rules; rules an agent saves appear in the window at once.

## Operating Context

- The proxy listens on port 9090 by default. `connect` trusts the root certificate on the Mac, switches the macOS system proxy, sets the proxy and certificate on Android devices over adb, installs the certificate on iOS simulators, and gives the steps for a real iPhone or iPad. Apps with certificate pinning need their hosts skipped.
- The window is one frame — top bar, view, status bar — with sources on the left, flows in the middle, and the inspector on the right by default (also bottom or hidden). Rule screens edit a draft: the switch applies at once, other changes on Save.
- All settings, rules, mock files, certificate, paired devices, and the script store (`store.json`) live in `~/Library/Application Support/Reroute/`. The root certificate's private key never leaves the Mac. Flows and trace lines are in memory only and are gone when the app quits.
- Updates: the app checks the configured server shortly after launch and every 6 hours, announces a newer version in the status bar, and downloads the zip itself because the app is not notarized. Releases and change logs are the repository's GitHub releases; the website on GitHub Pages builds the feed from them when its Pages workflow runs (by hand after a release, and daily).
- Developer workflows: `cargo run -p reroute-app` runs the app; with `-- --mock` it runs against generated traffic on a scratch data folder, with every operation that would change the machine faked; `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo fmt --all --check` are the checks (the website repository has its own `bun test`); `cargo xtask bundle` exports the release app. The headless engine runs with `cargo run -p reroute-core --example headless`.

## Capabilities and Constraints

- Capabilities: capture and inspect HTTP/HTTPS flows (headers, query, body, cookies, auth, JSON tree), full-text find, mock local files/folders with optional delay, redirect scheme/host/port/path/query, JavaScript scripts with a console and a persistent key-value store (`reroute.store`, shown in a Store panel), exposed ports with host selection and QR pairing, JSON diff, trace lines, certificate/device setup, skipped hosts, themes, updates, and the agent endpoint.
- Scripts run in a sandbox: no network, timers, imports, or file access other than `bodyFilePath`; calls stop after 5 seconds; bodies over 20 MB skip the script; a failed script leaves the traffic unchanged. Mock answers do not pass through `onResponse`.
- Upstream connections use HTTP/1.1; clients may speak HTTP/2 to the proxy. Exposed ports do not carry WebSockets. A line can be 256 KB at most; the newest 10,000 trace lines are kept.
- The MCP endpoint is off until switched on, listens only on 127.0.0.1, refuses requests with an `Origin` header, and has no password. Agents can read and change the script store. Settings, the macOS system proxy, device/certificate setup, and updates are not exposed to agents.
- Not included yet, and not to be invented: breakpoints, request compose/repeat, WebSocket message inspection, throttling, and HAR export.
- Undecided facts: none recorded. Undocumented choices should be left open rather than filled in.

## Brand Commitments

- The product is **Reroute**: capital P in prose, lowercase `reroute` in the wordmark, commands, and identifiers. Tagline: "The gate your app's traffic runs through."
- One word per tool, with corresponding screen titles (Mocks, Redirects, Scripting, Exposed ports, Diff, Trace, Connect) and flow tags (`mock`, `redirect`, `script`, `expose`).
- A captured request and its response is a **flow**; "verb" means a tool, never an HTTP method (the column is headed METHOD). "Answer without the server" is the script mode that skips the server. The script API keeps `onRequest` / `onResponse` and HTTP's own words.
- Voice in documentation and UI copy: descriptive, terse, sentence case.

## Evidence on Hand

- `README.md` is the full product brief and user guide: commands, keys, data paths, script API, trace format, agent tools, pairing, and limits. In the website repository, `README.md` and `src/docs.ts` document the site, its guide, and the release feed.
- `docs/redesign/` holds the approved new word set, screen artboards, rendered references, and icon. Design source and reference captures are evidence of decisions already made, not of future features.
- `crates/reroute-app/src/mock_traffic.rs` provides runnable generated traffic (the `--mock` flag); unit and end-to-end tests pin the command grammar, filters, engine behavior, and update contract.
- Absences future work must not fabricate: no named customers, testimonials, usage numbers, benchmarks, or pricing exist in the repository; the license is MIT (`LICENSE`). Website screenshots show the current window against the mock backend, in both themes.

## Product Principles

1. One window, one verb per job: capture is home, and every tool is reachable as a command from the bar.
2. Change traffic without changing the app or its server: rules work on captured traffic and can be created from a flow in a single step.
3. Devices and agents are part of the workflow: phones, simulators, and coding agents use the same proxy and see the same traffic.
4. Local-first and opt-in: the certificate and data stay on the Mac, and the agent endpoint is off until enabled.
5. Words are a contract: the verb vocabulary is the same across the app, guide, and website.

## Accessibility & Inclusion

Keyboard-first operation is documented (⌘K, ⌘F, ⌘⌫, ⌘,, ⌘N/⌘S, Esc, ⌥S/R/W/D, Space, Delete). The redesign brief requires real controls, labels on inputs, aria-labels on icon-only buttons, a visible focus ring, and keyboard-navigable tables. No formal accessibility standard was established as a product requirement.
