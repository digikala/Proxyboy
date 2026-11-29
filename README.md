# Proxyboy

[![Latest release](https://img.shields.io/github/v/release/hexboy/Proxyboy)](https://github.com/hexboy/Proxyboy/releases/latest)
[![License](https://img.shields.io/github/license/hexboy/Proxyboy)](LICENSE)
[![Website](https://img.shields.io/website?url=https%3A%2F%2Fhexboy.github.io%2FProxyboy-website%2F&label=website)](https://hexboy.github.io/Proxyboy-website/)

The gate your app's traffic runs through.

An HTTP(S) debugging proxy for macOS and Windows: capture your app's API calls, answer them from local files, send them to other servers, change them with JavaScript scripts, and expose remote servers on local ports.

Website: <https://hexboy.github.io/Proxyboy-website/>, with the change log and the user guide.

Built with Tauri (Rust engine, React UI).

## Download

**[Download the latest Proxyboy](https://github.com/hexboy/Proxyboy/releases/latest)**: on the release page, pick the file for your machine under Assets.

| Machine | File |
| --- | --- |
| Apple silicon Mac, macOS 13 or later | `Proxyboy-<version>-arm64.zip` |
| Windows, x64-based processor | `Proxyboy-<version>-windows-x64-setup.exe` |

### macOS

Unzip the file, drag **Proxyboy.app** to Applications and open it. The app is not notarized, so if macOS says it "is damaged and can't be opened", run this in Terminal and open it again:

```bash
xattr -dr com.apple.quarantine /Applications/Proxyboy.app
```

### Windows

Run the installer. It is not signed, so Windows may show "Windows protected your PC": choose **More info**, then **Run anyway**. It installs for your user only and needs no administrator rights.

The Windows version is new and experimental. Releases carry the x64 build only; to check which processor you have, open Settings → System → About and read "System type". For Windows on ARM, build it yourself (see [Windows](#windows-experimental) under Run).

Once installed, the app tells you about newer versions and downloads them itself (see [Updates](#updates)).

## Features

Every tool is a verb, and the verb is also its command in the command bar (⌘K).

- **`capture`**: record HTTP and HTTPS traffic. Each captured request with its response is a flow. The flow table has sorting, resizable columns and optional columns (client, start time, request size); the sources column groups flows by app, device and host; the inspector shows summary, headers, query, body, cookies and auth, and JSON as a tree.
- **`find`**: the find row (⌘F; hidden until used) filters by protocol, type and status and can search inside every flow (headers and bodies, including compressed ones). Each request and response pane has its own find box (⌘F) with match count and next/previous.
- **`mock`**: answer matching requests from a local file (plain body, or a full HTTP message with status and headers) or a folder, with an optional delay. The Mocks screen has an editor for the file.
- **`redirect`**: send matching requests to a different scheme, host, port, path or query. A rule for everything below a path (`/v1/*`) moves that path and keeps the rest. The Redirects screen shows a captured flow's address before and after.
- **`script`**: JavaScript `onRequest` / `onResponse` functions that change matching traffic, with a console for `console.log` output (see below).
- **`expose`**: forward a local port to a remote host, no certificate needed on the client. One port can serve several hosts, chosen per request with a header, or any host at all, named at the start of the request's path (see below).
- **`pair`**: limit an exposed port to devices that paired by scanning a QR code (see below).
- **`diff`**: two JSON documents side by side, with added, removed and changed values, next/previous difference and the path of each one. Member order is ignored and arrays are aligned item by item, so one inserted item shows as one addition. Each side is a captured flow, pasted text or a file; with two flows selected, right-click to diff their answers or their requests.
- **`trace`**: your app can send trace lines to Proxyboy; the Trace screen lists them between the flows, in the order things happened (see below).
- **`connect`**: trust the root certificate on this Mac, switch the macOS system proxy, set the proxy and push the certificate on Android devices over adb, install the certificate on iOS simulators, and the steps for a real iPhone or iPad.
- **`skip`**: hosts left encrypted, for apps with certificate pinning.
- **`delegate`**: an optional endpoint that lets coding agents on this Mac read captured traffic and manage rules (see AI agents below).
- **Themes**: dark, light, dim, high contrast, paper and tide, or matching macOS (`theme dark`, `theme light`, `theme dim`, `theme contrast`, `theme paper`, `theme tide`, `theme system`). Until one is chosen, the app follows macOS.
- **Updates**: the app asks an update server for the latest version, announces a newer one in the status bar and downloads its zip (see below).

Not included yet: breakpoints, request compose/repeat, WebSocket message inspection, throttling, HAR export.

## How you use it

The window has one frame: the top bar, the view, and the status bar. Tools open as screens in that frame (Mocks, Redirects, Scripting, Exposed ports, Diff, Trace, Connect), not as dialogs. Esc goes back to capture.

- **Top bar**: the command field in the middle. On capture it is followed by the listening chip (click the IP to copy it, the port to copy `ip:port`), pause/resume and clear. The IP is the one a device on the same Wi-Fi or local network reaches; when the Mac is on more networks (a VPN beside the Wi-Fi), `+1` lists every address with its network, and a click copies one. On any other screen the field shows the open verb and what it is working on, and a `capture` link leads back.
- **Live rules strip** (capture only): one chip per tool with rules switched on (`mock 3 on`, `expose :4000 :8888`); a click opens that tool's screen. An exposed port that failed to open, or opened with a warning, shows in the error or warning colour, with the reason as a tooltip. On the right, how many hosts are skipped, which opens the Skip setting.
- **Sources** (left): All flows, Trace, then pinned hosts, apps on this Mac, devices and hosts. Right-click a host to pin it, copy it, skip it, or clear its flows.
- **Flows** (middle): `#`, RULE (a tag for each tool that touched the flow), METHOD, CODE, HOST, PATH, TYPE, SIZE, TIME. Right-click for Copy URL, Copy as cURL, Copy response body, Mock this answer…, Redirect this host…, Change with a script…, and with two rows selected, Diff answers and Diff requests.
- **Inspector** (right by default; `layout right`, `layout bottom`, `layout hidden`): the flow's header, a banner for each rule that touched it with a link to that rule, the actions `mock`, `redirect`, `script` and `diff with…`, and the tabs Summary, Request, Response, Cookies and Auth.
- **Status bar**: counts of flows and trace lines, the **follow** toggle (keep the newest flow selected as traffic arrives), on the right the keys of the current screen, each a button that does what it says, and at the far right a blue **Update to x.y.z** button when a newer version is out.

### The command bar

⌘K (or a click on the command field) opens it. Opened empty, it lists actions for the focused flow, then every verb with its syntax and its live state. Type a verb: Tab completes it, and a line under the field shows each place of the command in turn. While a place is a URL, the bar suggests addresses from captured flows and says how many captured flows the rule would match. The arrow can be typed as `->`, `>` or ` to `. ↑ and ↓ move, Enter runs, Esc steps back.

| Command | Enter does |
| --- | --- |
| `capture` | goes to capture |
| `capture pause` / `resume` / `clear` | pauses or resumes recording, clears flows and trace lines |
| `find <text>` | opens the find row on capture, searching every part of every flow for the text |
| `mock` | opens Mocks |
| `mock <url>` | makes a mock for that URL from the last captured answer that matches, saved as a file the editor manages, and opens it; with no captured answer, the file starts empty |
| `mock <url> → <file or folder>` | makes a mock that answers from that file or folder (a path ending in `/` is a folder) |
| `redirect` | opens Redirects |
| `redirect <url> → <host, host:port or url>` | makes the redirect and opens it; a full URL on the right is split over the fields |
| `script` | opens Scripting |
| `script <url>` | makes a script with the starter code and opens it |
| `expose` | opens Exposed ports |
| `expose <port> → <host[:port]>` | exposes the port onto that host (port 443 when none is given) |
| `expose <port> → any` | exposes the port onto any host named in the path, for paired devices only |
| `pair [port]` | opens Exposed ports with the pair panel; with no port that asks for pairing yet, offers to make one |
| `diff` | opens Diff; with two flows selected in the table, with their answers |
| `diff <#a> <#b>` | opens Diff with the answers of the two flows |
| `trace [text]` | opens Trace, filtered by the text |
| `connect [mac / android / ios / agents]` | opens Connect, at that card |
| `skip` | opens the Skip setting |
| `skip <host>` | adds the host to the skipped hosts |
| `delegate on` / `off` | switches the AI agents endpoint on or off and says its address |
| `settings` | opens Connect at Settings |
| `theme dark / light / system` | sets the theme |
| `layout right / bottom / hidden` | places the inspector |
| `sources` | shows or hides the sources column |
| `follow on / off` | keeps the newest flow selected, or stops |
| `update` | checks for an update now |
| a number, like `238` or `#238` | goes to that flow in capture |
| any other text | runs `find` with it |

A URL typed without a scheme is stored with a leading `*://`, so it matches both http and https. A rule made from the command bar goes first in its list, switched on, with its tool switched on.

### Keys

On Windows, Ctrl stands in for ⌘ and Alt for ⌥, here and wherever this page names a key.

| macOS | Windows | Does |
| --- | --- | --- |
| ⌘K | Ctrl+K | open or close the command bar |
| ⌘F | Ctrl+F | find: the find row on capture, the text filter on Trace, or a code view's own find box |
| ⌘⌫ | Ctrl+Backspace | clear flows and trace lines |
| ⌘, | Ctrl+, | Connect, at Settings |
| ⌘N, ⌘S | Ctrl+N, Ctrl+S | new rule, save (on Mocks, Redirects, Scripting and Exposed ports; save also saves the settings on Connect) |
| Esc | Esc | back one step: out of a field, then back to capture |
| ⌥S, ⌥R, ⌥W, ⌥D | Alt+S, Alt+R, Alt+W, Alt+D | `mock`, `redirect`, `script`, `diff` for the focused flow, on capture and Trace, when no text field has focus |
| Space | Space | pause or resume, while the flow table has focus |
| Delete | Delete | remove the selected flows, while the flow table has focus |

Rule screens work on a draft: a rule's switch applies at once, everything else on Save. Leaving a rule with unsaved edits asks whether to save, discard or stay.

## Run

Prerequisites: Rust (stable), Node 20+, pnpm, Xcode command line tools.

```bash
pnpm install
pnpm tauri dev
```

Build the release app and export it to `release/` (`Proxyboy.app`, plus a zip of it for sharing):

```bash
pnpm build:app
```

### Windows (experimental)

The Windows port is new. It builds for both kinds of 64-bit Windows, which Settings → System → About names under "System type":

| System type | Build | Installer |
| --- | --- | --- |
| 64-bit operating system, ARM-based processor | `arm64` | `Proxyboy-<version>-windows-arm64-setup.exe` |
| 64-bit operating system, x64-based processor | `x64` | `Proxyboy-<version>-windows-x64-setup.exe` |

The ARM64 build has been installed and run on Windows on ARM. The x64 build has not been run yet.

Prerequisites: Rust (stable), Node 20+, pnpm, and Visual Studio Build Tools with "Desktop development with C++". To build for ARM64, also install the "MSVC ARM64 build tools" component and LLVM (clang).

Build for the machine you are on:

```bash
pnpm install
pnpm build:app
```

To build for the other architecture, name the target (`aarch64-pc-windows-msvc` for ARM64, `x86_64-pc-windows-msvc` for x64):

```bash
rustup target add aarch64-pc-windows-msvc
pnpm build:app --target aarch64-pc-windows-msvc
```

`release/` gets the installer and a zip of it, which is what the update check downloads. On ARM64 the app is a native ARM64 program; the installer itself runs under x86 emulation.

The Windows workflow (Actions → Windows) builds the x64 installer on every pull request that touches the app and keeps it as an artifact named `Proxyboy-windows-x64`. Releases carry the x64 build only. The ARM64 build is switched off in both workflows (a commented entry in each turns it back on) and can still be built by hand as above.

What differs from macOS:

- The system proxy is the user's own setting in the registry (Settings → Network → Proxy), so no administrator prompt appears.
- The certificate goes into the user's Trusted Root Certification Authorities. Windows shows its own warning first.
- The update check asks for a download named `windows-arm64` or `windows-x64` in the release's `downloads`, which is a zip holding the installer.

The proxy listens on port 9090 by default. Type `connect` in the command bar to trust the certificate and connect devices.

## Develop

| Command | What it does |
| --- | --- |
| `pnpm dev` | UI only, in a browser, against generated traffic (`?seed=10000` to stress the table, `?quiet` for no live traffic; the mock reports an update, `?update=none` makes it up to date, `?update=error` makes the check fail, `?update=noarch` leaves out the zip for this Mac, `?update=badzip` makes the download fail) |
| `pnpm typecheck` | TypeScript check |
| `pnpm test` | UI unit tests (vitest): the command parser, filters and the screens' logic |
| `cargo test --workspace` | Engine unit tests and end-to-end tests on loopback |
| `cargo run -p proxy-core --example headless` | The engine without the app, printing requests to the terminal |

Try the headless engine with curl:

```bash
curl -x http://127.0.0.1:9090 --cacert "$TMPDIR/proxyboy-headless/ca/proxyboy-ca.pem" https://example.com/
```

## Layout

```
crates/proxy-core/   Engine: no UI dependency
  src/pipeline.rs      the path every request takes (capture, rules, forwarding, the proxy's own pages)
  src/forward.rs       forward proxy with HTTPS interception (hudsucker)
  src/expose.rs        exposed port listeners
  src/rules/           mocks, redirects, exposed ports, URL matcher
  src/script.rs        JavaScript sandbox for scripts
  src/store.rs         in-memory store of flows and trace lines, and change events
  src/trace.rs         trace lines sent by apps
  src/devices.rs       pairing code and paired devices
  src/ca.rs            root certificate
  tests/engine.rs      end-to-end tests
crates/proxy-host/   Shell logic with no UI, shared by the desktop shells
  src/core.rs          the engine and what the UI asks of it, shared by the UI and the MCP endpoint
  src/files.rs         the saved files in the data folder
  src/stream.rs        flow events batched for the UI
  src/mcp/             MCP endpoint for AI agents: server, tools, tests
  src/update.rs        update check and download
  src/system/          macOS proxy and keychain, adb, simctl
src-tauri/           Desktop shell
  src/commands.rs      commands called by the UI
  src/state.rs         what the shell keeps between commands
src/                 React UI
  lib/backend.ts       host interface (Tauri implementation + browser mock)
  lib/types.ts         data contract shared with the Rust side
  lib/command.ts       the command bar's grammar
  components/          the window: top bar, command bar, live rules, sources, flow table, inspector, status bar
  features/            each tool's screen in its own folder (mock, redirect, scripting, expose, diff, trace, connect), and what the commands do
  store/               app state
```

## Data

Everything lives in `~/Library/Application Support/com.proxyboy.desktop/`:

- `ca/` root certificate and its private key, `proxyboy-ca.pem` and `proxyboy-ca.key` (generated on first launch, never leaves the Mac)
- `settings.json`, `rules.json`
- `update.json` update server address and whether to check automatically
- `mcp.json` whether AI agents may connect, and on which port
- `devices.json` the pairing code and the devices paired to use exposed ports
- `mocks/` files written by the mock editor
- `system-proxy-backup.json` present while Proxyboy is the macOS proxy: the settings to put back

Flows and trace lines are kept in memory only and are gone when the app quits.

## Updates

The settings (`settings`, or ⌘,) hold, under "Updates and look", the address of the update server and the "Check automatically" option (on by default). With an address set, the app checks shortly after launch and every 6 hours. A newer version shows as a blue "Update to x.y.z" button at the right end of the status bar; clicking it opens the change log (every version newer than the installed one) and a Download button. "Check now" in the settings checks the address as typed, saved or not; the `update` command checks the saved one. An address saved empty goes back to the built-in one; to stop the automatic checks, untick the option.

The address is a URL that answers a GET with the latest release as JSON. The website ([hexboy/Proxyboy-website](https://github.com/hexboy/Proxyboy-website)) publishes it on GitHub Pages at `/api/latest`, built from this repository's GitHub releases:

```json
{
  "version": "1.2.0",
  "publishedAt": "2026-11-23T12:28:52Z",
  "downloads": [
    { "arch": "arm64", "url": "https://github.com/hexboy/Proxyboy/releases/download/v1.2.0/Proxyboy-1.2.0-arm64.zip",
      "fileName": "Proxyboy-1.2.0-arm64.zip", "size": 8327434, "sha256": "<lowercase hex>" }
  ],
  "changelog": [
    { "version": "1.2.0", "date": "2026-11-23T12:28:52Z", "changes": ["One line per change", "..."] },
    { "version": "1.1.0", "date": "2026-11-22T12:13:24Z", "changes": ["..."] }
  ]
}
```

- `arch` is `arm64` (Apple silicon) or `x64` (Intel); the app takes the entry for the Mac it runs on. Only `version` and, per download, `arch` and `url` are required. The zip can be hosted on any site; a relative `url` is resolved against the address.
- `changelog` lists releases in any order; the app shows the ones newer than the installed version, newest first.
- A 404 with `{"error": "..."}` means no release has been published yet, which counts as up to date.
- The zip is saved to `~/Downloads` under its `fileName`, else the name at the end of its `url`, else `Proxyboy-<version>-<arch>.zip` (as `Proxyboy-1.2.0-arm64 (1).zip` and so on if the name is taken), and is kept only if it is a zip archive and matches `sha256` (or, without a checksum, `size`) when the endpoint gives one. The link has to answer with the zip itself, not with a page that offers it. To install, quit Proxyboy, unzip the file and replace `Proxyboy.app` in Applications. The app downloads the zip itself because it is not notarized: a zip saved by a browser is quarantined and macOS then refuses to open the app inside.
- Update requests never go through a proxy, so they do not appear among the captured flows even while Proxyboy is the system proxy. Certificates are checked by macOS, so a server with a certificate from a company CA in the keychain works, as does plain `http://`.
- The address a fresh install starts with is `DEFAULT_UPDATE_ENDPOINT` in `src-tauri/src/update.rs`: `https://hexboy.github.io/Proxyboy-website/api/latest`.

### Releasing

1. Set the version in `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `crates/proxy-core/Cargo.toml`, and get that commit onto `main`.
2. Tag it `v<version>` and push the tag: `git tag v1.2.0 && git push origin v1.2.0`. The Release workflow builds the Apple silicon app and the Windows x64 installer, creates the GitHub release for the tag and attaches `Proxyboy-<version>-arm64.zip`, `Proxyboy-<version>-windows-x64-setup.exe` and `Proxyboy-<version>-windows-x64.zip` (the installer zipped, which the update check on Windows downloads). It stops before building when the tag is not on `main` or does not match the version in `src-tauri/tauri.conf.json`.

   The release notes are the change log, one change per line. They are the tag's own message when the tag has one (`git tag -a v1.2.0`, a change per line), and otherwise the subject of each commit since the last version tag. Edit them on the release afterwards if they need it.

   To build a release by hand instead, run `pnpm build:app`, which writes `release/Proxyboy-<version>-<arch>.zip`, publish a GitHub release tagged `v<version>` and attach the zip.
3. Rebuild the website: `gh workflow run pages.yml -R hexboy/Proxyboy-website` (or Actions → Pages → Run workflow in [hexboy/Proxyboy-website](https://github.com/hexboy/Proxyboy-website)). The download page, the change log and `/api/latest` then show the new version, and installed apps offer it on their next check. Without this, the site picks the release up on its daily build.

## Trace

Capture shows what an app sent. To also see what its code decided, the app can send trace lines; the **Trace** screen (`trace`, or Trace in the sources) lists trace lines and flows together in the order they happened, so a line like "new checkout is on" sits right above the calls it led to. Filter by level, by tag, by text, or show lines only. Click a line to read its message in full and its data as a tree, with a link to the flow just before it. The screen also has the snippet to send a line, with a copy button.

A trace line is one HTTP request to the proxy itself:

| The code runs | Send to |
|---|---|
| in an app or web page whose traffic goes through the proxy (phone, emulator, browser) | `http://proxyboy.gate/trace`, or `https://proxyboy.gate/trace` from an HTTPS page |
| on this Mac without the proxy (Node, a script, a backend) | `http://127.0.0.1:9090/trace` (the proxy port) |
| in an app that calls an exposed port | `http://<mac-ip>:<port>/proxyboy.gate/trace` |

```js
fetch('http://proxyboy.gate/trace', { method: 'POST', body: JSON.stringify({ message: 'flag checked', level: 'info', tag: 'flags', data: { enabled } }) });
```

```bash
curl -d 'checkout started' 'http://127.0.0.1:9090/trace?tag=checkout&level=warn'
```

- The body is plain text (the message), or JSON with `message` and optionally `level` (`debug`, `info`, `warn`, `error`), `tag` (a short label to group lines) and `data` (any JSON). Without `data`, the other fields of the object become the data. JSON without a `message` is kept whole as the data.
- `level`, `tag` and `message` can also be given in the query string, so `GET /trace?message=…` works where a POST is awkward.
- A line can be 256 KB at most. The answer is `{"stored": true, "id": 42}`; while capture is paused nothing is kept and `stored` is `false`.
- Web pages may send lines too: the answer allows any origin.
- Trace lines take their numbers from the same sequence as flows, which is why the `#` column of the flow table skips the numbers that went to trace lines. The newest 10,000 lines are kept. Clearing removes them along with the flows.
- "Accept trace lines from apps" in the settings (Engine group) switches this off. While on, anyone who can use the proxy can send lines, which includes devices on your network when "Allow phones and other devices on the network" is on.

Output of scripts (`console.log`) is separate and stays in the console of the Scripting screen.

## Scripting

The Scripting screen (`script`, or right-click a flow → Change with a script…) holds the scripts. A script matches requests by URL like the other tools, runs on the Request, the Response or both (its two checkboxes), and defines one or both of:

```js
async function onRequest(context, url, request) {
  request.headers["X-Debug"] = "1";      // header names are case-insensitive
  request.queries.page = "2";
  request.body.name = "changed";          // JSON and form bodies are objects, other text is a string
  return request;                         // also: method, scheme, host, port, path
}

async function onResponse(context, url, request, response) {
  response.statusCode = 200;
  response.body.items = [];
  // response.bodyFilePath = "~/Desktop/mock.json";   // answer with a file instead
  return response;
}
```

- **Answer without the server** skips the server: `onResponse` starts from an empty 200 and builds the whole answer.
- `context.sharedState` is an object kept between calls (for counters, tokens and the like). It is shared by all scripts and lost when the app quits.
- `console.log`, `info`, `warn` and `error` go to the console under the editor, as do errors thrown by the script. A script that fails leaves the request or response unchanged.
- Scripts are plain JavaScript run in a sandbox: no network access, timers, imports or file access (other than `bodyFilePath`). A call is stopped after 5 seconds. Bodies over 20 MB skip the script.
- A response edited by a script is sent uncompressed. Mock answers are not passed through `onResponse`.

## AI agents (MCP)

Proxyboy can serve a [Model Context Protocol](https://modelcontextprotocol.io) endpoint, so an agent such as Claude Code or Cursor can look at the traffic and set up rules while it works on your app. It is off until you switch it on: `delegate on`, or "Let AI agents on this Mac connect" on the AI agents card of the Connect screen (`connect agents`). The address is then `http://127.0.0.1:9191/mcp` (Streamable HTTP; the port can be changed on the card).

```sh
claude mcp add --transport http proxyboy http://127.0.0.1:9191/mcp
```

Other agents take the same address in their MCP settings. The card has a button that copies the address and one that copies the command above.

What an agent can do:

| Tool | |
|---|---|
| `get_status` | proxy address, capture on/off, number of flows and trace lines, id of the newest one, certificate path, where apps send trace lines (`traceUrl` for code on this Mac, `traceUrlViaProxy` for code whose traffic goes through the proxy) |
| `list_flows`, `search_flows` | captured flows as short rows, filtered by host, URL, method, client (a device's IP address or a program's name), status or rule; full-text search |
| `get_flow` | one flow with headers and decoded bodies; long bodies come in pages |
| `wait_for_flows` | waits for flows that match to finish, for "do something, then see what it sent" |
| `list_trace_lines` | trace lines the app sent, filtered by level, tag or text |
| `get_trace` | trace lines and flows together in the order they happened, for "add a trace line to the code, run it, see which calls followed" |
| `get_rules`, `get_script_logs` | the rules and the script console |
| `set_capturing`, `clear_flows` | pause or resume recording, remove flows and trace lines |
| `save_mock`, `save_redirect`, `save_script`, `save_exposed_port` | create or replace a rule; a mock's answer can be given inline |
| `set_rule_enabled`, `delete_rule` | switch a rule or a whole tool on or off, remove a rule |

An agent sends its own traffic through the proxy the usual way (`curl -x http://127.0.0.1:9090 --cacert <certificate> …`); `get_status` gives it both values. To follow what your code does, it adds temporary trace lines (see Trace above), runs the app and reads `get_trace`. Rules an agent saves show up in the window at once and stay until removed.

Not exposed: the settings, the macOS system proxy, device and certificate setup, and updates.

Who can connect: only programs on this Mac. The endpoint listens on `127.0.0.1` whatever "Allow phones and other devices on the network" says, and it refuses requests that come from a web page (any `Origin` header) or under another host name. There is no password, so every program running as you can use it while it is on. Captured traffic includes passwords, tokens and cookies, and a mock can serve any file you can read. Switch it on when an agent needs it.

## Several hosts on one exposed port

On the Exposed ports screen, "Reaches" set to **Several, picked by a header** gives a port a default remote host and a table of more domains. A request picks one with a header (`X-Proxyboy-Target` unless the port names another):

```bash
curl http://localhost:4000/v1/home                                # default remote host
curl -H 'X-Proxyboy-Target: search' http://localhost:4000/v1/query  # the domain whose header value is "search"
```

The header value is the name given to the domain on the port, or its host name. The header is removed before the request is forwarded. A value that matches no domain gets a 400 that lists the accepted values.

## One exposed port for any host

For an app that can rewrite the address of its own requests (a QA build, say), one port can stand in for every server. Set "Reaches" to **Any host, named in the path** (or type `expose <port> → any`): the port then needs no remote host, and each request names its server at the start of its path.

| The app wants | It sends |
| --- | --- |
| `https://api.example.com/v1/users?page=2` | `http://<mac-ip>:<port>/https://api.example.com/v1/users?page=2` |
| the same, in short | `http://<mac-ip>:<port>/api.example.com/v1/users?page=2` |
| `http://legacy.example.com/ping` | `http://<mac-ip>:<port>/http://legacy.example.com/ping` |

So the change in the app is one line: put `http://<mac-ip>:<port>/` in front of the original URL. Without a scheme, a bare host means HTTPS; `host:port` means HTTPS only for port 443. Flows are listed under the real server, and mocks, redirects and scripts written for the real URL apply.

Redirects and cookies are put in the port's terms on the way back, so the app stays on the port: a `Location` gets the server's prefix, and a cookie loses `Domain` and `Secure` and gets the prefix on its `Path`. The captured response still shows what the server sent.

The app's trace lines go to `http://<mac-ip>:<port>/proxyboy.gate/trace`, the same page as `http://proxyboy.gate/trace`.

### Pairing devices with a QR code

Tick **Only paired devices may use it** on a port (it comes on with any host) and the port answers 403 to every address except this Mac and the devices that have paired. The pair panel on the right of the Exposed ports screen (`pair`, or `pair <port>`) shows the QR code and the devices paired so far, where they can be removed. With no such port yet, it offers to make one.

The code holds one address: `http://<mac-ip>:<port>/proxyboy.gate/pair?token=<token>`. Only a device on the network of `<mac-ip>` can use it, so the choice under the code names this Mac's networks (Wi-Fi, Ethernet, VPN) with the likeliest one first and says who can scan it; a VPN address is reachable only from the same VPN. Choose Other address… to type one by hand. The app scans it and sends a GET to that address, optionally with `&name=<what to call the device>`. The answer is JSON:

```json
{ "ok": true, "endpoint": "http://192.168.1.10:8888", "device": "192.168.1.44", "name": "Pixel 8" }
```

`endpoint` is what the app puts in front of its URLs from then on. A wrong or outdated token gets 403 with `"ok": false`. Opening the address in a browser pairs the device too (a phone's camera does that), which is a way to try it before the app has a scanner.

A paired device's flows are grouped under its IP address in the sources, with the name it gave beside it.

What to know:

- The app needs permission to use plain HTTP to the Mac: a `network_security_config` that allows cleartext to its address on Android, `NSAllowsLocalNetworking` and the Local Network permission on iOS.
- A device is known by its IP address. If the address changes, the device scans again; a device that later gets a paired address is let in. **New code** makes earlier codes useless; paired devices stay paired.
- The code and all requests cross the network in plain HTTP. Pairing keeps other people on the network off the port. It is not a login.
- An any-host port without "Only paired devices may use it" lets anyone on the network reach any server through the Mac, including services on the Mac itself.
- Cookies a server sets for a parent domain are not shared between its subdomains here, and addresses inside response bodies are not rewritten.

## Notes and limits

- Android apps trust user-installed certificates only if they opt in (`network_security_config`, usually for debug builds). The Android card on the Connect screen (`connect android`) has the snippet.
- Apps with certificate pinning fail when intercepted. Skip their hosts: `skip <host>`, Skip this host on a host in the sources, or the Skip group of the settings.
- Upstream connections use HTTP/1.1. Clients may still speak HTTP/2 to the proxy.
- Flows that came in through an exposed port are listed under the remote server's URL, not `http://localhost:<port>/...` (the inspector's Summary shows the local URL as "Requested as"). Mocks and redirects can be written against either URL.
- Exposed ports do not carry WebSockets.

## License

MIT. See [LICENSE](LICENSE).
