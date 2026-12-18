# yo core: design

## Status

> **Phases 1 to 4 are done:** `yo` is the Rust binary (`yo-cli` over
> `yo-core`), with two harnesses (Claude and Codex), a third (Antigravity's
> `agy`) that launches and resumes (#216), and one runner (iTerm),
> `yo sessions` shows what each session is doing, and `yo tui` shows it
> live and acts on it, over the yo API's in-process implementation.
> The bash script it replaced, `scripts/yo`, is gone; git history has it.
> The [guide](../guide.md) and [reference](../reference.md) describe the
> Rust `yo`. Phase 5 has the relay (step 1), background sessions for
> Claude and Codex (steps 2 and 3), and step 5's message timeline,
> `yo messages`, with the inbox researched but not built. Phase 6 has
> `yo app`, a menu bar app showing the sessions, how many need you, and
> focus; acting on them (send, resume, down, start), `yo messages` and the
> app's own notifications; permission prompts allowed or denied in the
> app; `yo mcp`, yo's tools for Claude and Codex over MCP; and `yo.app`
> shipped in the macOS release tarballs, which Homebrew's formula
> installs beside `yo`. Nothing else from phase 5 on, including
> `yo-inbox` and the daemon (phase 7), exists until its step or phase
> lands.

| phase | what | status |
| --- | --- | --- |
| 0 | this design | done (#8, PR #10) |
| before 1 | the gates: CI, lints, review skills, skill tuning | done (#11, PRs #13, #14, #15, #16) |
| 1 | Rust core with CLI parity | done (#18, #19, #20, #21; PRs #22 to #32, and the switch, PR #33): the parity harness taken out of the plan; `Sys`, config, the registry and the ledger; `yo-cli` on clap; every command ported, area by area; one review round over the whole phase (#21); `install.sh` builds the binary, and `scripts/yo` is retired |
| after 1 | distribution: Homebrew, and `yo setup` replacing `install.sh` | done (#34; PRs #36, #37, and mmobeus/homebrew-tap#1): `yo setup` installs the `claude/` files from copies built into yo (or links them, `--link`), and `install.sh` is retired; a `v*` tag releases both macOS binaries as the tag's version and dispatches to the tap (`cargo xtask release`; from #43 the tag is the version, with `release/X.Y` hotfix branches on demand); `brew install mmobeus/tap/yo` installs them, from v0.1.0 |
| 2 | a second harness: Codex | done (#39; PRs #45, #46): the `harness` setting and `--harness`, `harnesses.<name>` in the registry, and what phase 1 left outside `harness/claude.rs` behind `Harness` methods (#45); the Codex harness, with ids learned late from its rollouts (tied to the launch by its codename), live sessions from its thread locks, `--from` reports by `yo SESSION 'report'`, checked by hand in iTerm (#46); trust asked for at launch, `waiting?`, and an opt-in `SessionEnd` hook from `yo setup` (#48); yo's skills installed for Codex too (#49); a status line like Claude's, through `tui.status_line` (#59); yo's own iTerm2 workgroup, so Codex tabs get a shell too (#58); yo's sessions run outside Codex's shared daemon, and one found in it is never signalled (#76) |
| 3 | status and events | done (#87): step 1 done (#88): `yo sessions` shows Claude's live state (`needs you`, `idle`, `working`) and the harness, those needing you first, with `-o wide`, `-o json`, `--columns` and filters. step 2 done (#89; PRs #93, #95, #98): the event log, Claude's extra hooks through `yo _hook`, last prompt, tool and activity, cost and context from the status line, `yo sessions --watch`, and a macOS notification when a session needs you (on unless `notify` is off). step 3 (#91): Codex's working and idle from the end of its rollout, its context from there too, and `needs you` (with the notification) from an opt-in `PermissionRequest` hook beside the `SessionEnd` one; Codex's last prompt, tool and activity from its rollout too (#100) |
| 4 | `yo tui` | done (#119; PRs #123, #124 and #127): step 1 (#120): the read-only `yo tui` (the rows of `yo sessions`, live, a detail pane with branch and PR, the needs-me, repo and harness filters, Enter to focus a tab), over the first of the yo API (`yo-proto`'s `Api`, `yo-local`). step 2 (#121): act on a session: `m` message, `u` resume, `d` down and `D` its children (previewed as `yo down NAME --dry-run`, refused as `--yes` refuses), and `S` sweep with checkboxes, through the API's `send`, `resume`, `down_preview`/`down` and `sweep_preview`/`sweep`. step 3 (#122): `n` starts a session from a form (repo or profile, harness, model, title, name or URL) with its brief written in `$EDITOR`, through the API's `start_options` and `start`, planned by `plan_create` as `yo --repo=… NAME 'brief'` is. Then `m` sends without bringing the tab forward, as the new `yo NAME --no-focus 'text'` does, typed for Claude and Codex alike (#125), refused for a session that needs you and focused when yo can't tell (#132), checked again just before typing (#140). Follow-ups: under [Phases](#phases) |
| 5 | background sessions, the relay and messages | planned (#156, PR #157): researched against Claude Code 2.1.333 and Codex 0.172.0; background sessions on each harness's own (`claude --bg`, a Codex app-server yo starts) rather than ACP, and the relay a `claude -p` per message; see [background sessions](#background-sessions). In progress (#156): step 1 done (#164, PR #167): the relay, `yo NAME --via=relay 'text'`, and relaying on its own to a running Claude session whose tab yo can't find (see [the relay](#the-relay)); then a deadline on its run (#168) and the session's own Claude command for it (#169). Step 2 done (#165, PR #170): Claude background sessions, `yo --bg NAME 'brief'`, listed with `(background)`, taken over with `claude attach` in a tab, messaged there (or through the relay with `--no-focus`), resumed in the background, stopped by `down`, and a background choice in `yo tui`'s form (see [the background runner](#the-background-runner)). Step 3 done (#166 and #158, PR #176): Codex background sessions, threads on yo's own app-server (one per machine, its socket checked before every connection), taken over with `codex --remote` in a tab, messaged through the server with no tab, stopped by interrupting the turn; its client in `yo-core`, by hand (WebSocket included), through `Sys::connect`. Step 5 researched (#178, PR #179): the inbox, against Claude Code 2.1.334; a message timeline from the hooks yo has, then `yo-inbox`, a detached `claude -p` whose hook records and blocks each message, for replies to the relay; no daemon, so `yo serve` waits for phase 6 (see [seeing messages, and the inbox](#seeing-messages-and-the-inbox)). Step 5's timeline done (#182, PR #183): `message` events from Claude's hooks (a received envelope, `SendMessage` to another session) and from yo's own deliveries, and `yo messages`, a sender `claimed` unless the log has its send too (#181) (see [as built](#the-timeline-as-built)); `yo-inbox` not built |
| 6 | `yo app` | planned (#194, PR #195): researched against Claude Code 2.1.335, Codex 0.172.0 and Tauri 2.13.0; the app over the yo API in a `yo _api` it starts, through `yo-client` over its pipe, with no daemon (`yo serve` moves to phase 7), in `app/`, a workspace of its own; approvals answered from the app through the harnesses' `PermissionRequest` hooks, for every harness and runner; `yo mcp`; `yo.app` in the macOS tarball and formula, signed ad hoc. See [the app, planned](#the-app-planned-phase-6). Done (#194, PRs #202, #203, #204, #207, #208, #209, #212 and #213, homebrew-tap PR #5): step 1 done (#201, PRs #202 and #203): `yo _api`, a hidden command serving `yo-local` on its stdin and stdout, and `yo-client` over that pipe, with `yo-local`'s tests run both ways (PR #202); then `app/`, the menu bar app (the session list, the needs-you count as its title, a detail pane, focus), `yo app` opening the `yo.app` that `cargo xtask app` assembles beside `target/debug/yo`, and a macOS CI job (see [as built](#step-1-as-built)); step 5 done (#200, PR #204): `yo mcp`, a stdio MCP server in `yo` with `sessions`, `messages`, `start`, `send` and `down`, and `yo setup` registering it in `~/.claude.json` and Codex's `config.toml` when asked (`--mcp`); see [the MCP server](#the-mcp-server); step 2 done (#197, PRs #207 and #208): send, resume, down (previewed) and start (the brief in a text box) from the app, and `yo messages` there, through `Api::messages`, new on the yo API, and, after trying it by hand, a session's history under Send (`Api::history`), messages newest first, and background sessions' take-over said in the window (PR #212); the app's own notifications, a click focusing the session, while the hook's are skipped because the app's socket answers (see [as built](#step-2-as-built)); step 3 done (#198, PR #209): approvals from the app, through the harnesses' `PermissionRequest` hooks: Claude's (in a tab or `--bg`) and Codex's in the background asked and answered in the window, allow or deny once, the hook's peer checked, Codex in a tab left to its own prompt (see [as built](#step-3-as-built)); step 4 done (#199, PR #213, homebrew-tap PR #5): `cargo xtask dist` puts `yo.app` (a release build, signed ad hoc) in each macOS tarball beside `yo`, `yo app` follows Homebrew's link to the bundle in its Cellar, and the formula installs it; checked first from a Cellar install, then released in 0.2.18, where `brew upgrade` installed it and `yo app` opened it (see [distribution](#distribution)) |
| 7 | the daemon, phone, hub and remote workers | not started |

Each phase updates this table as it lands, and corrects anything below that
turned out different in practice. The [phases](#phases) section says what
each one includes; #9 tracks them.

## About this doc

Phase 0 of moving yo from a bash script to a core with a CLI, a TUI, an app and
pluggable runners. This doc settles the language, sketches the core and its API,
says how yo stays open to coding agents other than Claude Code, and says how
the port is tested. No code comes with it; phase 1 builds against it.

- [Status](#status)
- [Decisions](#decisions)
- [Principles](#principles)
- [Language: Rust](#language-rust)
- [The app: Tauri](#the-app-tauri)
- [Shape](#shape)
- [Crates](#crates)
- [The core's API](#the-cores-api)
- [Harnesses](#harnesses)
- [Runners](#runners)
- [Background sessions](#background-sessions)
- [Messages](#messages)
- [Machine ids](#machine-ids)
- [Events and status](#events-and-status)
- [The daemon](#the-daemon)
- [Phases](#phases)
- [Testing the port](#testing-the-port)
- [How it's built](#how-its-built)
- [Open questions](#open-questions)

## Decisions

| question | decision |
| --- | --- |
| language | Rust, for the core, CLI, daemon, TUI and the app's native side |
| coding agents | more than Claude Code. yo calls them **harnesses** (`claude`, `codex`, ...), because "agent" already means a persona like `--agent=cindy`. Claude is the first; Codex is the second, right after the port |
| background sessions | each harness's own background mode: Claude's `claude --bg`, and a Codex app-server yo starts, both shared live with the harness's TUI to take over. [ACP](https://agentclientprotocol.com) (the Agent Client Protocol) for a harness with none, once one is wanted. Until phase 5's research (#156) it was ACP for every harness; see [background sessions](#background-sessions) |
| messages | by typing into the tab, through a background session's own server (Codex's), or through the relay, a `claude -p` that uses Claude's `SendMessage`; see [messages](#messages) |
| app | a Tauri app (`yo app`): one web UI, wrapped by Tauri, calling the yo API through `yo-client`, in a `yo _api` it starts (`yo-local` there, as in the TUI). The app holds no yo logic. From phase 7 the same UI can be served over the daemon's opt-in HTTP, for a phone. Not Wails. Until phase 6's research (#194) the app talked to the daemon over its Unix socket; see [the daemon, looked at again](#the-daemon-looked-at-again) |
| compatibility | yo has one user and isn't public yet, so there is no migration and no backward compatibility to keep. Config and ledger formats stay as they are unless there's a reason to change them; the changes planned are new `machine` and `harness` fields in ledger records (and, as it turned out, `tab` and `from`), and a `harness` setting in config |
| the port | it keeps today's *effects* (ledger, config, git, files written, commands launched); output may change, deliberately. Each command is tested by `yo-core` unit tests on its plan, with a fake `Sys`, and was compared with `scripts/yo` by hand while porting, since bash `yo` went about a day after the Rust one ran. See [testing the port](#testing-the-port) |
| daemon | phase 7, for a phone and the hub: nothing before needs it. Not background sessions or the relay (#156), the relay's inbox (#178), nor the app (#194). Optional for the CLI, the TUI and the app; started on demand. Listens only on a Unix socket unless TCP is turned on. A launchd agent can come later |
| how it's built | gates cheapest first, everything CI runs can run locally (`cargo xtask`), review skills by hand, and only the maintainer loosens a gate; see [how it's built](#how-its-built) |
| "latest focus" | raw: the last prompt and the last tool used. A summary can come later |
| phone | Claude's Remote Control for Claude sessions, for now; for every harness later (phase 7), the same web UI over the daemon's opt-in HTTP, on a tailnet |
| iTerm automation | keep shelling out to `osascript` |
| distribution | a Homebrew formula (`mmobeus/tap/yo`) from release binaries, or `cargo install` from a checkout; then `yo setup` installs a harness's files (`Harness::bundle`) from copies built into yo, with a manifest so a rerun or `--uninstall` knows its own copies, and every command says when an upgrade left them stale (#34) |
| git, gh | keep shelling out to the `git` and `gh` CLIs, not a git library: same behavior as today, same auth, same config |

## Principles

- **yo coordinates; harnesses do the work.** yo starts, finds, reaches, resumes
  and cleans up sessions. It doesn't show conversations, edit prompts or answer
  tool calls: each harness's own UI does that. Where yo runs a session with no
  UI (in the background), the way to take over is opening it in the harness's own TUI.
- **Build on what harnesses ship.** Claude Code now has background sessions
  and a status board (`claude agents`), Remote Control and cross-session
  messaging; others will grow similar things. yo uses those through an adapter
  rather than rebuilding them. Each phase starts by checking what's shipped
  since the last one.
- **Claude-specific is fine; Claude-assumed isn't.** A harness may have extras
  (a settings layer, memory, personas, Remote Control). The core never
  requires them: anything a harness lacks shows up as "unknown" or "not
  available", not as a failure.
- **Two of everything that's meant to be general.** An interface with one
  implementation is a guess. Each interface meant to be general (harnesses,
  background modes, the yo API) gets a second implementation in the phase that
  introduces it, or soon after.
- **The same bar for every change.** Most of yo will be written by coding
  agents, so every PR clears the same gates whoever wrote it, and everything
  CI runs can run locally. See [how it's built](#how-its-built).

## Language: Rust

Go was the other candidate, and the pragmatic one for a tool made of processes,
events and glue. Rust wins here for reasons specific to how yo is built:

- **Most of the code will be written by Claude Code, not by hand.** That makes
  the compiler the first reviewer. The mistakes an agent makes are mostly
  silent ones: a field it forgot to handle, an optional value treated as
  always present, a shared map touched from two tasks, an error dropped.
  Exhaustive `match`, `Option`, `Result` and the borrow checker turn many of
  those into build errors that must be fixed before anything runs. Go
  compiles them.
- **Types as the contract between phases.** Config, ledger records, events,
  the daemon's API and harnesses' protocols are all serde types. Later phases,
  often built by separate sessions, build against those types rather than
  against prose.
- **Ceremony is cheap when an agent writes it.** Rust's extra code (error
  enums, ownership plumbing) mostly costs typing, and the typing isn't done by
  hand.
- **Few human readers**, even once public, which takes away Go's main
  remaining advantage: that newcomers can read and contribute easily.
- **ACP's official Rust crate** (`agent-client-protocol`) was at 1.0 when
  this was decided, and Zed uses it. (Phase 5 doesn't use ACP: see
  [background sessions](#background-sessions).) **Tauri**, for the app, is Rust too: the same
  `yo-proto` types and the same kinds of gates, in a workspace of its own
  (`app/`) so Tauri's dependencies don't loosen yo's (see
  [the app's shape](#the-apps-shape)).

### Keeping Rust's costs down

- **A synchronous core.** Config, the ledger, name resolution, sweep's rules,
  git calls, harnesses and the iTerm runner don't need async. Only the daemon
  (the API, the event tailer) uses tokio. The CLI stays plain and
  starts fast, which matters for the ledger hook that runs at every `claude`
  start and exit.
- **Simple ownership.** Owned data, `Arc` where something is shared, and one
  task that owns the daemon's session table and takes messages. No
  long-lived borrowed references in the API.
- **Fast incremental builds:** a workspace of several crates, with the heavy
  dependencies (tokio, axum, ratatui, the ACP crate, Tauri) kept out of
  `yo-core`.
- **One bar to clear:** `cargo xtask ci`, the same in every session's loop as
  in CI; see [how it's built](#how-its-built).

## The app: Tauri

`yo app` is a Tauri app around one web UI. Serving that UI from the daemon to
a browser was the alternative. Tauri is the main path because:

- **No open port.** A browser can't talk to a Unix socket, so a browser UI
  means something listens on localhost, where every page in every browser on
  the machine can try to reach it. That needs `Origin` and `Host` checks, and
  a way to hand the browser a token. In the app, the UI calls the app's Rust
  side, which calls the yo API in a `yo` it started, over a pipe. No port is
  open at all, which
  removes that class of attack rather than defending against it.
- **Tauri's own security model** adds defense in depth: the UI can call only
  the native commands the app grants it.
- **Native features that suit yo:** a menu bar icon with how many sessions
  need you, native notifications for "needs me", a global shortcut to bring yo
  forward, and `yo://` links.

Rules for the app:

- **It holds no yo logic.** Its Rust side calls the yo API (`yo-proto`'s
  `Api`, through `yo-client`) and provides the native features above,
  nothing more. Logic in the app would be missing from the CLI and the TUI.
- **Least privilege.** The UI is granted only the Tauri commands it uses.
- **One UI, one transport layer.** The UI reaches the API through a small
  adapter: Tauri's bridge inside the app, the daemon's HTTP for a browser
  once there is one (phase 7). Nothing else in the UI knows which it's using.

Where the browser path is still used, from phase 7:

- **A phone, and other machines.** These need a daemon reachable over the
  network (a tailnet) anyway, so the daemon serves the same UI there, over its
  opt-in HTTP. Claude sessions can also use Remote Control.
- **UI development** in a browser, against that HTTP on localhost. Until
  then the UI is developed in the app itself.

Costs, accepted:

- **Signing.** yo pays for nothing, so the app has no Apple Developer ID and
  no notarization: it's signed ad hoc, and installed by Homebrew's formula
  rather than downloaded (see [distribution](#distribution)).
- **One engine.** On macOS Tauri uses the system's WebKit, so the UI is tested
  against WebKit, not Chrome.

Wails was considered and rejected.

### The app, planned (phase 6)

Researched for #194 against Claude Code 2.1.335, Codex 0.172.0 and Tauri
2.13.0, with a throwaway spike: a Tauri window and menu bar icon listing
`yo sessions` through `yo-local`, built with `cargo build` only, and a
`PermissionRequest` hook answering a Claude prompt. Both were removed
afterwards.

#### What's shipped since

- **Claude Code:**
  - `claude agents --json` is documented as the supported way to read
    session state from outside. It's polled; nothing pushes it.
  - The agent view can reply to a background session, but can't answer a
    permission prompt there: that needs `claude attach`.
  - A `PermissionRequest` hook can answer a prompt (`decision.behavior`
    `allow` or `deny`). It runs for 600 seconds by default, and fires for
    background sessions too. Tried by hand in a tab (2.1.335):
    - the terminal's dialog is shown while the hook runs, so a hook waiting
      on yo hides nothing;
    - an answer from the hook dismisses the dialog ("Allowed by
      PermissionRequest hook"), and one in the terminal goes ahead
      without the hook;
    - but a hook left waiting isn't stopped then: it runs on until its
      timeout or the session ends, so yo's hook has to notice the prompt
      was answered.

    It also has `type: "http"` hooks, which yo doesn't need.
  - **Channels** (MCP servers that push events into a session) can relay
    permission prompts, with the terminal's dialog live beside them. They're
    a research preview, though: one that isn't on Anthropic's allowlist needs
    `--dangerously-load-development-channels`, whose confirmation is
    interactive, and Team and Enterprise organizations turn channels off
    unless an admin enables them. Not used; looked at again in later phases.
  - Remote Control has push notifications for prompts, on claude.ai and the
    phone only, with no local API.
- **Codex:**
  - Its TUI and `codex agents` share a background daemon by default
    (yo's sessions don't: they're started with `--no-daemon`).
  - `codex remote-control` and a desktop app (`codex app`) exist. Neither
    gives another program status or approvals.
  - App-server threads send approvals to every client subscribed to the
    thread (`item/commandExecution/requestApproval`,
    `item/fileChange/requestApproval`, `item/permissions/requestApproval`).
    The first answer wins, and a client that joins later with
    `thread/resume` gets the pending ones replayed.
  - The `PermissionRequest` hook can answer too (`allow` or `deny` only;
    `updatedInput` and `updatedPermissions` are reserved), and it runs in
    core, so in a tab and in an app-server thread alike. Codex's source runs
    the hooks before it routes the approval, so its own prompt may not show
    until the hook returns: checked first by the approvals step.
  - `notify` (one program per finished turn) is marked legacy.
- **Neither** pushes status to another program, so yo still reads session
  files, rollouts and its event log, as phase 3 does.

#### The daemon, looked at again

The app doesn't need it. The spike ran `yo-local` inside Tauri's Rust side,
as the TUI runs it, and listed the real sessions; the menu bar count came
from the same call. What a daemon would add:

- **Status pushed as it changes**, for several readers at once. The app is
  one reader, and can look every 2 seconds as the TUI does (or watch the
  files itself, later). Neither harness pushes its status, so a daemon would
  be polling too.
- **A held connection to Codex's app-server.** Not needed: yo connects per
  request, and approvals go through the hook (see [approvals](#approvals)).
- **One place to answer approvals.** The app is that place while it runs
  (see [approvals](#approvals)).
- **Being reachable over a network**, for a phone, a browser or the hub.
  That's phase 7.

So the daemon and `yo serve` move to phase 7, with the opt-in HTTP that's
their real reason. This reverses "the app talks to the daemon over its Unix
socket".

The app doesn't link `yo-local` itself, though, as the spike did: the
architecture rule that it may use only `yo-client` and `yo-proto` stays.
Instead the app starts **`yo _api`**, a hidden command that runs `yo-local`
(built as `yo tui` builds it) and serves the yo API as JSON lines on its
stdin and stdout, one request and one response at a time. `yo-client` is
the API over that pipe: its first transport, with the daemon's socket added
in phase 7. It holds both ends: `Client`, and `serve`, the loop `yo _api`
runs over `yo-local` (so `yo-cli` depends on it too, and the daemon can
serve the same calls). So:

- the app never links `yo-core`, and its workspace depends only on
  `yo-proto` and `yo-client`;
- the `yo` it runs is the one shipped beside it, so the two are the same
  version;
- the API's tests run both ways from phase 6, as planned (PR #183):
  `yo-local`'s tests, which pin what each call does for the TUI and the
  app, run on `Local` itself and again through `yo-client` to `serve`
  (what `yo _api` runs) over a pipe, so every new API call is tested both
  ways. `yo-client`'s own tests start a stand-in `yo` to check it's started
  again after it exits, and `yo-cli`'s run `yo _api` on the fake `Sys`;
- the pipe carries a line of JSON each way, a `Call` and its `Reply`
  (`yo-proto`'s), one at a time. A call isn't sent again when the pipe
  breaks, since it may have done its work (a message typed); the next call
  starts a new `yo _api`;
- the app opens no port, and the pipe is its own.

#### The app's shape

- **Where it lives:** `app/`, a workspace of its own (its own `Cargo.lock`
  and `deny.toml`), with the Tauri crate (`yo-app`, a binary) and the web UI
  in `app/web/`. It depends on `yo-proto` and `yo-client` by path. A workspace
  of its own because Tauri brings about 220 crates on macOS (about 310 on
  Linux), nine of them in two versions, and a license yo's `deny.toml`
  doesn't allow (`MPL-2.0`, from `cssparser` and `selectors` through
  `tauri-utils`; the `BSD-3-Clause` the research counted is only in
  Linux's graph). In yo's workspace they'd loosen its
  gates for every crate; in `app/`, they loosen only the app's, and
  `cargo xtask ci`'s cost is unchanged on Linux. `crates/yo-app`, a
  placeholder until step 1, moved there.
- **Tauri v2** (2.13), with the `tray-icon` feature (and, from step 2,
  `tauri-plugin-notification`). Built with `cargo build` and `tauri-build`
  alone: no `tauri-cli`, no Node. A release build turns on
  `tauri/custom-protocol` itself (`tauri-cli` would), or it runs as a dev
  build. The spike built clean in 22 seconds, debug.
- **The web UI: plain HTML, CSS and JavaScript modules, with no framework and
  no build step,** and no npm. The UI is small (a list, a detail pane, a
  form, a message box), and the words in it already come from yo-core (a
  `Session`'s state words), so it renders and doesn't decide. No npm means
  no JavaScript supply chain to review and no second toolchain in CI. If
  it grows past what plain modules carry, the next step is a small library
  vendored as files (Preact with `htm`, say), still with no build.
- **What it calls:** the `Api` it has today, through `yo-client` and a
  `yo _api` it starts (the `yo` installed beside the bundle, else the first
  on `PATH`), started again if it exits. The API runs on a thread of its own,
  as in the TUI, and the app looks every 2 seconds.
- **Testing:** `tauri-driver` doesn't run on macOS, so there are no
  end-to-end UI tests. The app's commands are plain functions over an
  `Api`, tested against a fake one. `yo _api` and `yo-client` are tested
  through `yo-local`'s tests, run both ways. The UI is kept thin enough that
  its check is by hand, listed in the PR.
- **The first version** shows and does what `yo tui` does: the session list
  with needs-you first, a detail pane, focus, send, resume, down (previewed),
  start (the brief in a text box, which ends the brief's shell quoting), and
  `yo messages`. Sweep can wait.
- **The menu bar icon:** a menu-bar-only app (no Dock icon:
  `ActivationPolicy::Accessory` and `LSUIElement`), its title the number
  of sessions that need you. Clicking it shows the window. The spike's title
  updated from the listing.
- **Notifications:** the app sends the needs-you notification while it runs,
  and clicking one focuses that session (the plugin reports clicks on
  desktop from 2.6.0). yo's own (`osascript`, `notify-send`), sent by the
  hook, are skipped while the app runs, so there's one per event. Off,
  they're as now. The plugin borrows Terminal's identity when the app isn't
  a bundle LaunchServices knows, so notifications need the `.app`, not the
  bare binary.
- **Launching:** `yo app` opens the `.app` (`open`, macOS), started on
  demand and left running. Starting at login can come later.

#### Step 1, as built

- **The menu bar:** a title, no icon: `yo`, then how many sessions need
  you if any (`yo 2`), or `yo ?` when the last look failed. The count is
  `Listing::needs_you`, counted by `yo-local` with the core's own rule
  (`needs you` or `waiting?`, as `--needs-me` keeps), over every record
  whatever the filter, so the app counts nothing itself. A left click
  shows or hides the window; its menu (a right click) quits.
- **The window:** the rows of `yo sessions`, a pane for the selected one
  (as `yo tui`'s), and Focus (or Enter, or a double click), which puts the
  window away once the tab's in front. Closing it hides it. The UI may call
  two commands, `look` (the latest look) and `focus`, and listen for the
  looks pushed to it, nothing else (`app/capabilities/main.json`, the
  commands declared in `build.rs`).
- **Its thread:** a `Worker` owns the API (a `Client` over `yo _api`),
  looks every 2 seconds and makes the UI's calls in between, so a call
  never runs on the main thread and the API is never shared. It's tested
  against a fake `Api`, with what the window shows checked by hand.
- **`yo app`:** `open` on the `yo.app` beside the running `yo`. An app
  `open` starts gets launchd's environment, not the shell's, so `yo app`
  passes on, with `open --env`, the settings yo reads (`PATH`, `HOME`,
  `XDG_*`, `CODEX_HOME`, `EDITOR`, the `YO_*` settings), never a session's
  identity (`CLAUDE_CODE_SESSION_ID`, `ITERM_SESSION_ID`, `TMUX`): without
  `PATH`, `yo _api` wouldn't find `gh` or `claude`, and without `YO_CONFIG`
  or `XDG_STATE_HOME` it could read another config and ledger than the
  shell's `yo`. `app` is left out of the mistyped-command check, since
  `api`, `apt` and `ape` are names people use.
- **The bundle:** `cargo xtask app` builds the app (with
  `custom-protocol`), builds `yo`, and assembles `target/debug/yo.app`
  (its binary, an `Info.plist` with `LSUIElement`, an `.icns` of
  `app/icons/icon.png`), signed ad hoc, so `target/debug/yo app` opens it.
  Step 4 puts the same bundle in the release.
- **Checked by hand** on macOS with Claude and Codex sessions: the count,
  the list and pane, and focus. The first look waits on macOS's Automation
  prompt (the app controlling iTerm2, for which tabs are open), as the
  bundle, not the terminal, is what asks; nothing shows until it's
  answered. An ad hoc signature changes with each build, so a rebuilt app
  may be asked again; step 4's release bundle has one signature per
  version.
- **Linux costs:** Tauri needs WebKitGTK 4.1, and the tray needs
  `libayatana-appindicator`. The tray's title shows only beside an icon, and
  GNOME shows tray icons only with an extension. The release's static musl
  binaries can't link WebKitGTK, so a Linux app needs a glibc build per
  distribution, or building from source. macOS first; Linux later, from
  source first.

#### Step 2, as built

- **Acting on a session:** the pane's Send (⌘↩), Resume, Down… and
  Down its sessions…, and the header's New session…, each one call on the
  yo API, the same calls `yo tui` makes (`send`, `resume`,
  `down_preview`/`down`, `start_options`/`start`), made on the worker's
  thread. Down shows the preview's lines, with Down offered only when the
  preview's `go` is set, and for children passes the preview's `keys` as
  `only`. The start form is `yo tui`'s, with the brief in a text box
  rather than `$EDITOR`. Nothing in the window decides whether an action
  is allowed: every button is there, and what yo refuses is said
  underneath in its words.
- **`yo messages`:** `Api::messages` (a `MessageFilter`, `yo messages`'
  `session` and `from`, giving `Message`s with the via and state as `yo
  messages` says them) is new on the yo API, so the app reaches the
  timeline through `yo-client` like everything else, and `yo-local`'s tests
  run it both ways. `yo mcp` still reads it from the core, as it did,
  since its output keeps the session ids the API's `Message` leaves out.
  The window shows it in place of the session list, newest first, every
  message or one session's, picked from a list of the sessions (the
  session list being hidden then), looked at again with each look while
  it's showing.
- **A session's history:** `Api::history(key)` (`yo_core::history`),
  added after trying step 2 by hand, when the messages view turned out not
  to be what a person looks for about one session: under Send, what the
  session was told, newest first: its brief (the first prompt of a session
  started with one), its prompts (the event log's `prompt` events of its
  harness id, else of its key before it has one, since a session started
  inside it inherits the key) and the messages to and from it. A prompt
  that is a message yo delivered (the same text, within the pairing
  window) is listed once, as the message. Prompts only where the
  harness's hook logs them (`Capabilities::logs_prompts`: Claude's
  `UserPromptSubmit`); Codex's hooks log none, its prompts being only in
  its rollout, so a Codex session's history is its brief (from its
  record, at its start) and its messages, and `History::prompts` says so
  for the window to show. Not its replies, which yo doesn't log; reading
  either harness's transcript, Codex's prompts with them, is #211.
- **Background sessions:** focusing a running background session takes it
  over in a tab (`plan_reach`, as `yo NAME` does). The window says so
  rather than surprising anyone: for one, Focus reads "Take over (opens a
  tab)", and Enter or a double click asks first in a dialog.
- **The UI's modules:** `ui.js` (what they share), `app.js` (the list, the
  pane, the keys), `actions.js`, `history.js` and `messages.js`; the list's keys are
  left alone while something's typed into or a dialog is open. The
  commands the UI may call are now `look`, `focus`, `send`, `resume`,
  `preview`, `down`, `options`, `start`, `messages` and `history`
  (`commands.rs`, `capabilities/main.json`), each by its own name.
- **Notifications:** the app's, through `tauri-plugin-notification`
  (2.8), sent from Rust only (the UI is granted none of the plugin's
  commands). It notifies a session that's come to need you since the last
  look (`needs you` or `waiting?`, as the menu bar counts; the hook
  notifies only `needs you`, from its event), none for the first look,
  titled as the hook titles its own (`yo: NAME needs you`) but with the
  state as `yo sessions` says it (`needs you: permission`) where the hook
  has the event's reason, since a look has no event (`worker::notes`), and
  only when the listing's `notify` says so:
  `Listing::notify` is new, `defaults.notify` and `YO_NOTIFY` read by the
  hook's own rule in `yo-local`, so the app reads no config. A click
  (`tap`, the notification carrying the session's key) focuses the
  session through the API; one that can't be focused shows the window,
  with why.
- **One notification, not two:** the app listens on `<state>/app/app.sock`
  (yo-core's `Paths::app_socket`), handed to it by `yo app` as
  `YO_APP_SOCKET` beside the settings it passes on, so the rule for the
  state directory stays in yo-core and yo-proto stays types only; an app
  opened some other way doesn't listen, and the hook goes on notifying.
  The socket is in a `0700` directory, itself `0600`, a stale one removed
  first, and refused while another app answers on it (`app/src/listen.rs`).
  For now it accepts each connection and closes it; the approvals step
  takes it over. The hook skips its own notification when
  `yo_core::approvals::app_runs` connects to it (`Sys::listening`: a
  connect and nothing sent; no peer check yet, since posing as the app
  gets nothing but yo's notification left out; the approvals step adds
  it). The connect doesn't wait: nothing there is refused at once, and
  the app accepts as soon as it's asked. The app notifies only while it
  holds the socket, so an app that couldn't bind leaves notifying to the
  hook.
- **Checked:** the calls through `yo _api` in a sandbox (`YO_DRY_LAUNCH`):
  start with a quoted brief of two lines, send, both down previews, down,
  resume, messages; the window and the notifications by hand, listed in
  the PRs.

#### Approvals

Answering a permission prompt from the app is possible for every harness
and runner, through the harnesses' `PermissionRequest` hooks:

| session | how the app answers |
| --- | --- |
| Claude in a tab | yo's `PermissionRequest` hook asks the app and waits. Tried: the dialog stays in the terminal, and whichever answers first wins |
| Claude in the background (`--bg`) | the same hook: it fires for background sessions (checked, 2.1.336) |
| Codex on yo's app-server | the same hook: it runs inside an app-server thread (phase 5, #166). Codex's own route, joining the thread to get its pending approval replayed, isn't used, so no approval goes through the yo API |
| Codex in a tab | not from the app: Codex shows its own prompt only once the hook returns (checked, 0.172.0), so the hook doesn't wait. It needs you, and the notification's click focuses the tab |

How it works:

- **The app listens** on a Unix socket in the state directory (`0600`, in
  the `0700` directory), while it runs, for approval requests only. It's not
  the yo API.
- **yo's hook** (`yo _hook`, given a `PermissionRequest`) connects to it.
  With no app running, it returns at once with no decision, as now. With
  one, it sends the session, the tool and its whole input, and waits for an
  answer on that connection. The wait is bounded: a deadline under the
  harness's hook timeout (600 seconds for both), after which it returns
  with no decision. A closed connection, a stall past the deadline, or an
  answer that isn't exactly an allow or a deny for this request gives no
  decision too, and the harness's own prompt stands.
- **The app** shows the request with the tool's input as it is (not only the
  model's description of it), and notifies. Allow or deny, once: never
  "always", since a rule is the person's to write in the harness, as yo
  never writes a Codex approval.
- **Answered in the terminal:** the app sees the session isn't waiting any
  more (its status), withdraws the request and closes the connection, so the
  hook ends. Quitting the app closes them all. (Claude's only, as built:
  see below.)
- **What's yo's, and what's the app's:** the request and answer are
  `yo-proto` types, the hook's side is yo-core's, and whether a session
  still waits is its status, which the API already gives. No approval call
  is on the yo API, so neither `yo _api` nor `yo mcp` can answer one. The
  app holds the socket and shows the requests, nothing more.
- **Only the app answers.** No CLI command, no TUI key and no MCP tool can,
  since a session allowed to run `yo` could otherwise approve its own
  prompts. An answer travels only on the connection the hook opened to the
  app.
- **Another process posing as the app,** say one that takes the socket's
  path while the app isn't running, would get every request and could
  answer them. So before it sends anything the hook checks, as it checks
  yo's Codex server's socket: the socket is the user's, `0600`, in the
  `0700` state directory; and its peer (`LOCAL_PEERPID` on macOS,
  `SO_PEERCRED` on Linux) is running the `yo-app` binary installed beside
  this `yo`. Failing either, it returns with no decision and logs why.
  That's yo's own path made hard to borrow, not a wall against the user's
  own processes: one running as the user can already rewrite the harness's
  settings to allow everything.
- **The one hook that may wait.** Every other still never fails or hangs.
  The approvals step adds this exception, bounded as above, to the
  security checklist and its tests.

Doing it for only some is acceptable: every session still shows "needs you",
and where the app can't answer it brings the tab forward, as `yo NAME` does
today.

#### Step 3, as built

- **Checked first** (Claude Code 2.1.336, Codex 0.172.0): Claude `--bg`
  fires `PermissionRequest`, takes a hook's allow, and says it's waiting
  (`claude agents`: `waiting`/`blocked`) the whole time the hook runs, its
  `Notification` (`permission_prompt`) firing about 6 seconds in. Codex in
  a tab shows "Running hooks" until the hook returns, and only then its
  prompt; so the hook waits only for Codex in the background
  (`Harness::waits_for_app`).
- **Claude's hook:** `PermissionRequest` joins the hooks yo's settings
  layer adds, the only one not `async`, with a `timeout` of 600 seconds.
  It logs nothing: Claude's own state says the session needs you. Codex's
  is the `PermissionRequest` hook `yo setup` already adds, which logs
  needs-you before it asks the app, as before.
- **The hook's side** (`yo_core::approvals`): the socket checked as the
  Codex server's is (`check_socket`, moved to `sock.rs` for both), then
  `Sys::connect_app`, a line of JSON each way, whose peer pid comes from
  `nix` (`LOCAL_PEERPID`, `SO_PEERCRED`): std has no stable call for it,
  and yo forbids unsafe code. The peer's program comes from the process
  table's new `exe` (`lsof`'s first `txt` on macOS, `/proc/PID/exe` on
  Linux), both the kernel's, not what the process says;
  `proc_pidpath` through the `libproc` crate would need `bindgen` and
  libclang to build. The wait is 570 seconds (`WAIT`). `yo _hook` prints
  the decision, the same JSON for both harnesses (a deny's message: "Denied
  in yo's app."), and says why there's none on stderr when something's
  wrong; with no app, nothing.
- **`app_runs`** (step 2's check, which leaves notifying to the app) makes
  the same checks, so a process posing as the app doesn't silence the
  hook's notification either; step 2's `Sys::listening` went with it.
- **The types:** `Ask` and `Answer` in `yo-proto`'s `approval`, which
  yo-core now depends on (yo-proto still depends on nothing of yo's).
- **Withdrawing, as built:** a request carries `shown_elsewhere`, from
  `Harness::prompt_beside_hook`. Claude's is withdrawn when a look at
  least 5 seconds after it came shows the session not needing you. Codex's
  isn't: while the hook waits, Codex shows its prompt nowhere, so nothing
  else answers it, and its status can't say (tried: code mode yields the
  tool call's output about 30 seconds in, which writes the rollout, so
  yo's status reads `working` while the approval still waits). Any request
  goes when its session leaves the listing, when its hook's connection
  closes, or after 600 seconds. A Codex request left unanswered is
  replayed to a client that takes the thread over (`yo NAME`), as Codex
  documents (tried).
- **The app:** `approvals.rs` holds the requests (a `Desk`, with nothing
  Tauri in it, tested with socket pairs), serves them on step 2's listener
  (`listen.rs`'s accept-and-drop loop went), and gives the window two more
  commands, `approvals` and `answer`; the window's `approvals.js` lists
  them above the sessions. A new request notifies (`yo: NAME asks to use
  TOOL`, as `notify` says), its click showing the window, and the session's
  needs-you notification isn't sent as well.
- **Checked by hand,** each with a throwaway session: Claude in the
  background allowed and denied from the app; Claude in a tab answered in
  the terminal, the request leaving the app by itself and the hook ending;
  Codex in a tab, its prompt shown at once with the hook logging and
  returning; Codex in the background allowed from the app, the request
  staying past the status's `working`.

#### The MCP server

A fit, as a small step of its own that needs neither the app nor a daemon:

- **`yo mcp`,** a stdio MCP server in the `yo` binary, over `yo-local`, with
  tools for what sessions do with yo now: `sessions`, `messages`, `start`,
  `send`, `down`.
- **What it fixes:**
  - a brief or message is a JSON string, not a quoted shell argument;
  - a session reads `sessions` as data, not by parsing a table;
  - each harness's own per-tool permissions apply (`sessions` allowed, `start`
    asked);
  - one integration serves Claude and Codex alike, both MCP clients.
- **What it doesn't do:** anything the CLI can't. It never answers approvals.
- **Installed by `yo setup`,** as a user-scope server for Claude
  (`mcpServers` in `~/.claude.json`, which yo edits already) and for Codex
  (`[mcp_servers.yo]`), asked as the hooks are.
- **Built by hand,** as the WebSocket client was: a few JSON-RPC methods over
  stdin and stdout, synchronous. `rmcp`, the official crate, needs tokio
  (about 70 crates). The protocol is moving (its 2026-07-28 revision drops
  `initialize`), so the step picks the revision both harnesses speak.
- **Later:** a channel would let yo deliver messages into a Claude session
  without typing, and relay prompts, once channels leave preview.

As built (#200):

- **Where:** `yo-cli`'s `mcp.rs`, run by `main` as `_hook` is, since stdin
  and stdout are the protocol's. Each call loads the config and ledger
  afresh (the server lives as long as its session) and goes through
  `yo-local`; a tool's answer is JSON text, and a refusal is the tool's
  error, which the model sees.
- **`messages` from the core:** the tool calls `yo-core`'s
  `messages::list` directly. The app's step 2 put `messages` on the yo API
  (see [step 2, as built](#step-2-as-built)), but the tool still reads the
  core, since its output keeps the session ids the API's `Message` leaves
  out.
- **`from`:** `Filter` and `Start` gained it, for `sessions --from` and a
  started session's report-back. It's an argument, as `--from` is: the
  server doesn't guess its caller from the environment, since a Codex
  app-server's threads share one process.
- **Names:** a tool's `session` is a ledger key, or a name or id that only
  one session has.
- **`send` with nobody watching:** `yo-local` built `unattended` refuses to
  type into a session yo can't tell isn't at a prompt (at planning and
  again just before typing), where the CLI and the TUI type with its tab
  brought forward for the person to see. Otherwise a model's "y" could
  answer another session's permission prompt.
- **`down`:** the harness's permission prompt before the call is the
  person's yes, so it's planned as `--yes` plans it: the preview, then the
  teardown of what the preview found (with `children`, only those), refused
  when the preview finds nothing to do.
- **Revisions, as tried:** Claude Code 2.1.335 first probes
  `server/discover` (the 2026-07-28 revision); "no such method" sends it to
  `initialize` with 2025-11-25. Codex 0.172.0 asks for 2025-06-18. The server
  answers 2024-11-05 to 2025-11-25 in the client's revision.
- **Permissions, as tried:** the tools carry MCP's hints (`readOnlyHint` on
  `sessions` and `messages`, `openWorldHint` on `start` and `send`,
  `destructiveHint` on `down`). Codex 0.172 runs the read-only two unasked
  and asks before the other three (`codex exec` refuses them); without
  `openWorldHint` it ran `start` and `send` unasked, so a model in Codex's
  sandbox could start an unsandboxed session. Claude asks for each until
  it's allowed. In a mode that asks nothing, every tool runs unasked. yo doesn't pre-allow the read-only two in its
  Claude settings layer: `--merge-settings` replaces a key's array, and
  `--uninstall` takes the whole key out, so a `permissions` there would
  overwrite or drop the person's own.
- **Registering:** Claude's `mcpServers.yo` in `~/.claude.json`, a user-scope
  server; Codex's `[mcp_servers.yo]`, appended to `config.toml` by the same
  module as trust, which otherwise only appends; it takes the table out (or
  replaces it, at the end) only when it holds exactly what yo writes. Both run `sys.exe()` with `mcp`, kept current on every
  `yo setup` as the Codex hooks are.

#### Distribution

- **No Developer ID.** Without one there's no notarization, and since macOS
  15 a downloaded unnotarized app needs "Open Anyway" in System Settings.
  Homebrew 5 deprecated `--no-quarantine`, and casks are quarantined, so a
  cask hits that too.
- **So the formula ships it.** A formula's download isn't quarantined
  (that's how `yo` itself runs). The macOS release tarball carries `yo.app`
  beside `yo`, signed ad hoc, and the formula installs both. One formula
  and one version, for the reason `yo tui` isn't a second binary: two would
  have to be released, found and kept at the same version. `yo app` finds
  the bundle beside its own binary.
- **The bundle** is assembled by `cargo xtask` (`Contents/MacOS`, an
  `Info.plist` with its identifier and `LSUIElement`, an icon), with no
  `tauri-cli`. It adds about 5MB to the macOS tarball.
- **Checked first** (#199): a release tarball installed by a throwaway
  formula into the Cellar. Homebrew left the ad hoc signature valid and
  added no quarantine; `yo app`, run through brew's link, opened the
  Cellar's bundle, which ran the Cellar's `yo _api`; its notifications
  came as yo's, not Terminal's, and a click focused the session. (They
  showed only once yo's notifications were allowed in System Settings:
  set "off" once, for an earlier build, macOS kept them but showed none,
  and listed them all once they were allowed.)
- **As built:** `cargo xtask dist`, on macOS, builds the app for each
  target (`--release`, with `custom-protocol`), assembles it as
  `cargo xtask app` does (the same function), with the release's version
  in its `Info.plist`, signs it ad hoc, and packs `yo.app` beside `yo`.
  The formula runs `bin.install "yo.app"` too. Homebrew links only the
  files in a formula's `bin`, not folders, and macOS's `current_exe` is
  the link (`/opt/homebrew/bin/yo`), so `yo app` follows links before
  looking beside `yo`, as the approvals hook's peer check already did,
  and both use one rule (`app::bundle`). Each version's bundle is in
  its own Cellar directory with its own signature, so macOS may ask for
  Automation again after an upgrade, and the app that's running stays
  the old one until it's quit.
- **Linux:** not released in phase 6.

#### Gates

- **`cargo xtask app`:** fmt, clippy, tests and `cargo deny` for `app/`,
  and `cargo xtask arch`'s rule for `yo-app` (only `yo-client` and
  `yo-proto`), unchanged, run on `app/`'s workspace. `cargo xtask ci` runs it
  on macOS, and skips it, saying so, elsewhere. `cargo xtask advisories`
  checks `app/` too.
- **CI:** the Linux job, as before, and a macOS job for the app, running
  `cargo xtask app` (the maintainer's choice on #194; standard runners are
  free for a public repository).
- **`app/deny.toml`** has yo's licenses plus `MPL-2.0`, and allows
  duplicate versions, approved on #194. It's checked for macOS's graph
  only, and its `bans.allow` lists every crate there, as yo's does, so a
  new one shows up in review.
- **The review skills** already name the app (least privilege). The
  approvals step adds its socket and the hook's wait to the security
  checklist.

#### Steps (proposed on #194)

1. **The app: look.** `yo _api` and `yo-client` over it (the API's tests
   run both ways), `app/` and its gates, the menu bar icon with the
   needs-you count, the session list and detail pane, and focus. `yo app`
   opens a bundle built locally.
2. **The app: act.** Send, resume, down, start, `yo messages`, and the
   app's notifications.
3. **Approvals,** as above.
4. **Distribution:** `yo.app` in the macOS release and the formula.
5. **`yo mcp`.**

## Shape

```
     yo (CLI)        yo tui        yo app (Tauri)     phone browser (phase 7)
         \             |                 |                  |
          \      the yo API (trait) -----+                  |
           \      |            \                            |
           \   in process    yo-client: a `yo _api`'s   opt-in HTTP
            \     |            pipe; socket (7) \          |
             \    |           yo serve (daemon, async) -----+
             \    |           API · event tailer · reach (phase 7)
              \   |                 |
              +------------ yo-core (sync) ---------------------------+
              | config · registry (repos, profiles, agents, homes)    |
              | ledger · resolve (`yo NAME`) · create · resume · down |
              | sweep · events · status                               |
              | harnesses: claude · codex · ...                        |
              | runners: iterm · tmux · ...                           |
              | background: each harness's own, taken over in a tab   |
              | sys: clock, ids, processes, fs roots (fakeable)       |
              +-------------------------------------------------------+
```

- The CLI calls `yo-core` directly and works with no daemon running, as
  today.
- The TUI and the app use **the yo API**: one trait, with its types in
  `yo-proto`, and two implementations.
  - **In process,** over `yo-core` and the event log files, with no daemon.
    The TUI uses it from phase 4.
  - **Over `yo-client`:** from phase 6, to a `yo _api` it started, over that
    process's stdin and stdout. The app uses it (see
    [the daemon, looked at again](#the-daemon-looked-at-again)). From
    phase 7, also to a daemon through its Unix socket, for a phone and the
    hub.

  Nothing above the trait knows which implementation it has.
- **Sessions needn't be local.** Once the hub exists, this machine's
  daemon is how the TUI and app reach every machine's sessions, so nothing
  in the TUI or app assumes a session is on this machine.
- **The browser path** (a phone, UI development) doesn't use `yo-client`,
  which is Rust: the web UI talks to the daemon's opt-in HTTP directly.
- There is one CLI binary, `yo`, with `yo tui` (and later `yo serve`) among
  its subcommands. No `--mode=` flag: `mode` already means in place vs
  worktree.
  Ratatui adds about 0.45MB to a 2.9MB binary, which isn't worth a binary of
  its own: two would have to be released, found and kept at the same
  version. `yo-tui` is a library, so a split stays cheap if that changes.
  The app is the exception: Tauri is about 220 crates and a webview, too
  much for every CLI user, so `yo.app` is a second binary. It's shipped in
  the same macOS tarball and formula, so it's released, found and versioned
  with `yo` all the same.

As built in phase 4 (#120, #121, #122), the yo API is what the
TUI calls, and grows with it:

- **`yo-proto`** holds `Api` (`sessions(&Filter) -> Listing`, `focus(key)
  -> Done`; from step 2, `send(key, text)`, `resume(key)`,
  `down_preview(&Down) -> Preview` and `down(&Down)`, `sweep_preview() ->
  Sweep` and `sweep(paths)`; from step 3, `start_options() ->
  StartOptions` and `start(&Start)`) and its serde types. A change a person should
  see first is two calls, a preview and the change, and the change plans
  again rather than trusting the preview, so what's refused by then is
  refused still. A `Session` is a row of `yo sessions` with
  what the detail pane shows, its state words (`needs you: permission`)
  already said by yo-core, so every view says them the same way. A
  `Listing` carries the repos and harnesses among all the records, for
  choosing a filter, and when it was looked at. It depends on nothing of
  yo's.
- **`yo-local`** holds one `status::Lister`, the context and the runners
  `yo-cli` chose (so `YO_DRY_LAUNCH` holds), and maps the core's rows to the
  API's. `focus` goes through `reach::plan_focus_key`, the same plan
  `yo NAME` runs for a running session, and returns its notes. Each
  action runs the plan its command runs: `send` is `yo NAME --no-focus
  'text'`'s `plan_reach` (#125: typed with the tab left where it is); `resume` refuses what `yo resume` does
  (`reach::check_resume`, moved out of yo-cli for it); `down` is
  `plan_down_named`, or for the children `plan_down_children_of` the
  selected session, planned as `--yes` plans them (the person's yes was
  the preview's), and only those the preview listed (`Down::only`, from
  `Preview::keys`, is its `only`: a child outside it is skipped there, in
  the core, as sweep's are by `SweepOpts::only`); the preview is `down::describe` and
  `down::children_lines`, the words `yo down --dry-run` prints, moved into
  yo-core so both say the same;
  `sweep` is `plan_sweep` with `SweepOpts::only`, the checked paths, each
  classified again. `start` is `yo`'s own create: a `CreateRequest` with
  the form's `--repo`, `--profile`, `--harness`, `--model` and `--title`
  and the arguments `NAME 'brief'` (`-` for an unnamed one), through
  `plan_create`, so it refuses what `yo` refuses; since it never goes
  through `resolve`, it always creates, as `yo` does given a flag. A name
  that's a repo's or a profile's is refused: `yo` would read it as
  `--repo` or `--profile`, and the brief as the name. A URL
  whose repo isn't registered is refused rather than placed: placing it can
  clone, and the CLI asks where it goes first. A question a plan would ask
  at a terminal (Codex's trust) is answered no: nobody can be asked from
  inside the TUI's screen.
- **`yo-tui`** sees only the trait: `yo-cli` builds a `yo_local::Local`
  and hands it over. The API runs on a thread of its own, so keys never wait
  for a look (asking gh for PRs takes a second); the TUI asks it to look
  again with a new filter, or to act, and it looks again after each and
  every 2 seconds on its own. Its modes (the list, a message being typed,
  a teardown's preview, sweep's checkboxes, the new session's form) are
  only what's on screen; whether an action is allowed is the API's to say.
  The brief is written in the person's editor (`$VISUAL`, `$EDITOR`, else
  `vi`, its words run with the path after them, no shell) on a new 0600
  temporary file, with the TUI's terminal handed back while it runs; saved
  empty, nothing starts. One that's refused keeps its brief in the form,
  to edit again. `cargo xtask arch`
  holds the TUI to `yo-proto`.

## Crates

A Cargo workspace:

| crate | kind | what it holds |
| --- | --- | --- |
| `yo-core` | lib, sync | everything that's site logic today, plus harnesses and the iTerm and tmux runners; see [the core's API](#the-cores-api) |
| `yo-cli` | bin `yo` | clap commands, flags, output rendering, prompts. Thin over `yo-core` |
| `yo-proto` | lib | the yo API: its trait and types (requests, responses, the event stream), shared by daemon and clients; an OpenAPI spec is generated from them. Types only |
| `yo-local` | lib | the yo API in process, over `yo-core` and the event log files: what the TUI uses with no daemon |
| `yo-client` | lib | the yo API over a pipe to a `yo _api` it started (phase 6, for the app), then over this machine's daemon's Unix socket (phase 7). Later, also over HTTPS, for daemons reaching the hub and each other. Also `serve`, the other end, which `yo _api` (in `yo-cli`) runs over `yo-local` |
| `yo-daemon` | lib, async | phase 7: `yo serve`, the API over a socket and opt-in HTTP, and the event tailer |
| `yo-tui` | lib | `yo tui` |
| `yo-app` | bin, Tauri | `yo app`: the Tauri shell around `web/`, in `app/`, a workspace of its own (from phase 6). Calls the yo API through `yo-client`, in a `yo _api` it starts; tray, notifications, approvals' socket, shortcut. No yo logic |
| `xtask` | bin, dev | the gates, run the same way locally and in CI (`cargo xtask ci`); see [how it's built](#how-its-built) |
| `app/web/` | not Rust | the web UI: plain HTML, CSS and JavaScript modules, no build. Inside `yo-app`, and from phase 7 served by the daemon's opt-in HTTP |

Inside `yo-core`:

```
yo-core/src/
  sys.rs        Sys: clock, ids, rng, process table, command runner, env, paths, sockets
  ws.rs         a WebSocket client, as little as Codex's app-server needs: its frames and handshake, over a stream Sys connected
  fake.rs       the fake Sys, for tests (the `fake` feature); outside sys.rs, so not exempt from its bans
  error.rs      yo-core's errors; the CLI renders them
  paths.rs      XDG dirs, config path, state dir, worktree roots
  machine.rs    this machine's id
  config.rs     the config file: types (serde, deny_unknown_fields, the file's order kept), load, add-repo and add-profile
  ojson.rs      JSON that keeps its key order, for files yo edits in place (the config, ~/.claude.json)
  place.rs      an unregistered URL's repo: a profile's, --add-to's, asked, or a guest; cloned and registered
  registry.rs   resolved repos, profiles, agents, homes; precedence (flag > repo > profile > defaults, env beats file)
  git.rs        the git CLI: worktrees, branches, remotes, status, default branch
  github.rs     the gh CLI: PR and issue titles, PR listings by branch (for sweep and the status rows); URL parsing
  ledger.rs     session records: load, write, drop, liveness, sync, the hook; later put, adopt, retitle, get
  resolve.rs    `yo NAME`: the ordered lookup
  reach.rs      reaching what it found: focus a running session (typing the message), resume a stopped one
  create.rs     plan a new session: INPUT (unnamed, PR, issue, existing or new branch), worktree, branch, title, codename, brief
  session.rs    for the ledger commands: where a directory sits (a yo worktree, a clone), a session by query, recording one
  down.rs       tear down the current session, another by name, or the ones it started
  end.rs        end a running session the way a closed terminal would (down, when closing its tab doesn't)
  sweep.rs      classify worktrees; remove
  naming.rs     codenames, titles, truncation
  plan.rs       Plan and Action: what a command will do, before it does it
  events.rs     event types, append, read, tail
  status.rs     the status model: a fold over records, liveness and events
  harness/      the Harness trait; claude.rs (live sessions; later settings layer, trust, memory, hooks, agents), codex/ (codex/server.rs: yo's app-server and its JSON-RPC client)
  runner.rs     the Runner trait, the dry runner; iterm.rs (and its scripts in iterm/), tmux.rs
  background.rs background sessions (phase 5): started, taken over in a tab and stopped through each harness's `Background`; not a runner
  message.rs    delivering a message: choosing a method, and the result
```

## The core's API

These signatures are the shape, not the final code: phase 1 may rename things.

### Effects go through `Sys`

Everything that's nondeterministic or touches the outside goes through one
trait object. The real one does what bash does today; tests use a fake
(`yo-core`'s `fake` feature, so `yo-cli`'s tests can use it too). This is
what makes the suite possible.

```rust
pub trait Sys: Send + Sync {
    fn now(&self) -> SystemTime;
    fn new_session_id(&self) -> String;              // a v4 UUID; today: uuidgen
    fn pick(&self, n: usize) -> usize;               // codenames; today: $RANDOM
    fn env(&self, key: &str) -> Option<String>;      // Some("") is set but empty
    fn home(&self) -> PathBuf;
    fn cmd(&self) -> &dyn CommandRunner;             // git, gh, osascript, claude, codex
    fn procs(&self) -> &dyn ProcessTable;            // a pid's comm (None: not running), tty, ppid; and signal(pid, HUP | TERM)
    fn hostname(&self) -> String;
    fn exe(&self) -> PathBuf;                        // this yo, for hooks that call it back
    fn sleep(&self, d: Duration);                    // iTerm loading a profile yo just wrote
    fn interactive(&self) -> bool { false }          // stdin and stdout a terminal, so yo can ask
    fn read_answer(&self) -> Option<String> { None } // a line of stdin: a [y/N] answer
    fn connect(&self, path: &Path) -> io::Result<Box<dyn Socket>>; // a WebSocket over a Unix socket: Codex's app-server
}

pub trait Socket: Send {
    fn send(&mut self, text: &str) -> io::Result<()>;
    fn recv(&mut self, wait: Duration) -> io::Result<Option<String>>; // None: nothing within `wait`
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, cmd: &CommandSpec) -> io::Result<Output>;   // program, args, cwd, env, stdin
    fn spawn(&self, cmd: &CommandSpec) -> io::Result<()>;     // left running after yo exits
}
```

Files are touched with plain `std::fs` under paths the `Sys` gives (`home`, and
XDG variables via `env`), so a throwaway `HOME` sandboxes them, as today.

`connect` is the seam for Codex's app-server (phase 5, #158): the real one
connects a `UnixStream` and opens WebSocket over it (`ws.rs`, written by
hand: the handshake, masked text frames out, pings answered), and the fake
is a scripted JSON-RPC server, answering each method as a test sets and
keeping what it was sent. The JSON-RPC client sits above it, in
`harness/codex/server.rs`, so `yo-core` stays synchronous and gains no
crate: not `yo-client` (the yo API, to yo's own daemon) nor `yo-daemon`
(async).

The real `Sys` takes its randomness from `/dev/urandom`, asks `ps` whether a
pid is alive and what it is, and sends signals with `kill` (only `down` does,
to end a session its tab left running), rather than pulling in `uuid`, `rand` or `libc`
(the workspace forbids `unsafe`). The fake lives in `fake.rs`, not under
`sys.rs`, so the banned calls `sys.rs` may make aren't open to it; other
crates use it only as a dev-dependency feature.

### Context and config

```rust
pub struct Ctx {
    pub sys: Arc<dyn Sys>,
    pub paths: Paths,           // config path, state dir, settings dir, ...
    pub registry: Registry,     // config resolved: repos, profiles, agents, global settings
    pub harnesses: Vec<Box<dyn Harness>>,
}

impl Ctx {
    /// Soft load: a missing config is single-repo mode against the cwd, as today.
    pub fn load(sys: Arc<dyn Sys>, cwd: &Path) -> Result<Ctx>;
}

pub struct Config {            // the JSON file, as today, plus harness settings
    pub defaults: DefaultsCfg,
    pub profiles: Ordered<ProfileCfg>,
    pub repos: Ordered<RepoCfg>,
    pub repos_in: Vec<Text>,                       // ~/ expanded when resolved
    pub agents: Ordered<AgentCfg>,
    pub harnesses: Ordered<HarnessCfg>,            // new in phase 2, optional: command, extra args per harness
}
```

`Ordered<T>` is a JSON object that keeps the file's order, because order is
behavior: the first repo registered is the default one, and repos are listed
in that order. `Text` is a scalar taken as its text, as bash takes it (a number
or a boolean, too).

```rust

impl Registry {
    pub fn load(sys: &dyn Sys, config: &Path, cwd: &Path) -> Result<Registry>;  // single-repo mode with no file
    pub fn repos(&self) -> &[Repo];                            // registration order
    pub fn repo(&self, key: &str) -> Option<&Repo>;
    pub fn repo_at(&self, dir: &Path) -> Option<&Repo>;        // the repo whose clone is dir
    pub fn default_repo(&self) -> Option<&Repo>;               // YO_DEFAULT_REPO, else the first
    pub fn repos_of_profile(&self, name: &str) -> impl Iterator<Item = &Repo>;
    pub fn detect_repo(&self, sys: &dyn Sys, dir: &Path) -> Option<&Repo>;  // by remote, else by clone
    pub fn repo_for_url(&self, sys: &dyn Sys, url: &str) -> Option<&Repo>;  // any GitHub URL
    pub fn github_for(&self, sys: &dyn Sys, repo: &Repo) -> Option<String>; // owner/repo
    pub fn base_ref(&self, sys: &dyn Sys, repo: &Repo) -> String;
    pub fn profile(&self, name: &str) -> Option<&Profile>;
    pub fn profile_of(&self, repo: Option<&Repo>, picked: Option<&str>) -> Option<&Profile>;
    pub fn profile_for_owner(&self, owner: &str) -> Option<&Profile>;
    pub fn agent(&self, name: &str) -> Option<&Agent>;
    pub fn home_repo(&self, name: &str) -> Option<&Repo>;      // later: NAME-home
    pub fn layered<T>(&self, flag: Option<T>, repo: Option<&Repo>, picked_profile: Option<&str>,
                      of_repo: impl Fn(&Repo) -> Option<T>, of_profile: impl Fn(&Profile) -> Option<T>,
                      default: T) -> T;
    pub fn mode(&self, flag: Option<Mode>, repo: Option<&Repo>, picked: Option<&str>) -> Mode;
    // branch_prefix, claude_cmd, window_group, memory_dir, title_prefix, ...: each over `layered`
}
```

`Registry::layered` is the one place precedence lives: flag, then repo, then
profile, then `defaults`. Each setting is a named method over it. A global
setting's environment variable beats the file when it's set, even to nothing,
as bash's `${X+x}` does; `Defaults` holds the global settings resolved that
way. Today that's spread over `*_for` functions.

Harnesses are looked up through `Ctx::harnesses` (`Ctx::harness(name)`,
`Ctx::harness_of(record)`); their settings (`harnesses.<name>`: `command`
and `args`) are in the registry's `Defaults`, and `Registry::harness` layers
the `harness` setting like `mode`.

Two small differences from bash, both deliberate: a profile's `owners`
written as one string is split into words (bash scanned it a character at a
time, which no one meant), and keys made only of dots are refused.

The machine id isn't in `Ctx`: it's read (and made, the first time) when a
ledger record is written, so commands that write nothing never create it.

A setting, `harness` (default `claude`, `YO_HARNESS`), sits at every level
like `mode` does, with a `--harness=H` flag (phase 2). The `claude` setting
stays, as the `claude` harness's command: a profile's `claude`, then
`YO_CLAUDE_CMD` or `defaults.claude`, beat `harnesses.claude.command`, which
is the same setting for any harness. The Claude harness does that layering
itself (`Harness::command`), so the registry names no harness.

### The ledger

The record keeps today's fields and adds `machine` and `harness`. The file
layout stays: one JSON file per session in `$XDG_STATE_HOME/yo/sessions/`,
keyed by the worktree path.

```rust
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub worktree: PathBuf,
    pub session_id: Option<String>,       // the harness's id; not always a UUID, not always known at launch
    pub name: Option<String>,
    pub title: Option<String>,
    pub repo: Option<String>,
    pub profile: Option<String>,
    pub mode: Option<Mode>,               // worktree | here
    pub guest: Option<String>,            // owner/repo of a guest repo
    pub agent: Option<String>,
    pub home: bool,                       // an agent's home
    pub remote_control: Option<String>,
    pub codename: Option<String>,
    pub brief: Option<String>,
    pub from: Option<String>,             // new; --from, the session it reports back to (down --children)
    pub by_id: bool,
    pub harness: Option<String>,          // new; absent = claude
    pub machine: Option<MachineId>,       // new; absent = this machine
    pub runner: Option<RunnerKind>,       // new; absent = iterm
    pub created_at: Option<i64>,          // unix seconds, as bash writes them
    pub updated_at: Option<i64>,
    pub ended_at: Option<i64>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,   // unknown keys survive a rewrite
}

pub struct Ledger { /* sys, paths */ }

impl Ledger {
    pub fn all(&self) -> Vec<Entry>;                          // Entry = key + record
    pub fn write(&self, e: &mut Entry) -> Result<()>;         // back to its own file; stamps updatedAt, machine
    pub fn put(&self, rec: Record) -> Result<Key>;
    pub fn adopt(&self, a: &Adopt, live: &[LiveSession]) -> Result<Key>;  // refuses a worktree's record its running session holds
    pub fn drop(&self, key: &Key) -> Result<bool>;            // false: there was none
    pub fn drop_dir(&self, worktree: &Path) -> Result<bool>;
    pub fn retitle(&self, key: Option<&str>, id: Option<&str>, cwd: &Path, title: &str) -> Result<bool>;
    pub fn learn_id(&self, key: &Key, session_id: &str) -> Result<()>;  // a harness that names its own ids
    pub fn sync(&self, clones: &[SyncClone], live: &[LiveSession]) -> Result<Vec<Adopted>>;
    pub fn hook(&self, ev: &HookEvent);                       // never fails the caller
    pub fn get(&self, q: &str) -> Result<Option<Entry>, Vec<Entry>>; // id or dir, 8+ prefix, name; the harness's transcripts are session::find's fallback
}

pub enum HookEvent {                                          // from Harness::hook_event
    Start { id: String, cwd: PathBuf },
    End { id: String, cwd: PathBuf, deliberate: bool },       // Claude: /exit, ctrl-d
}

pub enum State { Running { pid: u32 }, Ready, Ended, Gone, NoId }

pub fn state_of(rec: &Record, live: &[LiveSession]) -> State;   // today's status_of

// runner.rs: whether a running session still has a tab, by its terminal or
// the tab recorded at launch (Record::tab), against what its runner shows;
// and, for down, whether it's in view in that tab or hidden there. Each
// kind answers for itself (iTerm knows a workgroup's hidden member).
pub enum Tab { Held, Gone, Unknown }
pub enum Seen { InView, Hidden, Unconfirmed, Closed }
impl RunnerKind {
    pub fn tab_of(self, tabs: Option<&Tabs>, tab: Option<&str>, tty: Option<&str>) -> Tab;
    pub fn seen(self, tabs: &Tabs, s: &Sought) -> Seen;
}
```

`(no tab)` in `yo sessions` is `Running` with `Tab::Gone`: the
harness still lists the session, but its tab is gone (#35). `Unknown` (the
runner can't say, or no tab was recorded and its terminal isn't shown) reads
as having its tab.

Writes go to a temporary file followed by a rename, as today, with sorted
keys and two-space indents. One difference: Python escaped non-ASCII text
(`\u00e9`), and serde writes it as UTF-8; both read back the same. A record
goes back to the file it came from, even when its session id has changed
(after a `/clear`). `sync` returns what it adopted, for the CLI to report,
rather than printing it.

**One session per worktree record.** A worktree's record is keyed by its
path, so a second session running in the same worktree (a test session
started there, a `yo adopt` from another tab) would otherwise take it over.
Neither `sync` nor `adopt` replaces a record whose own session is still
running: `sync` skips the newcomer, and `adopt` refuses, naming the session
that holds it. A record whose session isn't running is replaced as before, and
takes the new session's `harness` with its id, so `resume` runs the tool the id
belongs to (#81). Launches can't collide: a worktree launch refuses a worktree path that
exists, and one in place is keyed by an id yo made up (#66).

The ledger hook has no such check. Claude's is only in the settings layer of
sessions yo launches, which also get `YO_SESSION_KEY`, so a `claude` started by
hand runs no hook (`yo setup --merge-settings` doesn't add one), and Codex gets
no start hook. A `claude` that does run it without the key, say one handed that
layer by hand, still matches by directory and takes the record (#72).

**Session ids known late.** yo picks a Claude session's id before launching it
(`--session-id`), which is how the ledger knows a session before it has
started, and how `resume-all` brings back one that crashed early. Other
harnesses may only report an id once they're running. For those, the record is
written with no id, and `learn_id` fills it in when the harness reports one: by
its hook, by its list of live sessions, or from a background session's start (Codex's `thread/start`). Until then
the record is `no-id`, as a record without an id is today.

### Commands as plans

Every command that changes something first builds a `Plan`, then runs it.
`--dry-run` prints the plan; tests assert on it. Sweep, `down`, `resume-all`
and creating a session all get dry runs from one mechanism.

```rust
pub struct Plan { pub notes: Vec<Note>, pub actions: Vec<Action> }

pub enum Action {
    Clone { url: String, into: PathBuf },
    RegisterRepo { profile: Option<String>, key: String, path: PathBuf },
    Fetch { repo: PathBuf, refspec: String },
    AddWorktree { repo: PathBuf, path: PathBuf, branch: BranchSpec },
    RemoveWorktree { repo: PathBuf, path: PathBuf },
    DeleteBranch { repo: PathBuf, branch: String },
    MirrorFiles { from: PathBuf, to: PathBuf, files: Vec<PathBuf> },
    Prepare(HarnessPrep),            // a harness's setup: Claude's settings layer, trust, local settings, memory
    PutRecord(Record),
    DropRecord(Key),
    Launch(LaunchSpec),
    Deliver(Delivery),               // a message; see [messages](#messages)
    CloseOwnTab,
}

pub fn plan_create(ctx: &Ctx, req: CreateRequest) -> Result<Plan>;
pub fn plan_reach(ctx: &Ctx, e: &Entry, st: State, label: &str, o: &ResumeOpts) -> Result<Plan>; // what resolve found
pub fn plan_resume(ctx: &Ctx, q: &str, opts: ResumeOpts) -> Result<Plan>;
pub fn plan_resume_all(ctx: &Ctx, opts: ResumeOpts) -> Result<Plan>;
pub fn plan_down(ctx: &Ctx, here: &Path, opts: DownOpts) -> Result<Plan>;
pub fn plan_sweep(ctx: &Ctx, opts: SweepOpts) -> Result<(Vec<Verdict>, Plan)>;

pub fn execute(ctx: &Ctx, plan: &Plan, runners: &Runners, out: &mut dyn Report) -> Result<()>;
```

`Report` is where output goes: the CLI renders it as today's text; the daemon
turns it into events. The core never prints.

As built in phase 1, not every command that changes something has a plan
yet. `resume-all` plans each session with `plan_resume`, but choosing which
ones (only `ready`, and not those running without a tab, which it lists
instead) happens in `yo-cli`, and its `--dry-run` lists them rather than
printing a plan; `resume` refuses running and gone sessions in `yo-cli` too.
What a running session without a tab is, and the wait for those still
exiting, are `yo-core`'s (`reach::tabless`, `reach::await_tabless`). `adopt`, `forget` and `title` write the ledger directly, and
`title` and `adopt` call the iTerm runner's own methods rather than going
through `Runner`. `down --children` is planned in `yo-core`
(`plan_down_children`: a plan per child, and why each skipped one is
skipped), but `yo-cli` runs the plans one after another, going on past one
that fails. `config edit` runs `$EDITOR` outside `Sys`, and `setup` runs a harness's
command (`codex`) interactively, after a yes, to approve yo's hook there. These move
into `yo-core` plans (`plan_resume_all` and small ones for the ledger
commands) when the daemon or the TUI needs them, no later than phase 4.

### `yo NAME`

Resolution is a pure function over the registry, the ledger and the live
sessions. It returns what NAME means; the caller acts on it.

```rust
pub enum Resolved {
    New,                                    // a flag, a repo or profile (positionally), or nothing matched
    Agent(String),                          // a registered agent
    Live(LiveSession),                      // by the harness's own name for it
    Ledger(Box<Entry>, State),              // by yo name, id, 8+ prefix; running, ready or ended
    Home { repo: String, target: HomeTarget }, // NAME-home: running, else live there, else latest ready, else new in place
    NearCommand { name: String, command: String }, // nothing matched, no flag, and NAME looks like a mistyped command
}

pub fn resolve(reg: &Registry, entries: &[Entry], live: &[LiveSession],
               args: &[String], has_flags: bool, commands: &[&str]) -> Result<Resolved, Ambiguous>;
```

Today this order is spread over `main`, `cmd_reach` and `cmd_home_reach`.
Having it in one function, tested case by case, is one of the main things the
port buys.

Where the lookup would end in `New` with no flags and NAME looks like a
mistyped command (`yo setpu`, by `near_command`), it returns `NearCommand`
instead, and the CLI refuses with the command it looks like. The CLI passes
clap's visible commands and aliases as `commands`, since only it knows
them. `yo -- NAME` counts as a flag, so it always creates.

## Harnesses

A harness is a coding agent's CLI: `claude`, `codex`, and later others. Most of
what's Claude-specific in yo today is in how it prepares, launches and watches
a Claude session, not in runners or sessions. All of that moves behind one
trait.

Like the rest of the core's API, the trait grows with the commands that use
it: phase 1's foundations have `name`, `live`, `capabilities` and `hook_event`, create added
`tui_command` and `prepare` (Claude's steps are `Action::Prepare(Prep::Claude(..))`; the
settings layer and memory directory are plain `WriteFile` and `MakeDir` actions), and
reaching and the ledger commands added `resume_command` and `session_cwd` (where a
session ran, from the harness's own records: Claude's session files, else its transcript).
Phase 2 added `default_command` and `command` (its configured command), `ids`,
`inside` (yo runs inside one of its sessions: Claude's `CLAUDECODE`) and
`persona_dir` (where its agents are defined: Claude's `.claude/agents`, in a
checkout and under `HOME`), `reported_id` (an id learned after launch) and
`report_back` (how a session reaches the one `--from` names). `reach_hint`
(#50) says how else to reach a running session whose tab yo can't find:
Claude's is Remote Control or `SendMessage`; Codex has none, so yo only
suggests ending and resuming it. #48 added
`global_hook` (a ledger hook in the harness's own hooks file, which `yo
setup` adds when asked: Codex's), and `prepare` may return an `Action::Ask`,
a step taken only if the person says yes at a terminal (Codex's trust).
#59 lets `prepare` add flags for the launch (`Prepared::args`, handed on in
`SessionSpec::args`; Codex's status line), and gives it the configured
command, so it can see what the person passes already.
#216 added `program`, the process a harness's sessions run as, for iTerm's
triggers and the process table: its default command's first word, but
`antigravity` for `agy`, which is a link to it.

```rust
pub trait Harness {
    fn name(&self) -> &str;                                       // "claude", "codex"

    // required
    fn tui_command(&self, s: &SessionSpec) -> Argv;              // start its TUI in s.dir, with s.name and s.first_message
    fn resume_command(&self, id: &str, s: &SessionSpec) -> Argv; // reopen a session in its TUI
    fn ids(&self) -> IdPolicy;                                    // yo picks the id | the harness reports it
    fn live(&self, sys: &dyn Sys) -> Vec<LiveSession>;            // what's running now: id, pid, cwd, name

    // optional: what a harness has, it says here
    fn capabilities(&self) -> Capabilities;
    fn hook_event(&self, payload: &str) -> Option<HookEvent> { None }  // its ledger hook's payload, made neutral
    fn log_event(&self, payload: &str) -> Option<(String, EventKind)> { None }  // its hook's payload, as an event
    fn usage_event(&self, payload: &str) -> Option<(String, EventKind)> { None } // its status line's input
    fn global_hook(&self, sys: &dyn Sys) -> Option<GlobalHook> { None } // a hook yo setup adds to its own hooks file
    fn prepare(&self, ctx: &Ctx, s: &SessionSpec) -> Result<Vec<HarnessPrep>> { Ok(vec![]) }
    fn relay(&self) -> Option<&dyn Relay> { None }
    fn background(&self) -> Option<&dyn Background> { None }     // phase 5: see "Background sessions"
}

pub struct Capabilities {
    pub settings_layer: bool,     // Claude: --settings, composed per session
    pub memory: bool,             // Claude: autoMemoryDirectory
    pub personas: bool,           // Claude: --agent; yo's `agents`
    pub ledger_hooks: bool,       // Claude: SessionStart / SessionEnd call yo (`_session-hook`, then `_hook`); Codex: SessionEnd, from yo setup
    pub remote_control: bool,
    pub models: bool,             // --model
}

pub struct SessionSpec {
    pub dir: PathBuf,
    pub name: String,             // yo's name; passed to the harness so others can address it
    pub id: Option<String>,       // when the harness lets yo pick it
    pub model: Option<String>,
    pub persona: Option<String>,
    pub codename: String,         // "Plucky Gary": yo picks it; the harness decides how the session is told
    pub first_message: Option<String>, // the brief, without the codename
    pub permission_mode: Option<String>,
}
```

- **The Claude harness** owns what's Claude-specific in yo today:
  `--session-id`, `--settings` and the composed settings layer, the trust
  seeding in `~/.claude.json`, each worktree's `.claude/settings.local.json`
  (MCP pre-approval), shared memory, `--agent` and agents' homes, the ledger
  hooks, Remote Control names, and live sessions and their status from
  `~/.claude/sessions`. It tells the session its codename at the end
  of the first message, or with `--append-system-prompt` when the message is
  a slash command, whose arguments it would otherwise join. It also starts
  passing `--name <yo name>`, so other sessions (and the relay) can address
  it by yo's name. Another harness tells the session its codename however it
  can.
- **The Codex harness** (phase 2, `harness/codex.rs`) is the second
  implementation: launch, resume, live sessions, a ledger record with an id
  learned after launch, and messages typed into its tab. From phase 5 it
  runs in the background on an app-server yo starts (see
  [background sessions](#background-sessions)). Everything else is "not available"
  until Codex offers it. What Codex 0.172.0 turned out to offer:
  - **Ids:** Codex picks them (UUIDs) and has no flag to take one, so
    `ids()` is `Reported`. The record is written at launch with none, and
    `Ctx::learn_ids` (run by the commands that read the ledger, but not on
    a dry run, which writes nothing) fills it in with `reported_id`: the
    first TUI rollout in the session's directory, within a day of its
    `createdAt`, whose developer instructions carry the record's codename,
    that no other record has. The codename ties the rollout to the launch,
    so a later session in the same directory is never taken for it. A rollout
    (`~/.codex/sessions/YYYY/MM/DD/rollout-*-<id>.jsonl`) starts with a
    `session_meta` line (`id`, `cwd`, a UTC `timestamp`, `source: cli`).
    Codex writes it only with the first message, so a Codex session always
    gets one (with no brief, it's asked to introduce itself).
  - **Live sessions:** no status command and no pid files. A running TUI
    holds a lock on `~/.codex/thread-writer-locks/<id>.lock` (removed when
    it exits, left unheld by a crash); the process table (`/proc`, else
    `lsof`) says which process holds it, and where that process is.
  - **The shared daemon:** a plain `codex` attaches to a background
    `codex app-server ... --managed-daemon` that every such TUI shares
    (`app-server-daemon`), and that process runs the turns. It holds their
    thread locks, keeps an idle thread's for a while after the TUI leaves,
    and runs commands in the environment it was started with
    (`ITERM_SESSION_ID` names whatever tab that was), in no session's
    directory. `/quit` there only disconnects: checked mid-turn, the turn
    ran to its end. A TUI with `--no-daemon` (or, before yo passed it, any
    `-c` override) runs its own threads, so **yo passes `--no-daemon`** at
    launch and resume, unless the configured command has it or `--remote`.
    That keeps the model of one TUI process per session, its pid the
    session's. A session found in a daemon anyway (started by hand, then
    adopted) is marked shared (`LiveSession::shared`: its lock's holder has
    no terminal and runs `app-server`). yo never signals that process or
    types into it, takes its directory from the rollout, ignores the
    inherited `ITERM_SESSION_ID` and `YO_SESSION_KEY` inside it (and takes
    the daemon thread as its own session even when the environment names
    another, like the Claude session the daemon was started from), lists it as
    `running (daemon)`, and on `down` says the session is left running
    (`codex agents` stops its turn). `down NAME --yes` and `--children`
    leave it alone. Interrupting it over the daemon's protocol
    (`turn/interrupt`) isn't worth building for sessions yo didn't start.
  - **Ending a TUI mid-turn** (0.172.0, `--no-daemon` or `-c`): `/quit`
    ends the turn and the command it's running. HUP, TERM and KILL end the
    turn, but a shell command it was running is in its own process group,
    survives, and finishes, in a worktree `down` may have removed by then.
  - **Hooks:** Codex has them (`SessionStart`, `SessionEnd` and a dozen
    more, in `hooks.json` or `config.toml`), but each must be approved
    before it runs. An approval is kept in `config.toml` as
    `hooks.state."<file>:<event>:<group>:<index>".trusted_hash` (the event
    in snake case, `session_end`, `permission_request`), keyed by the hook's
    place in its file. The hash isn't one yo can reproduce,
    so yo never writes an approval. A hook given with `-c` still needs one.
    `--dangerously-bypass-hook-trust` runs hooks without approval, but it
    does that for every hook in the session, a repo's own included, so yo
    doesn't use it. Until a new hook is approved, Codex opens on a blocking
    review screen, whoever started it.
    `SessionEnd` fires on `/quit` and ctrl-d (`reason: "other"`), and not
    when the terminal closes or on SIGTERM, so any `SessionEnd` is a
    deliberate end. The rollouts and thread locks don't show the
    difference. An end gives a record with no id yet its id only when
    `reported_id` finds that same session for it: another Codex session
    started inside a yo session (a `codex exec`) inherits its
    `YO_SESSION_KEY`, and its end would otherwise take the record (#101). It fires only in a TUI that runs its own threads, not
    through the shared daemon (below).
    So yo's hooks are opt-in: `yo setup` asks at a terminal (or takes
    `--hooks`), adds a `SessionEnd` hook and (from phase 3, step 3) a
    `PermissionRequest` one, both running `yo _session-hook codex`, to
    `~/.codex/hooks.json` (yo's entries keep their places, so their
    approvals hold), then offers to open `codex` to approve them. With a
    hook in but not approved, a launch warns that the tab will stop at the
    review. The hooks run for every Codex session, yo's or not, so the end
    matches a record by id, or the record `YO_SESSION_KEY` names (where it
    also records the id, for a session quit before yo learned it), and
    events are logged only for a session in the ledger (see "Session
    status", step 3). There's no `SessionStart` hook, which would match
    records by directory.
  - **Names:** no `--name`; `/rename` only. **The codename** goes in as
    `-c developer_instructions=...`, leaving the first message as it is.
  - **The status line:** Codex doesn't run Claude's `statusline.sh`, but
    has its own, `tui.status_line`, a list of item ids (33 in 0.172.0).
    yo passes `-c tui.status_line=[...]` at launch and resume with the
    items closest to Claude's line: `model-with-reasoning`, `current-dir`,
    `git-branch`, `context-used` and `five-hour-limit`. (`estimated-thread-cost`
    shows nothing on a ChatGPT login, so the five-hour limit stands in
    for cost.) A `-c` beats `config.toml`, so yo leaves its line out when
    the file sets `tui.status_line` or the configured command mentions it
    (`prepare` decides, and hands the flag on in `Prepared::args`). A
    profile's (`-p`) isn't looked for. yo's name isn't in it: Codex names a
    thread only with `/rename` (no flag or config at launch), and its
    `thread-name` item shows Codex's own generated title until then.
  - **Resume:** `codex resume [ID] [PROMPT]`, so a stopped session is
    resumed with the message, like Claude.
  - **Inside a session:** `CODEX_THREAD_ID` (and `CODEX_SESSION_ID`) are set
    for the commands it runs (`own_session`).
  - **Trust:** Codex asks once per git repo (a plain directory isn't
    asked about), and keeps the answer in `~/.codex/config.toml` as
    `[projects."<main clone>"]` with `trust_level`. Accepting in a worktree
    writes the main clone's entry, and every worktree of that clone, and
    every directory under it, inherits it. So the prompt comes once per
    repo, not per worktree. Only that file counts: a `-c projects...`
    override, `-s`/`-a` and `--dangerously-bypass-approvals-and-sandbox`
    all still prompt. The prompt in a tab nobody's looking at is the
    problem, so before launch yo reads the file (`codex/config.rs`, a
    narrow line reader, not a TOML parser). For a worktree of a repo yo
    trusts, it asks at a terminal (`Action::Ask`), and on a yes appends
    the clone's entry. It appends only, never rewrites, and skips a file
    it can't follow or that has an entry for the clone already. Otherwise,
    or with no terminal, it warns that Codex will ask in the tab. The
    entry is never removed: it's the clone's, and outlives a worktree.
    `yo sessions` shows a Codex record with no id 30s after launch as
    `waiting?`: Codex writes its rollout with the first message, so
    something (trust, the hook review, a login) is holding it.
  - **Skills:** Codex reads a person's own from `$CODEX_HOME/skills/<name>/SKILL.md`
    (the same frontmatter as Claude's) and runs them as `$name`. `bundle`
    installs yo's three there (`codex/skills/` in the repo), only when
    Codex's home exists. They're Claude's rewritten: Codex's sandbox blocks
    `osascript` and writes outside the workspace, so each asks to run its
    `yo` command outside the sandbox (#49). `yo-title` and `yo-adopt`
    suggest a `prefix_rule`, so one approval lasts (Codex keeps it in
    `~/.codex/rules`); `yo-down` doesn't, since it removes a worktree. yo
    doesn't write those rules itself: an approval is the person's.
  - **Not available:** personas, a settings layer, shared memory, Remote
    Control.
  - **`--from`:** a Codex session has no `SendMessage`, so it's told to run
    `yo SESSION 'report'`, which types the report into that session
    (`report_back`, which Claude overrides with `SendMessage`).
- **The Antigravity harness** (#216, `harness/agy.rs`) is the third, Google's
  `agy` (checked against 1.5.30), and covers launch and resume only. What
  it turned out to offer, and what yo uses:
  - **Ids** are reported, as Codex's. `agy conversations list` lists every
    conversation wherever it ran, with no directory, and the store under
    `~/.gemini/antigravity-cli/` is SQLite (which records each one's
    workspace), so yo reads neither. Instead, a running TUI holds
    `presence/<id>.lock`, made when the conversation starts: at once with a
    first prompt (`-i`), before its trust prompt. `reported_id` takes the
    lock an `agy` process in the session's directory holds, not taken,
    whose command line tells it the launch's codename: the first prompt
    carries it, and `ps` gives the whole line. Two started at once in two
    worktrees are told apart by their directories, and two in one checkout
    (`--here`) by their codenames, so a record whose session quit early
    never takes a later one's id. A launch whose first prompt is a slash
    command tells none, so for it a process telling no codename counts if
    its lock was made within a minute of the launch. A conversation resumed
    there (`--conversation`) tells none and has an older lock. It's found
    only while the session runs: one quit before yo looked stays `waiting?`.
  - **Live sessions** are those locks, held by a process named
    `antigravity` (or `agy`, as Linux names one run through the link), with
    its directory; `/quit` leaves the file, unheld. No status: agy has none
    yo can read without its hooks. `session_cwd` is a running session's
    directory, and nothing for one that isn't.
  - **The codename** goes at the end of the first message, as Claude's, since
    agy has no system prompt flag; a slash command goes untold. A session
    always gets a first message, as Codex's does: plain `agy` starts no
    conversation until something is typed.
  - **Resume** is `agy --conversation ID [-i MESSAGE]`: checked to take a
    prompt.
  - **Trust:** agy asks per folder, by exact path, so a worktree never
    inherits its repo's. For a worktree of a repo yo trusts, `prepare`
    passes `--settings '{"trustedWorkspaces":[dir]}'`, which agy applies to
    that session and never saves; when the configured command has its own
    `--settings`, or yo doesn't trust the repo, it warns that agy will ask.
  - **Follow-ups**, not built: the ledger hooks (`Stop`, `SessionStart`),
    yo's MCP server in agy, `quit_keys` for `down`, a relay
    (`--input-format stream-json` or ACP), a settings layer and personas
    (`--settings`, `--agent`), and whether agy's tab title clashes with
    `yo title`.
- **Flags that don't apply** to a session's harness (`--agent` on Codex, say)
  are an error that names the harness, not silently ignored.
- **Status** comes from whatever the harness offers, with its live sessions:
  `live` fills `LiveSession::status` (`Working`, `Idle`, `Waiting(why)`,
  `Other`) and `status_since`. Claude's is its session file's `status`
  (`busy`, `idle`, `waiting`), `waitingFor` (`permission prompt`, `input
  needed`, `dialog open`, ...) and `statusUpdatedAt`, which `claude agents
  --json` passes through for interactive sessions (2.1.332), so yo reads the
  files it already reads rather than running it. The format is undocumented:
  anything missing or new reads as not saying, which leaves a running
  session plain `running`, which the status model treats as normal. Codex's
  is the end of its rollout (`Working`, `Idle`), from phase 3, step 3; it
  has no `Waiting`, which comes from its hook (see "Session status").

## Runners

A runner is how a session runs. A session is a record in yo; its runner and
harness are fields on it.

As built in phase 1, the trait has `kind`, for ledger records; `launch`,
which also returns the tab it opened, for the record; `focus` (by terminal,
else by recorded tab); `close_own_tab`; `tabs`, what the runner shows, for
`tab_of`; and `ends_sessions`, false for the dry runner (`YO_DRY_LAUNCH`), which
says what it would do and does none of it. Since #149 it also has the pane
yo runs in's titles (`retitle_own`, `own_title`, `hold_title`,
`resync_titles`) and `mark_own`, each doing nothing by default, for a
runner with no titles or panes. Since #148 there's one runner per
`RunnerKind` (`Runners`), and a session is reached through the one its
record names (see [Runners: beyond iTerm](#runners-beyond-iterm)); what they
show is kept per kind (`Shown`), so a recorded tab is looked for only in its
own runner's. `locate`, `deliver` and `retitle`
below are the shape for later. A launch carries the harness's command already
built (`Argv`), so a plan shows the exact command line.

**A resume reuses its pane** (#56). A launch that resumes, with no window
asked for, says so (`LaunchSpec::reuse`), and the iTerm runner then types the
command into the pane the session ran in instead of opening a tab
(`Launched::Reused`). The pane is found by a variable the runner sets on it at
launch (`user.yoSession`, the ledger key; `adopt` sets it too), not by the
record's `tab`: a split tab's two panes share a tab id, and the id can be
another tab's after iTerm restarts. It's reused only when the process table
says its login shell is in the foreground, or yo itself run from that shell;
then a detached `yo _type-in-pane` types once yo has exited, and types
nothing (with no new tab) if the shell doesn't come back in time. Anything
else gets a new tab.

**A launch is typed, clear of keys already pressed** (#230). Both runners
type the command into the new tab's shell, and a key pressed while that shell
started used to land in front of it (`hcd ...`). So the line starts with
ctrl-u, twice (the first is spent if ctrl-v came before it), and goes in one
write with its Enter (`runner::shell_input`): what was pressed is cleared,
and nothing lands inside. Keys pressed afterwards wait for the session.
Having the terminal run the command instead (iTerm's `command`, tmux's
`COMMAND`) was tried and not used: stopped with ctrl-z, the session is lost,
since the shell left behind has no job to `fg`; in zsh an interrupt closes
the tab; and iTerm expands `\(...)` in it.

```rust
pub trait Runner {
    fn kind(&self) -> RunnerKind;                                  // iterm | tmux | ... (a background session isn't a runner)
    fn launch(&self, h: &dyn Harness, spec: &LaunchSpec) -> Result<Launched>;
    fn locate(&self, live: &LiveSession) -> Option<Location>;      // where it is, if this runner can tell
    fn deliver(&self, at: &Location, message: &str) -> Result<Delivered>;
    fn focus(&self, at: &Location) -> Result<()>;
    fn close(&self, at: &Location) -> Result<()>;
    fn retitle(&self, at: &Location, title: &str) -> Result<()>;
}

pub struct LaunchSpec {
    pub session: SessionSpec,
    pub title: String,
    pub window: WindowChoice,        // tab | window | config
    pub group: String,
}
```

- **Liveness isn't a runner's business.** Each harness says what's running;
  a runner only answers where a live session is and how to reach it.
- **iTerm:** today's runner. It runs the harness's TUI command in a tab
  (argv, turned into a single-quoted command line as today), with today's
  AppleScript kept as `.applescript` files embedded with `include_str!` and
  run through `CommandRunner`, so tests see them. A session is located by its
  tty, or else by the tab recorded when it was opened: AppleScript lists
  only the member of a Claude Code workgroup tab that's showing, so a chat
  behind CLI has no listed tty. Works for any harness with a TUI.
- **yo's workgroup, not iTerm's Claude one** (#58). iTerm2 attaches its
  Claude Code workgroup (where the shell is the "CLI" peer) by a profile
  trigger on the job `claude`, so a Codex tab got no shell. yo does the
  same itself: `yo setup` adds a `yo` workgroup (the session and a CLI
  peer), and yo's profile swaps the workgroup triggers it copies from
  Default for ones entering `yo` on each harness's program. `auto` uses it
  when it has a peer, and splits a pane otherwise.
- **The shell shows the title by its name** (#61). The tab title is the
  showing member's `user.yoTitle`, and iTerm2 3.7.9 creates a workgroup's
  peers with no user variables and lists only the showing member to
  AppleScript, so yo can't set it there. The peer gets a profile of its own
  (`yo-shell.json`) named `\(parentSession.user.yoTitle)`: with an empty tab
  title iTerm falls back to that name. `yo setup` gives it to a `yo`
  workgroup that has none.
- **The triggers name the programs, not the configured commands** (#65).
  iTerm2 3.7.9 matches a job name against the `argv[0]` basename of every
  process from the deepest foreground job up to the login shell, so a
  wrapper that ends up running `claude` or `codex` matches too. For `agy`,
  the trigger names `antigravity`, the program it links to (#216). A renamed
  binary, or a harness in a container or over ssh, doesn't, and `layout:
  split` is the way out. Adding the command's first word to the triggers
  wouldn't help a wrapper script (it runs as `sh`), and could name `env` or
  `npx`.
- **Closing a tab doesn't always end its session.** A workgroup tab closed
  while it shows CLI leaves the chat running, with no tab (#35; the details
  are in the iTerm runner's docs). So `down` ends its session itself
  (`end.rs`): a hangup to the shell above it, then to the session, then
  SIGTERM, each sent only while the harness still lists that session on
  that pid. From inside the session, a detached `yo _end-session` does it
  after iTerm's undo window.
- **Tearing down another session** (`down NAME`, #68) works from its record:
  it ends the session first, from outside, then closes its recorded tab by
  the tab alone, which takes every member of a workgroup tab. A tab id is a
  window's id and a small number, so after iTerm restarts an old record's
  id can name another tab: yo closes it only when something in it shows the
  session's title (`user.yoTitle`) or terminal, or the session runs with its
  terminal shown nowhere and the tab has a pane that could be its hidden
  peer (no yo title, as a workgroup's CLI has none, or its own). Whether a
  session is still working comes from its harness (Claude's session files
  say `idle` or `busy`; Codex's rollout says working or idle, from phase 3,
  step 3, and one yo can't make out says nothing). A Codex session is quit
  first the way a person would (#75), idle or working, and so is one whose
  harness can't say: the harness gives the keys
  (`Harness::quit_keys`: Codex's empty its input box with ctrl-k and
  ctrl-u, never ctrl-c, then type `/quit`), and the runner types them into
  its terminal without bringing the tab forward (`Runner::type_line`), but
  only where its confirmed tab shows that terminal. Then yo waits for it
  to exit. Signals kill Codex without restoring the terminal; `/quit`
  restores it. The quit is planned first, so if it can't be reached or
  doesn't exit, nothing has been torn down: for one that can't say, `--yes`
  refuses, saying why, and asked, yo ends it as before; one known to be idle
  is ended instead, and one known to be working is refused with `--yes`, as
  a Claude one is. A session in Codex's shared daemon is
  neither quit nor ended (see "Harnesses"). A worktree is
  held by any session running in it, even one whose id the record doesn't
  have (as sweep keeps it). A worktree yo's own session runs in is
  refused, whoever else runs there, so yo never removes the checkout
  from under itself (#71). A record
  with no id yet from a harness that reports its own later (Codex, before
  its first message) may be working too. Records keep `--from`, so a
  session can find the ones it started (`down --children`), however it was
  named (`session::started_from`).
- **Background** (phase 5): not a runner. Sessions nobody is watching are
  run by the harness's own background mode (Claude's `claude --bg`, a Codex
  app-server yo starts) and taken over live in its TUI, in a tab of one of
  the runners above. See [the background runner](#the-background-runner)
  for why it isn't one, and [background sessions](#background-sessions) for
  why ACP was set aside for it.
- **Moving between runners** is the harness's `resume_command` in a tab for
  a stopped session. A background session is taken over live (`claude
  attach`, `codex --remote ... resume`), and keeps running in the background
  when that tab closes.
- **Remote workers** (phase 7) are another machine's daemon, reached through a
  hub. The trait makes no assumption of a tab, a tty or a local process.
- **Other terminals** (tmux first) and yo on Linux: researched in #145, in
  [runners: beyond iTerm](#runners-beyond-iterm). The runner seam (#148,
  #149), the tmux runner (#150, PRs #160 and #163) and Linux portability
  (#151) are built, and so are Linux releases (#152).

## Runners: beyond iTerm

Research for #145 (2026-11-30): what it takes to run sessions somewhere
other than iTerm2, tmux first, and to run yo on Linux. The runner seam is
built (#148, #149), and the tmux runner on macOS (#150, `runner/tmux.rs`);
the build issues proposed on #145 are where the rest would be, and
[ordering](#ordering) says in what order. Where tmux was built differently
from the research below, the research says so.

### Where iTerm and macOS show today

The workspace already builds and passes its tests on Linux: CI runs on
`ubuntu-latest`, and no dependency is macOS-only. Where yo behaves
differently by system, it asks `Sys::os` (#151), which a test's fake answers
as macOS unless told otherwise, so both systems' behaviour is tested on
either: the default runner (`Ctx::launch_runner`: iTerm on macOS, tmux
elsewhere, #150), the notification, and `yo setup`'s iTerm steps. What was
left is behaviour, in three kinds.

**Runner-specific, but outside the runner.** A second runner needs these
behind the trait first:

- **One runner acts on everything.** Done in #148: `Runners` holds one
  runner per kind, and each plan action names the one it goes through: a
  record's own (`Record::runner`, absent meaning iTerm) to reach, resume,
  quit or close it, and `Ctx::launch_runner` (the `runner` setting, else
  as [choosing a runner](#choosing-a-runner) says; #150) for a new
  session, whose record is written with that same kind.
  `YO_DRY_LAUNCH` gives a `DryLaunch` for each kind.
- **Tab ids:** done in #148: `RunnerKind::valid_tab` hands the check to
  each kind (iTerm's `<window id>/<tab id>` is in `iterm.rs`), and
  `Record::tab` checks a tab against its own record's runner.
- **"Which pane am I in":** done in #148: `RunnerKind::own_pane` reads each
  runner's own variable (iTerm's `ITERM_SESSION_ID`), and `Ctx::own_pane`
  says which runner's pane yo is in and its id, for `down`, `teardown`,
  `title` and `adopt`.
- **Commands calling iTerm directly:** done in #149: `yo adopt`, `yo title`
  and the hidden `_type-in-pane` go through the pane's runner (`Runner`'s
  title methods and `mark_own`; `RunnerKind::type_when_free`, which needs
  no settings, so the detached helper reads no config). Titles stay real under
  `YO_DRY_LAUNCH`, as they were: it only ever kept yo from opening tabs.
  `_type-in-pane` and `_end-session` take `--runner`, the default kind when
  it's left out.
- **The workgroup's hidden peer:** done in #149: `RunnerKind::tab_of` and
  `RunnerKind::seen` say whether a session's tab is held, gone or unknown,
  and whether it's in view in that tab, hidden there, or not shown to be
  its own. `down`'s `confirm_tab` and quit check ask `seen`; iTerm's answer
  holds the workgroup reasoning (an untitled pane may be the CLI peer; a
  terminal shown nowhere may be hidden in its tab, and with no tab recorded,
  yo can't say). `Focused::TabOnly` stays: a runner that can't hide a
  session never returns it. Background typing goes only by terminal, for
  any runner.
- **Timing sized to iTerm's undo window:** done in #149:
  `RunnerKind::undo_window`. `end::after_close` and `await_tabless` wait
  that, plus a margin, for the runner concerned; `Action::EndSession`'s
  `after_close` names the runner whose tab closes.
- **`yo setup`'s workgroup and profile steps:** done in #149: `Step::Runner`
  holds a runner's own steps (`runner::SetupStep`), which say how they're
  listed and apply themselves. `--no-iterm` keeps its name, and turns off
  every runner's setup (`SetupOpts::runners`): today only iTerm has any.
- **iTerm's settings in the shared `Defaults`:** done in #149: `layout`,
  `winWidth`/`winHeight` (pixels) and `itermProfile` are read into
  `iterm::Settings`, under `Defaults::runners`; the keys and variables are
  as they were. `windowMode` and `windowGroup` stay shared, since tmux has
  both. `Launched::Opened` carries what the runner says it opened, not
  `split`.
- **Messages** name the runner (`RunnerKind::name`, `hidden_view`,
  `tabless_why`), or every kind (`runner::names`) when yo isn't in one.
  Outside `runner.rs` and `runner/iterm.rs`, only the config's
  `itermProfile` key and the `--no-iterm` flag name iTerm.
- `harness::programs()`, the job names for iTerm's triggers, is fine where
  it is: only the iTerm runner reads it.

**OS-specific.** These broke on Linux whatever the runner; all but
releases are done in #151, and releases in #152 (see [Linux beyond the
runner](#linux-beyond-the-runner) for how):

- `terminal_rows` ran `stty -f /dev/tty size`, which is BSD; GNU `stty`
  wants `-F`. On Linux it failed quietly and `yo sessions --watch` frames
  weren't sized.
- The needs-you notification was `osascript`'s `display notification`, and
  nothing elsewhere.
- Codex's liveness and working directory came from `lsof`, which Linux
  often doesn't have installed, and without it Codex sessions were never
  live, silently.
- `ps -o comm=,command=,tty=,ppid=` and `ps -t` work with procps (terminals
  come back as `pts/3`, and `tty_of` adds `/dev/`), but not with busybox.
  Linux names a process after the file it runs, cut at 15 characters. A
  Claude background session runs from Claude's versioned binary
  (`~/.local/share/claude/versions/2.1.335`), so it showed as `2.1.335`
  and was never live; macOS gives the whole path, which says `claude`.
- Releases were `aarch64-apple-darwin` and `x86_64-apple-darwin` only:
  `cargo xtask dist` refused to run off macOS, the release job ran on
  `macos-latest`, and the tap carried darwin checksums only.

**Cosmetic:** comments that say iTerm, and "iTerm2 tab" in the skills yo
installs. They get runner-neutral words when a second runner lands. Done
with tmux (#150): the skills say "tab (an iTerm2 tab, or a tmux window)",
and comments name iTerm only as an example.

### tmux, method by method

Checked by hand with tmux 3.8 on macOS, against Claude Code 2.1.333 and
Codex 0.172.0, on a private server (`tmux -L`), first with no client
attached and then with one.

**What things become:**

- **A tab is a tmux window** (`@3`), and **a session's pane a pane**
  (`%12`). Both ids are unique on their server and last as long as it does;
  they start again after the server restarts, as iTerm's tab ids can name
  another tab after iTerm restarts, so the same confirm-before-closing rule
  applies (by `@yo-title` or terminal).
- **yo's shared window is a tmux session** named after the group (`yo`),
  and `--new-window` is a tmux session of its own.
- **The shell beside a session is a split pane** (`split-window`), and it's
  listed like any other. tmux has no hidden members: every pane's terminal
  is listed whatever its window shows, so a session whose terminal is shown
  nowhere is gone, never hidden. None of the workgroup reasoning applies.
- **iTerm's `user.yoSession` and `user.yoTitle` become pane user options**,
  `@yo-session` and `@yo-title` (`set-option -p`), read back with
  `list-panes -F '#{@yo-session}'`. Checked.

**The methods:**

- **`launch`:** `new-window -d -t yo: -n TITLE -c DIR -P -F '#{window_id}
  #{pane_id} #{pane_tty}' COMMAND` (or `new-session -d -s yo` when there's
  no `yo` session yet). *As built (#150):* without `-d`, and the caller's
  client (or the one used last) switched to it, as an iTerm tab comes
  forward when it opens; `-t =yo:`, an exact match, not a prefix; the title
  as a window option, `@yo-title`, rather than a pane's, so both panes
  carry it. `new-session` runs under `env -i` with only a login's variables
  (`HOME`, `PATH`, `SSH_AUTH_SOCK`, `LANG`, `LC_*`, `XDG_*`, yo's `YO_*`,
  each harness's config variable from `Harness::config_vars`, ...): every window inherits the server's environment, and a server
  started from inside a Claude session would hand its `CLAUDE_CODE_*`
  variables (its messaging socket and token, `CLAUDE_CODE_CHILD_SESSION`)
  to every session after it. Seen in the hand check: a server started from
  a sandbox kept its `HOME` for every later window. It prints the window, pane and terminal at once, so
  nothing is looked up afterwards. A command given this way runs with no
  shell (the pane's pid is the harness's) and its pane closes when it
  exits. For a shell left behind, and for reuse, start the default shell
  and type the command into it, as the iTerm runner does: then
  `pane_current_command` shows the foreground job (`zsh`, then `sleep`,
  checked), which is the "is its shell in front" test for reuse. Claude
  shows there as its version (`2.1.333`), so harnesses are still found
  through the process table, not by that name.
- **`tabs`:** `list-panes -a -F` with `#{pane_tty}`, `#{window_id}`,
  `#{pane_id}`, `#{@yo-title}` and `#{@yo-session}`. The panes' terminals
  matched the harnesses' own (`ps -o tty`) exactly.
- **`type_line`:** the harness's clear keys as key names (`send-keys -t %N
  C-u`), then `send-keys -t %N -l -- TEXT`, a pause, and `send-keys -t %N
  Enter`. Typed into Claude and Codex with no client attached, and both
  answered; nothing a client shows changes. One trap: tmux reads its
  arguments as a list of commands, so an argument ending in `;` ends the
  command and loses the `;` (checked: `… x ;` arrived as `… x `). A
  trailing `;` is sent as `\;`; a leading `-` is safe after `--`. Pasting
  instead (`load-buffer -` and `paste-buffer -p`) avoids the parsing, but
  a TUI treats a paste differently from typing (Claude folds long pastes),
  so typing it is.
- **`focus`:** `select-window` and `select-pane` change what the tmux
  session shows, and a client then has to be switched to it:
  `switch-client -c CLIENT -t %N`. Checked with one client. With none,
  `switch-client` fails (`no current client`), but `select-window` still
  works, so whoever attaches next sees the session. So focus switches the
  caller's own client when yo runs inside tmux, else the most recently
  active one (`list-clients -F '#{client_activity} #{client_name}'`), and
  with none attached says so, with the `tmux attach -t yo` to run.
  Bringing the terminal app itself forward isn't tmux's to do.
- **`close_tab`:** `kill-window -t @W`. Claude and Codex both exited on it
  (a hangup), so unlike an iTerm workgroup tab, closing one never leaves its
  session running with no tab. `down` ending the session first, and quitting
  Codex with `/quit`, stay as they are.
- **`own_tab` and `close_own_tab`:** `$TMUX_PANE` (checked) names the pane,
  and `$TMUX` holds the server's socket path, pid and session, so a yo
  inside tmux knows which server to talk to.
- **Titles:** the window name is the tab's title. A window named when it's
  made (`-n`) has `automatic-rename` off, and `allow-rename` is off by
  default, so the titles the harnesses set (Claude `✳ spike-c1`, Codex
  `Reply PONG | x1`, both landing in `pane_title`) don't replace it, with
  no title-locking profile. `yo title` is `rename-window` and `@yo-title`.
- **Detached sessions** work fully, except focus, as above.
- **A yo started outside tmux** talks to a server by its socket: the
  default one unless a `tmux.socket` setting names another. *As built:*
  `tmuxSocket` in `defaults` (`YO_TMUX_SOCKET`), a name for `-L` or a path
  for `-S`, beside `itermProfile`; inside tmux, `$TMUX`'s server wins, so
  yo's own pane is on the server it talks to. With no server
  running, `launch` starts one (`new-session -d`), and its sessions run
  detached until someone attaches.

Seen once and not again: a Codex window closed when the throwaway client
attached and resized it. Resizing again (to 200x50 and 60x20) and another
turn didn't repeat it. Worth watching for when tmux is built. *In #150's
hand check* (tmux 3.8, Claude Code 2.1.333, Codex 0.172.0): a client
attaching and resizing the Codex window to 200x50 and 60x20 didn't close it
either.

**What the trait needs for tmux** is small, and a runner with no
terminal (ACP's, if one is built) would need the same:

- `RunnerKind::Tmux`, and the runner chosen per record (below).
- Tab ids checked by the runner that gave them, not by `valid_tab`'s shape.
- The caller's own pane from the runner (`TMUX_PANE`), not from `Ctx`.
- A way for `focus` to say "no client to show it in".
- The runner saying itself whether a session's pane is shown, hidden or
  gone, so the workgroup inferences move into the iTerm runner.
- `yo title`, `yo adopt` and the reuse typing as trait methods, and
  `yo setup`'s steps per runner (tmux has none).
- Each runner's settings in a section of their own (`iterm.layout`,
  `tmux.socket`, ...), and `Launched` without iTerm's `split`. *As built:*
  the keys stayed flat in `defaults` (`itermProfile`, `tmuxSocket`), read
  into each runner's `Settings`.
- *As built:* `Focused::NoClient`, for a session brought forward where
  nothing shows it, with the `tmux attach` that would.

### Other terminals

From their docs, not tried:

| terminal | launch, list, type, focus, close, title | per-pane variable | the pane's terminal | setup | where |
| --- | --- | --- | --- | --- | --- |
| WezTerm | `wezterm cli spawn`, `list --format json`, `send-text --no-paste`, `activate-pane`, `kill-pane`, `set-tab-title` ([cli](https://wezterm.org/cli/cli/index.html)) | only from Lua, not the CLI ([user vars](https://wezterm.org/recipes/passing-data.html)) | not in the documented `list` fields ([list](https://wezterm.org/cli/cli/list.html)); `get_tty_name` exists in Lua | none; `WEZTERM_PANE` | Linux, macOS |
| Kitty | `kitten @ launch --type=tab`, `ls`, `send-text`, `focus-window`, `close-window`, `set-tab-title` ([remote control](https://sw.kovidgoyal.net/kitty/remote-control/)) | `--var`, matched by `var:` | none listed; from the pid through `ps` | `allow_remote_control` (off by default), and `listen_on` to reach it from outside ([conf](https://sw.kovidgoyal.net/kitty/conf/)); `KITTY_WINDOW_ID` | Linux, macOS |
| Ghostty | macOS: AppleScript (`new tab`, `input text`, `focus`, `close`) ([AppleScript](https://ghostty.org/docs/features/applescript)), a preview in 1.3; 1.4 adds the terminal's tty and a `name override` ([1.4.0](https://ghostty.org/docs/install/release-notes/1-4-0)). Linux: only `+new-window` and `+new-tab` | none | macOS 1.4: yes | macOS Automation permission | macOS (Linux can only launch) |
| Zellij | `zellij action new-tab`, `list-panes --json`, `write-chars`, `focus-pane-id`, `close-pane`, `rename-tab-by-id` ([actions](https://zellij.dev/documentation/cli-actions.html)), mostly from 0.44 | none | none listed | none; `ZELLIJ_PANE_ID` | Linux, macOS |
| Alacritty | `alacritty msg create-window` only ([msg](https://alacritty.org/cmd-alacritty-msg.html)) | | | | not a runner |

Worth a runner, after tmux: **WezTerm** first (everything from its CLI, no
setup, both systems; to confirm on a real install whether `list` gives the
tty, whether `activate-pane` raises the window, and whether a set title
holds), then **Kitty** (full coverage and real per-pane variables, but the
user has to turn remote control on, with its security trade-off). Ghostty
waits until its scripting covers Linux and leaves preview; Zellij is a
multiplexer like tmux and adds little beside it. Each is wanted only if
someone uses it without tmux, so none is proposed yet.

### Choosing a runner

- **A `runner` setting** (`iterm` or `tmux`), set where `harness` is (the
  defaults, a repo, a profile), and `--runner` to override it. With none
  set: `tmux` when yo runs inside tmux (`$TMUX`), `iterm` on macOS
  otherwise (today's behaviour, from any terminal), `tmux` elsewhere.
- **The record's runner decides what reaches it.** Records already carry
  `runner` (absent means iTerm); a launch writes the runner that made it,
  and resume, focus, send and down go through that one, not the default.
  A tmux session is reached through tmux from an iTerm tab, and the other
  way round. *As built:* a live session `yo NAME` finds by its own name
  (step 3, before the ledger) goes through the record holding its id, else
  the runner that lists its terminal (`reach::where_live`), else iTerm.
  `--runner` is for new sessions only: a resume reopens a session where it
  ran.
- **`yo sessions`:** a `RUNNER` column in `-o wide`, beside `HARNESS`,
  and in the TUI's detail pane (`-o json` has the field already). The
  default view doesn't change.

### Linux beyond the runner

Done in #151 (releases in #152), and checked by hand on Ubuntu (arm64, in an OrbStack
machine) under tmux 3.6, with Claude Code 2.1.335 and Codex 0.173.0 (npm's):

- **Finding sessions:** Claude's session files give pids as now, and their
  terminals come from `ps` (`/dev/pts/N`). Which process holds a file, and
  a process's directory, are the process table's (`ProcessTable::holders`
  and `cwd`): `/proc/*/fd` and `/proc/PID/cwd` where there's a `/proc`,
  else `lsof`. A harness's process is known by its command name or, failing
  that, by the program its command line starts with (`harness::runs`), for
  Claude's background sessions above. As installed: Claude's native
  installer and npm's package both run a binary named `claude`, and npm's
  `codex` runs a native binary named `codex`, so `node` never shows.
- **Notifications:** `notify-send --app-name=yo -- TITLE TEXT` off macOS,
  with a deadline (5s), since with no notification service to answer it can
  wait, and the hook mustn't; where it isn't installed, nothing. TEXT has
  `&`, `<` and `>` escaped (#191): the notification spec lets a server
  render the body as markup, and a title from an issue or PR could plant a
  link or image. TITLE is plain text in the spec, so it isn't escaped.
- **`terminal_rows`:** `stty size` with `/dev/tty` as its input, which BSD
  and GNU `stty` agree on, run by `sh`. Not the `TIOCGWINSZ` ioctl:
  `unsafe` is forbidden and `yo-core` has no crate that wraps it.
- **`yo setup`** has no iTerm steps off macOS, as if `--no-iterm` were given.
- **Codex's app-server** puts its socket in `/tmp/codex-daemon-UID/` on
  Linux too (not `$XDG_RUNTIME_DIR`), `0600` in a `0700` directory, so the
  socket check passes as on macOS.
- **Releases:** Linux targets (`x86_64` and `aarch64`, `-unknown-linux-musl`
  for one static binary), each built by `cargo xtask dist` on a Linux
  runner of its arch (no cross linker), the macOS pair on macOS; a last job
  runs `cargo xtask release` over all four tarballs and a `SHA256SUMS`. The
  tap's formula has `on_linux` blocks (with `depends_on "tmux"`, yo's only
  Linux runner), which Homebrew on Linux installs the same way, and its
  `update-formula` sets each checksum by its tarball's name. Homebrew was
  chosen over the other ways to ship on Linux (an install script, crates.io,
  .deb/.rpm or an apt repo, AUR, Nix) in #152; the tarballs' names (`linux`,
  `amd64`/`arm64`) also let mise or ubi install them from the release.
- **CI** already runs on Linux. The tmux runner is tested as the iTerm one
  is, through `Sys` with its commands checked, and tried by hand.

### Ordering

1. **The runner seam**, with no change in behaviour. Done: part 1 (#148):
   the runner chosen per record, ids checked by their runner, the own-pane
   variable. Part 2 (#149): title and
   adopt behind the trait, pane visibility answered by the runner, setup
   steps and settings per runner. It comes before both tmux and phase 5,
   which was to be an ACP runner then: that needed the same seam (records
   with different runners, a session with no tab) and strains the trait
   more (no terminal at all), so the seam was shaped with it in mind, by
   the design's `Location`, without building any of ACP. Phase 5 runs
   background sessions on each harness's own background mode instead (see
   [the background runner](#the-background-runner)), which needed only a
   session with no tab; ACP stays the way to run a harness with none.
2. **The tmux runner**, on macOS first, where it can be tried beside iTerm,
   with the `runner` setting, the `$TMUX` default and the `RUNNER` column.
   Done (#150): the runner, the `runner` and `tmuxSocket` settings,
   `--runner` and the `$TMUX` default (PR #160); the `RUNNER` column (in
   `-o wide`, and beside the harness in the TUI's detail pane) and
   runner-neutral words in the skills (PR #163). Follow-up done (#161,
   PR #185): a session recorded from a live one gets the runner showing
   its terminal.
3. **Linux portability:** `terminal_rows`, notifications, `/proc` for
   Codex, checked on a Linux machine with tmux. Done (#151).
4. **Linux releases** and Homebrew on Linux. Done (#152).

Phase 5 can start once the seam is in, beside the tmux runner. Other
terminals wait until someone asks for one.

## Background sessions

Research for phase 5 (#156, 2026-11-30), against Claude Code 2.1.333 and
Codex 0.172.0, with throwaway spikes run in a scratch directory (the
`ITERM_SESSION_ID`, `CLAUDE_CODE_SESSION_ID`, `CLAUDECODE` and
`YO_SESSION_KEY` variables unset). It answers the
[open questions](#open-questions) phase 5 depended on, and changes how
phase 5 builds background sessions: on what each harness ships, with ACP kept
for a harness that ships nothing of its own.

### What Claude Code ships: `claude --bg`

From [agent view](https://code.claude.com/docs/en/agent-view.md) (a
research preview) and `claude --help`, then tried:

- `claude --bg 'prompt'` starts a session under Claude's own supervisor and
  returns at once, printing a short id (`backgrounded · 8ae4e315 · NAME`).
  `claude attach ID` opens it in a terminal, and detaching never stops it.
  `claude logs`, `stop`, `respawn` and `rm` manage it, and `claude agents
  --json` lists it with `kind: "background"`, its `sessionId`, `state`
  (working, blocked, done, failed, stopped), `status` and `waitingFor`.
- **It's Claude's full interactive TUI**, run in a pty the supervisor hosts
  (`claude bg-pty-host` above `claude bg-spare`; the pty is a `ttys`
  device). So it writes the session file yo already reads
  (`~/.claude/sessions/PID.json`, with `kind: "bg"`, `jobId`, `status` and
  `messagingSocketPath`), runs the person's hooks (`SessionStart` and
  `UserPromptSubmit` were seen), takes `--name`, `--model` and
  `--permission-mode`, and opens an inbox. `live`, the status rows, yo's
  hooks and the relay see it as they see a session in a tab.
- **Attaching is the live session, not a copy**, so taking one over is
  `claude attach ID` in a tab.
- **It refuses an untrusted directory** ("Workspace not trusted. Run
  `claude` ... once and accept the trust prompt"). yo's worktrees are
  trusted already: the Claude harness seeds trust at launch.
- **Its permission prompts are answered by attaching.** Nothing else answers
  them, and a cross-session message never does.
- **Prompting it in your voice means attaching.** `SendMessage` reaches it,
  as a peer. (Step 2 found more on resuming: see
  [the background runner](#the-background-runner).) Resuming a stopped one with a prompt (`claude --resume ID --bg
  'text'`) started a new session with a new id rather than continuing the
  old one. The supervisor's sockets (`/tmp/cc-daemon-UID/...`) and state
  files (`~/.claude/daemon/roster.json`) aren't a stable interface, the docs
  say, so yo doesn't use them.
- An idle session nobody is attached to has its process stopped after about
  an hour unless it's pinned, and attaching starts it again (the docs).

### What Codex ships: the app-server

From [the app-server docs](https://learn.chatgpt.com/docs/app-server.md),
the schema `codex app-server generate-json-schema` writes, and the CLI's
help, then tried:

- `codex app-server --listen unix://PATH` serves Codex's own JSON-RPC
  protocol (threads, turns, items, approvals) on a Unix socket, as
  WebSocket frames after an HTTP upgrade. Over stdio, the default, it's
  JSON lines. A long `PATH` comes back as a symlink into
  `/tmp/codex-daemon-UID/`, since a socket path has a length limit.
- The TUI joins a server with `codex --remote unix://PATH`, and so do
  `codex exec --remote` and `codex queue --remote` (0.171.0). The shared
  daemon a plain `codex` attaches to (see [Harnesses](#harnesses)) is this
  same server, managed by Codex (`codex app-server daemon start|stop|...`).
  It's marked experimental, and many methods need `experimentalApi`.
- **Several clients share a live thread.** Tried with two clients on a
  throwaway server:
  - A `thread/start`s (with `cwd`, `approvalPolicy`, `sandbox` and
    `developerInstructions`) and `turn/start`s, and the reply comes as
    `item/*` notifications and `turn/completed`.
  - B `thread/resume`s the running thread by id and sees A's next turn
    live, and B's own `turn/start` shows in A's stream.
  - Before the thread's first turn there's no rollout yet, and
    `thread/resume` fails (`no rollout found for thread id`), as a Codex
    TUI writes its rollout only with the first message.
  - The thread stays loaded when A leaves (`thread/loaded/list`). The docs
    say it unloads 60s after its last subscriber goes.
- **Every client hears the thread's state:** `thread/status/changed` gives
  `active` with `activeFlags` (`waitingOnApproval`, `waitingOnUserInput`),
  `idle`, `systemError` or `notLoaded`.
- **Approvals are requests from the server to its clients**
  (`item/commandExecution/requestApproval`,
  `item/fileChange/requestApproval`, ...), and `serverRequest/resolved`
  tells every client when one is answered, by whichever client answered it.
- So a Codex session yo starts on a server of its own can be taken over
  live by a TUI on the same server (`codex --remote unix://PATH resume
  ID`). Step 3 tried that with the real TUI: see
  [the background runner](#the-background-runner).

### What ACP offers now

- **v1 is the stable protocol**, and gained `session/list`,
  `session/resume` and `session/close` in 2026. **v2 entered preview on
  2026-11-20** (`state_update`, history replay, several clients observing
  one session), and its notice says not to ship it by default yet
  ([updates](https://agentclientprotocol.com/updates)). The Rust crate
  `agent-client-protocol` is at 5.6.1, with v2 behind its
  `unstable_protocol_v2` feature.
- **The adapters** moved to the `agentclientprotocol` organisation.
  `claude-agent-acp` (0.113.0) runs on the Claude Agent SDK, from npm or
  as standalone binaries that bundle a `claude`. `codex-acp` (2.12.1, npm)
  is built on Codex's app-server. Both serve v1 and v2.
- **Neither shares its session with the harness's TUI.** Each adapter is
  one more client of the harness, between yo and it. Claude's TUI can take
  an adapter's session only once the adapter lets it go. Codex's can join
  the app-server underneath, which yo can talk to directly anyway.
- Not tried: neither adapter is installed (they need Node, or a binary
  download), and nothing below needs one.

### The relay, tried

A plain `claude -p` has `ListAgents` and `SendMessage`, and opens an inbox
([cross-session messaging](https://code.claude.com/docs/en/cross-session-messaging.md):
`--bare` doesn't). This ran from a scratch directory:

```sh
claude -p --model haiku --tools "SendMessage,ListAgents" --allowedTools SendMessage \
  --output-format stream-json --verbose --name yo-relay \
  'Use SendMessage to send this exact text, verbatim, to the session named NAME, then stop: TEXT'
```

The message arrived in the named session as a peer's message from
`yo-relay`. The stream has the `SendMessage` call with its `to` and
`message`, and the tool's result (`"success":true`), so yo can check both
as [the relay](#the-relay) says. It cost $0.0017. `ListAgents` from such a
run lists the named sessions on this machine. Whether a `claude-agent-acp`
session has the same tools wasn't checked: nothing needs it now.

### What it changes

Phase 5 was a daemon running each harness over ACP, with a relay session
inside it. Both harnesses now ship background sessions of their own, and
both share a live session with their own TUI, which ACP doesn't. So:

- **Background sessions use each harness's own:** `claude --bg` for Claude,
  and a Codex app-server yo starts for Codex. This replaces "background
  sessions over ACP" (in [decisions](#decisions)). The reasons given for ACP
  were that `claude --bg` is one harness only and its process isn't yo's to
  manage. Now each harness has its own, and Claude and Codex are two
  implementations of one capability, which proves the trait as ACP would
  have. Claude's supervisor manages its processes, and yo reaches them
  through Claude's own commands, as it reaches its tabs through iTerm's.
- **ACP stays** the way to run a harness that has no background mode of its
  own. It isn't built until one is wanted.
- **The relay needs no daemon:** one `claude -p` per message, as above.
- **Phase 5 needs no daemon to start, reach or stop a background session.**
  Claude's supervisor holds its sessions. Codex's server is started by yo,
  detached, as Codex starts its own, and each yo command connects to it for
  as long as it needs to. What still wants a long-running yo process is
  listed under [the daemon](#the-daemon).

### The background runner

A background session is a record with a background id (`background`:
Claude's job id, Codex's thread id), which takes it over and stops it. Its
harness says how it runs in the background, through a new optional
capability:

```rust
pub trait Harness {
    // ...
    fn background(&self) -> Option<&dyn Background> { None }
    fn in_background(&self, sys: &dyn Sys) -> bool { false } // inside one: its environment is its server's
}

pub trait Background {
    fn start(&self, s: &SessionSpec) -> BgCall;        // `claude --bg ...`, or a thread on Codex's server
    fn started(&self, out: &str) -> Option<String>;    // a command's: the id, from what it printed
    fn wake(&self, command: &str, id: &str) -> Option<BgCall>; // `claude --bg --resume ID`; Codex: None
    fn take_over(&self, sys: &dyn Sys, command: &str, bg: &str) -> Argv; // `claude attach JOB`, `codex --remote … resume ID`
    fn stop(&self, command: &str, bg: &str) -> BgCall; // `claude stop JOB`, or its turn interrupted
    fn taking_over(&self, line: &str, bg: &str) -> bool; // whether a process's command line takes `bg` over
    fn call(&self, ctx: &Ctx, c: &ServerCall, notes: &mut Vec<String>) -> Result<Option<String>>; // a server's
    fn ready(&self, ctx: &Ctx, program: &str, notes: &mut Vec<String>) -> Result<()>; // before a takeover
    fn sends(&self) -> bool;                            // takes the person's message with no tab
    fn send(&self, ctx: &Ctx, command: &str, bg: &str, text: &str, notes: &mut Vec<String>) -> Result<String>;
    fn unloads_idle(&self) -> bool;                     // ends an idle session itself (an end hook isn't a quit)
}

pub enum BgCall { Command(Argv), Server(ServerCall) } // a command yo runs, or a call to the harness's server
```

In step 2 each was a command yo runs (`sh -c`), since Claude's are. Step 3
made what starts, wakes and stops a session a `BgCall`: Claude's commands,
or a call to the harness's server (`ServerCall`, which the plan shows and
`Background::call` makes), and added `send`, which Claude has nothing to
send through. Each defaults to what Claude's mode does, or doesn't.

As built in step 2 (#165), checked against Claude Code 2.1.333:

- **Starting:** `yo --bg NAME 'brief'` (or `--runner=bg`), with everything
  a tab session gets: the worktree, the codename, the settings layer and
  hooks, `--name`. The record's `runner` (and later `tab`) is where it's
  taken over, so a background session isn't a runner of its own: `bg`
  would have implemented none of a runner's methods, and yo would have lost
  which runner the takeover tab is in. The `runner` setting doesn't take
  `bg`: it's chosen per session.
- **Ids:** `--bg` ignores `--session-id` (it warns), so the record is
  written with none, and `Action::StartBackground` reads the job id from
  what `claude --bg` prints (`backgrounded · 8c7538c7 · NAME`), then the
  session id from the session file with that `jobId` (the job id is the
  session id's first 8 characters). `learn_ids` fills in any it missed, and
  the `SessionStart` hook finds the record by its directory.
- **Its environment is the supervisor's.** A background session runs in a
  process the supervisor forked before it was asked for, so it has the
  environment the supervisor was started with, not that of the `claude
  --bg` that started it. The supervisor is transient (it exits when it has
  no sessions), and is started by whichever `claude --bg`, `attach` or
  `stop` finds none. So yo runs those without the variables of the session
  or tab it runs in (`env -u`, as the relay does), and inside a background
  session (`CLAUDE_JOB_DIR` is set: `Harness::in_background`) yo ignores
  `YO_SESSION_KEY` and the pane variables, which are whoever's started the
  supervisor (`harness::session_key`, `Ctx::env_foreign`).
- **Status** needed only the session files' `kind: "bg"` (with `jobId`) let
  in: `LiveSession::background`. At a permission prompt, the file says
  `status: "waiting"`, `waitingFor: "permission prompt"`, as a tab
  session's does, so `needs you` and its notification work unchanged. `yo
  sessions` adds `(background)`, and `-o wide`'s runner says `bg`. Such a
  session is never `(no tab)`.
- **Taking over** (`yo NAME`, `Action::TakeOver`): a running session found
  live with a background id, or a stopped background record, opens a tab
  through the tab runner running `take_over`, recorded as the record's tab,
  unless the recorded tab is still taking it over (its foreground process
  is `claude attach JOB`), which is brought forward instead. `attach` on a
  stopped session starts it again, under its own id. Closing the tab, or
  detaching, leaves the session running.
- **Sending** (`yo NAME 'text'`): typed into the tab taking it over. Into a
  new one, it's typed once the takeover is in front, the session is running
  and a moment has passed: typed 0.3s after the tab opened, Claude took the
  text but not its Enter. `--no-focus` types into a tab that's taking it
  over, without bringing it forward, else goes through the relay, and yo
  says so.
- **Resuming** (`yo resume`, `resume-all`): `claude --bg --resume ID` with
  the full session id and no other flag continues a stopped one under its
  own id, with its saved options (`--settings`, `--model`, `--name`). Any
  other flag, or a job id, starts a copy under a new id, which is what the
  research saw. With a message, `yo resume` takes it over instead.
- **Down** stops it through the harness (`claude stop JOB`, which keeps the
  conversation), never a signal, then removes the worktree as for any
  session, and closes the tab taking it over if one still is. From inside
  it, the stop is left to run a moment after yo is done, since it ends yo
  too. `stop` takes the job id or name, not the session id; stopping a
  stopped one succeeds. Claude's `claude rm` deletes a worktree it made
  itself, which yo's aren't, so yo uses `stop` only.
- **Approvals** are answered in the harness's TUI, by taking over: see
  [open questions](#open-questions).

As built in step 3 (#166, with #158's design), checked against Codex
0.172.0 with the real TUI:

- **The checks the plan asked for first:** `codex --remote unix://PATH
  resume ID` joins a live thread, its history and a pending approval
  showing, and answers it there. Codex's `PermissionRequest` hook runs
  inside an app-server thread (the server says so, with `hook/started`),
  so `needs you` and its notification need no daemon. Nothing asks about
  trust or the sandbox: a thread gets what the TUI would in its directory
  (`workspace-write` in a trusted project, `read-only` in another, both
  asking before what they don't allow), so yo leaves both to Codex's
  config, seeds trust as for a tab, and warns that an untrusted repo's
  session runs read-only. Commands run in the thread's `cwd`, and get
  `CODEX_THREAD_ID` and the server's environment, not the tab's or
  session's yo ran in.
- **Codex's server** is yo's own, not Codex's managed daemon (which yo keeps
  out of with `--no-daemon`): one per machine, started on demand
  (`codex app-server --listen unix://PATH`, detached, `env -i` with the
  login's variables, `runner::login_env`, which tmux's server gets too)
  and left running. Its files are in `$XDG_STATE_HOME/yo/codex/` (`0700`):
  the socket's path, `server.json` (its pid and the command it runs), and
  its log. It has to match the `codex` the TUI runs, so yo restarts it when
  `codex --version` (or the configured program) differs from what its
  `initialize` answer says, but only when no thread is loaded. Until then
  an older or newer one is used as it is, and yo says so; one running
  another program (another `CODEX_HOME`, say) is refused for a start, a
  send or a takeover, since its account, trust and sandbox config aren't
  this session's. A stop isn't refused (#177): it connects to the server
  as it is, and to none when none runs, since only that server can
  interrupt the turn.
- **The socket (#158):** Codex always makes `PATH` a link to a socket in
  `/tmp/codex-daemon-UID/<hash>` (a `0600` socket in a `0700` directory),
  however short `PATH` is, and removes both when it exits: a short path
  doesn't avoid it. So before every connection yo checks the link leads to
  a socket owned by the user who owns yo's state, with no access for anyone
  else, in a directory likewise (`server::check_socket`), and refuses
  anything else: another user's socket there would see every message yo
  sends.
- **The client (#158)** is in `yo-core` (`harness/codex/server.rs`):
  synchronous JSON-RPC over `Sys::connect`'s WebSocket, which `ws.rs`
  writes by hand rather than pulling in `tungstenite` and its crates, so
  `yo-core` gains no dependency. Each yo command connects for as long as
  it needs (`initialize`, then its calls), passes over notifications, and
  leaves the server's own requests (approvals) to the TUI. Tests run it
  against the fake `Sys`'s scripted app-server, with a real socket on disk
  for the checks. `codex app-server proxy` was tried as a way round
  WebSocket: it relays raw bytes, so it isn't one.
- **Starting:** `thread/start` (its `cwd`, the codename as
  `developerInstructions`, `--model`), then `turn/start` with the brief.
  The thread's id is its session id, so the record has both at once. A
  thread is a session only once it's had a turn (before it, there's no
  rollout to resume), so `--bg` needs a brief for Codex. The configured
  command's flags are the TUI's, not the server's: the server runs its
  program only.
- **Codex's live sessions:** a thread whose lock is held by the pid yo
  recorded for its server is a background session of yo's
  (`LiveSession::background`, its id), not a shared one. Every thread on
  the server has that pid, so reaching one finds it by its id too
  (`reach::plan_focus`).
- **Sending** (`yo NAME 'text'`): `Background::send`, with no tab:
  `thread/resume` (which loads an unloaded thread and gives its turns),
  then `turn/steer` into a running turn, else `turn/start`, which on a
  thread mid-turn joins that turn (it answers with its id). A session that
  needs you gets it too, and yo says it still waits. `--no-focus` is the
  same; `--via=tab` takes it over and types.
- **Taking over** opens a tab running `codex --remote unix://PATH resume
  ID`, the server started first if it isn't (`Background::ready`). It's
  found again by that command line.
- **Idle threads unload** about 60s after their last client leaves (a
  running turn goes on with none), and their lock goes, so the session is
  then stopped: `ready`, not `idle`. That fires Codex's `SessionEnd` hook,
  which yo otherwise takes as `/quit`, so for a background session whose
  harness does this (`Background::unloads_idle`) the end is ignored. There's
  nothing to wake (`wake` is `None`): taking it over or sending to it loads
  it again, and `yo resume` says so.
- **Down** interrupts its running turn (`turn/interrupt`, after
  `thread/read` finds it), and the server unloads it once it's idle. From
  inside it, yo is one of its turn's commands, which an interrupt would cut
  short, so the turn is left to end on its own.

## Messages

`yo NAME 'message'` reaches a session and gives it the message. There are three
ways to deliver one, and they aren't the same thing:

| method | the session sees | reaches | harnesses |
| --- | --- | --- | --- |
| type into the tab | **you**: your input, with your authority | a session in an iTerm tab yo can find | any with a TUI |
| the background session's own server (Codex's `turn/start`) | **you** | background sessions with no tab | Codex (and a harness run over ACP, later) |
| the relay | **another session**: a peer's message | any Claude session the relay can address: on this machine, on others over Remote Control, in the cloud | Claude |

### The relay

The relay is a `claude -p` run per message, whose only tools are Claude
Code's `ListAgents` and `SendMessage`. To send, yo
prompts it to send exact text to a named session. yo doesn't trust the model's
summary of what it did: it reads the relay's tool calls from its
stream-json output and checks that `SendMessage` went to the right session
with exactly the right text. Anything else is a failed delivery, and is
reported as one.

- **Tried in phase 5's research:** a `claude -p` with `--tools
  "SendMessage,ListAgents"` sent exact text to a named session, and its
  stream showed the call and its result (see
  [the relay, tried](#the-relay-tried)). No daemon is needed to send.
- **Reaching other machines** needs the relay itself connected to Remote
  Control, and signed in with a claude.ai account rather than an API key.
- **It runs on a cheap model** (Haiku), and costs one short turn per message.
- **Replies need somewhere to go.** A session answers a peer with
  `SendMessage` to the sender's address, and a `claude -p` relay's address
  (its inbox socket) is gone once it exits. So replies need an address
  that stays: `yo-inbox`, a `claude -p` yo keeps that records each message
  and never acts on one, named in a line the relay adds. Researched in
  step 5 (#178), not built; see
  [seeing messages, and the inbox](#seeing-messages-and-the-inbox).
- **Addresses are names.** That's why the Claude harness passes
  `--name <yo name>` at launch.

As built in phase 5's step 1 (#164), checked against Claude Code 2.1.333:

- **A harness's relay** is its `Harness::relay`, a `Relay` (`send(ctx, to,
  text)`, which checks the delivery itself). Claude's is the only one: a
  Codex session has nothing a peer can send to. Its
  `harness/claude/relay.rs` builds the run and checks its stream. It runs the
  session's own Claude command, as `RelayTo` carries it (#169): for a
  session yo has a record of, its repo's and profile's, as resuming it
  would run, so a profile's `CLAUDE_CONFIG_DIR=... claude` relays within
  that Claude environment (another config's `SendMessage` can't see the
  session, or finds a same-named one); else the harness's default. It runs
  through `sh -c` and `env -u`,
  which drops the variables of the session or tab yo runs in
  (`CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`, `YO_SESSION_KEY`,
  `ITERM_SESSION_ID`, ...). It runs with `-p --model haiku --tools
  "SendMessage,ListAgents" --allowedTools SendMessage --strict-mcp-config
  --no-session-persistence --name yo-relay --output-format stream-json`,
  in yo's state directory. Only fixed words are on the command line: the
  recipient and the text go on stdin, the text last, running to the end
  of it, and the instructions go in `--append-system-prompt`. `--strict-mcp-config` keeps
  the person's MCP servers' tools out (`--tools` covers only the built-in
  ones). The run has a deadline (`relay::DEADLINE`, 60s; #168), as
  `CommandSpec::timeout`: the real runner starts it in a process group of
  its own, with files rather than pipes for its input and output, and past
  the deadline kills the whole group and returns what it wrote, marked
  `timed_out` (#174). So nothing it started outlives the deadline, and
  `yo-core` needs no threads to read it. The cost: a Ctrl-C in yo's
  terminal doesn't reach it, and a relay yo was interrupted in runs on to
  its end. Its stream is
  still checked: a delivery it already shows counts (the message has
  arrived); anything else is a failed delivery that says the relay was
  stopped. Without it, a stalled run (the network, a login) would hold
  `yo NAME 'text'`, and the yo API's `send`, for as long as it stalled.
- **Delivered** means one `SendMessage` call in the stream, whose `to` is
  the recipient and whose `message` is the text exactly, but for
  whitespace at its start and end (the model drops or adds a trailing
  newline or spaces often enough, and they change nothing), with a
  `tool_result` whose JSON says `"success":true`. Anything else is a failed
  delivery (`Error::Failed`, exit 1), and so is the tool's own
  `"success":false` ("No agent named 'X' is reachable"). It says when
  something went elsewhere, or changed. Trying it showed why it has to be
  exactly one call: told to send to a name that wasn't reachable, Haiku
  tried another (`yo`) after the first failed.
- **Two plan actions carry it.** `Action::Relay` sends through the relay
  only (`--via=relay`), planned by `reach::plan_relay_to` from what NAME
  resolved to. `Action::Focus` gains `relay`, a `RelayTo`: the session's
  Claude name, from its session file, and its command; it's set for a
  harness with a relay, when there's a message and `--via` isn't `tab`,
  and only if no other running
  session of the harness has that name (the relay addresses by name, so it
  could reach the other). The yo API's `send` (`yo tui`'s `m`) plans with
  the default, so it relays too when it can't find the tab. When the
  runner can't find the tab (`Focused::NotFound`), the message goes
  through the relay instead, and yo says so. A session that needs you
  isn't refused for the relay, as it is for an unseen typed Enter: a
  peer's message waits in its inbox, and never answers a prompt.
- **The relay's prompt can't be steered by what it carries,** as far as
  yo can make it: the recipient is refused if it's empty, over 200
  characters or has a control character (a newline), and the text runs
  to the end of the prompt, so it has no end to fake. The check after the
  run is still what decides: whatever the model did, only one exact call
  counts. The prompt's form was measured (#189), sending the same texts
  many times to a live session: between markers from a fresh v4 UUID (as
  first built), Haiku sent the text exactly 16 times in 39, mostly adding
  the closing marker; between tags, it dropped tags the text held; as a
  JSON string, it sent the escapes (`\\`, `\n`) rather than what they
  stand for. Running to the end, with tags said to be part of it, it sent
  90 in 90 exactly but for whitespace at the ends. Sonnet did as well,
  at about 15 times the cost, so the relay stays on Haiku.
- **`--via=tab|relay`** is built. `--via=bg` isn't: step 3 sends to a
  Codex background session through its server under `--via`'s default
  (`Auto`, with or without `--no-focus`), the only way that reaches it
  with no tab, so there's nothing yet for `bg` to choose; `--via=tab` takes
  it over and types instead. The `messages` setting isn't built yet. `--via=relay` takes a NAME
  yo has no session for as a session's name, for the first harness with a
  relay (Claude), and the relay looks it up: a
  `claude --bg` session yo didn't start is reached this way (yo's live
  sessions include background ones from step 2, so one it did start is
  found by name as any other). Neither `--via` ever starts or
  resumes a session: a stopped one, an agent whose home isn't running and
  a NAME naming nothing (for `tab`) are refused.
- **Dry runners (`YO_DRY_LAUNCH`) dry the relay too**: it says what it
  would send, so a sandbox can't message a real session. A sandbox with
  its own `HOME` can't run the relay anyway: `claude -p` isn't logged in
  there, and pointing `CLAUDE_CONFIG_DIR` at the real config doesn't log
  it in either.
- **A Claude TUI with no session file can't be reached**, by yo or the
  relay. Claude run in a bare pty (`script`) never wrote
  `~/.claude/sessions/PID.json`, so `ListAgents` didn't list it and
  `SendMessage` refused it. The relay reaches sessions Claude registers:
  ones in a terminal, and background ones.

### Why typing stays

A peer's message isn't the user speaking. Claude Code says cross-session
messages never count as user consent, and depending on the receiving
session's settings (`crossSessionInbound`) they can be held for approval or
refused. "Go ahead and push", sent through the relay, is a teammate's request,
not your go-ahead. That's right for coordination: yo's own notices, or passing
on another session's report. It's wrong when you mean "this is me".

So `yo NAME 'message'` delivers in your voice where it can:

1. Typing into the tab, for a session in a tab: iTerm's, tmux's, or a
   background session's opened there to take it over.
2. The background session's own server, for one with no tab that has one
   (Codex's `turn/start`). A Claude background session with no tab is
   opened in one and typed into.
3. Otherwise, the relay, for a Claude session neither can reach: one started
   outside yo (with `claude --bg`, say), one on another machine, one with
   no tab yo can find, or a background one sent to with `--no-focus`. Before
   the relay (#164) that case printed "your message was not delivered". yo
   says when it used the relay.

`--via=tab|bg|relay` picks one explicitly (`tab` and `relay` are built; `bg`
isn't: a Codex background session is sent to through its server by
default), and a `messages` setting can make
the relay the default. Typing keeps today's type, pause, then Enter sequence,
with the tab brought forward or, with `--no-focus` (#125), left where it is.

### What's not used

- **The inbox socket** each Claude session opens
  (`CLAUDE_CODE_MESSAGING_SOCKET`) is documented only for a session's own
  hooks and scripts. yo could post to it, but its format isn't specified and
  may change. Revisit if it's documented.
- **Channels** (an MCP server pushing into a session) need a flag at launch,
  plus a development flag for custom ones, and are a research preview.

### Seeing messages, and the inbox

Research for phase 5's step 5 (#178, 2026-12-02), against Claude Code
2.1.334 and Codex 0.172.0, with throwaway sessions run from a scratch
directory, outside yo's settings layer (`--setting-sources project`) and
with the variables of the session they ran from unset, then removed. #9
lists "messages are invisible": `--from` reports and peer messages live
only inside sessions, with no timeline, and nothing receives a reply to
the relay. No inbox code landed from it.

#### What yo can see already

Claude's hooks see both ends of a message, and yo's settings layer
already has the hooks that see them:

- **A received message runs `UserPromptSubmit`** (the hooks reference says
  so), with the message as `prompt`, in an envelope:

  ```
  <cross-session-message from="uds:/tmp/cc-socks/80151.sock" from-name="spike-tx" from-mode="prompting">
  spike hello 2. Please reply to me with the word PONG.
  </cross-session-message>
  ```

  `from-name` is the sender's session name (yo passes `--name`, so it's
  the yo name), `from` its reply address, `from-mode` its permission class.
  Only a delivered message should run the hook: a held or refused one never
  reaches Claude, the docs say (not tried). yo's hook logs it today as a `prompt` event, envelope and
  all, so a session's last prompt can be another session's message.
- **A sent message is `SendMessage`'s `PostToolUse`**, with `tool_input`
  (`to`, `message`, `summary`) and `tool_response` (`success`, and a
  `message` saying where it went or why it didn't). yo logs it today as
  `tool_used` with an empty summary, since `tool_summary` knows none of
  its keys.
- **The envelope's format isn't documented.** The docs say only that a
  message arrives with its sender's name and a reply address. The
  transcript has the same as structured `origin` (`kind: "peer"`, `name`,
  `body`, `from`), but transcripts aren't documented either. yo reads the
  hook's, as it reads Codex's rollouts: defensively, with an envelope it
  can't make out logged as the prompt it is today.

So a timeline needs no inbox: a `message` event (the `Message` kind under
[the event log](#the-event-log)) written by the hook, received (from
`from-name`, to this session) or sent (to `to`, and whether it went),
rather than a `prompt` or `tool_used`. A message between two of yo's
sessions is then two lines, one from each end; between a yo session and
another, one. yo's own sends (typed, through a background session's
server, or relayed) are a third writer: the CLI logs a `message` with its
`via` when it delivers, which is the only way Codex's messages show (see
below).

#### An address that stays

The relay's reply address is its own inbox socket, gone once its
`claude -p` exits. Tried: the receiving session replied to it, got
`ENOENT ... this socket path is stale`, looked for the sender by name with
`ListAgents`, and gave up. Told in the message's text to answer a named
session instead, it answered there. So replies to the relay need a
session that stays, and a line in what the relay sends naming it.

The options, each tried but the third:

- **A `claude --bg` session yo keeps**, whose `UserPromptSubmit` hook
  records each message and blocks it (`decision: "block"`), so Claude
  never runs a turn: its result was `UserPromptSubmit operation blocked by
  hook` at $0. But the supervisor stops a background session that's idle
  and unattached for about an hour, and an inbox is always idle; only
  agent view's `Ctrl+T` pins one, with no flag for it. A stopped one isn't
  reachable (`No agent named 'spike-inbox' is reachable`), and a message
  doesn't wake it; `claude respawn` brings it back, with its name, settings
  and hook. It needs a trusted directory, and it's a row in agent view.
- **A `claude -p` yo starts detached**, as it starts Codex's app-server:
  `--input-format stream-json` with its input held open, `--tools ""`,
  `--no-session-persistence`, `--name yo-inbox`, `crossSessionInbound:
  accept` and the same blocking hook in its `--settings`. A `-p` session
  binds an inbox socket like an interactive one (the docs say so). Tried:
  it received a message, the hook recorded and blocked it, and the run
  cost $0. Nothing supervises it, so nothing stops it when idle; it needs
  no trust and isn't in agent view. It ends with a reboot or a logout.
- **yo listening as a peer itself:** no. The inbox socket's format is
  documented only for a session's own hooks and scripts posting to it
  (see [what's not used](#whats-not-used)), not for receiving.
- **No address:** a reply goes to the session that asked. That's already
  so for `--from` reports, which go to a named, running session, and for
  any message one session sends another. It leaves the relay's replies
  with nowhere to go when the relay was sent from a shell.

**The detached `claude -p` is the inbox.** yo starts it on demand, before
a relayed send and for reading the inbox, one per machine and Claude
command (a profile's `CLAUDE_CONFIG_DIR` is a separate set of sessions, as
for the relay), with a pid file and a lock in the state directory, and
checks it's still the inbox before trusting it, as the background runner
checks its app-server. How it never acts on a message:

- its hook blocks every prompt before the model sees it, with `onFailure:
  "block"` so a hook that fails or times out blocks too (not tried: the
  hooks reference documents it);
- it has no tools, so a prompt that got past the hook could do nothing;
- it costs nothing per message: no turn runs.

The relay adds one line to what it sends, saying to reply to `yo-inbox`
by name, and checks the delivery against the text with that line. That's
a convention the receiving model follows, not an address: it did in the
spike, and a reply that goes to the stale address instead fails at the
sender, which then sees it wasn't delivered. If that proves unreliable,
the inbox can send too, so its own address is the one replies use: it
would then run a turn per send, its hook could block only messages, and
the relay's check would read a long-running stream. Not now.

- **Across a reboot or `yo resume-all`:** the inbox is gone until
  something starts it again. A message sent meanwhile is refused at its
  sender (`not reachable`), whose Claude sees it, so nothing is lost
  silently. `yo resume-all` needn't start it: the next relayed send does.
- **Remote Control:** not tried. The inbox is reached from this machine
  only. Replies from another machine reach it only if it's connected to
  Remote Control, which needs a claude.ai sign-in; that's part of
  [the relay's reach](#open-questions).

#### Codex

A Codex session has nothing a peer can send to, and sends nothing a peer
receives. Its `collabAgentToolCall` items (`sendMessage`, `listAgents`,
...) are its multi-agent tools, between a thread and the agents it
spawned, not between sessions. `codex queue` queues a message in a
thread, in your voice. `agent_message_board` and `wake_on_agent_messages`
are features marked "under development" in 0.172.0: worth looking at again
when they're stable. Until then a Codex session's messages all pass
through yo: it reports with `yo NAME 'report'`, and is sent to by typing
or its server's `turn/start`. So yo's own `message` events cover Codex
entirely.

#### Where it shows

The smallest useful version is the timeline, with no inbox:

1. the hook's `message` events, and yo's own sends logged as `message`
   with their `via`; a received message is no longer a session's last
   prompt (built: [the timeline, as built](#the-timeline-as-built));
2. a command listing them, newest last, one line each (when, from → to,
   how, the first line), with `--watch` and `-o json`, filtered to a
   session or a `--from` tree, read as `yo sessions` reads the log.

Then the inbox, for what's addressed to yo: the detached `yo-inbox`, the
relay's reply line, and a macOS notification for a message to it (naming
the sender, never its text), as `needs_input` raises one. The TUI's view
of the same timeline comes after either.

#### The timeline, as built

Built in #182, against Claude Code 2.1.334, whose payloads for a message
between two throwaway sessions, a send to no one, and a send to a
session's own subagent are the hook's test fixtures.

- **Received:** a `UserPromptSubmit` whose prompt is exactly one envelope,
  with a non-empty `from-name`, is a `message` (`dir: received`); `to` is
  the payload's `session_title` (Claude's name for the session), else its
  yo name. Anything else, a prompt with text around an envelope included,
  stays a `prompt`. A received message isn't the session's last prompt.
- **Sent:** `SendMessage` is the same tool for a session's own subagents
  and teammates. A delivery to another session has a `msg_id` in its
  response, and a send to a subagent says it resumed one, with none. So a
  `PostToolUse` with `success` and a `msg_id`, or with `success: false`, is
  a `message` (`dir: sent`, `ok` its `success`), from the session's yo
  name, since the payload has no `session_title`; one with neither stays a
  `tool_used`.
- **yo's own:** a delivery that happened (typed, through a background
  session's server, or relayed; not a dry run's, a failed one's, or a
  message that resumes a stopped session) is a `message` with its `via`,
  from the session yo runs in by its yo name, or with no session from a
  shell (`you`). The relay's `Relay::sender` is the name its deliveries
  claim (`yo-relay`).
- **The sender (#181, decided):** the envelope is plain text, so a typed or
  pasted prompt can carry one. `yo messages` (`messages.rs`) shows a
  received message's sender as what it claims, `claimed`, and pairs it
  with a send, as one `confirmed` message, only when the log has one: one
  that went, from a session going by the claimed name (its yo name, or a
  name its own logged messages used) or yo's relayed send when it claims
  the relay, to a name this session goes by, with the same text, within 90
  seconds (the relay logs once its run ends, up to its 60s deadline), and
  from another session. Each send confirms one receipt. That's decided when
  the log is read, since a receiver's hook often runs before its sender's.
  Only documented hooks are used: not the transcript's `origin`. With
  `eventText` off there's no text to compare, so nothing is `confirmed`.
- **`yo messages`:** a line each, oldest first (when, from, to, `via`,
  state, the start of the text, since the log keeps each message as one
  line), `SESSION` or `--from` to filter, by name or id, as
  `yo sessions --from` finds the sessions one started; `--watch` redraws
  the newest that fit every 2 seconds; `-o json`. It reads the log as
  `yo sessions` does.

#### The daemon

The inbox doesn't need it. Its hook writes events, readers scan the log as
they do now, and the inbox process is started on demand and left running,
as Codex's app-server is. `yo serve` waits for phase 7 (see
[the daemon](#the-daemon)).

#### Privacy

A message holds what a prompt holds, so it's written as a prompt is:
`eventText` off keeps no text, each string one line of at most 200
characters, the log `0700`/`0600`, days older than 14 deleted, and #94's
masking applied to message text as to prompt text. The inbox's pid file and
lock are `0600` in the `0700` state directory. `--no-session-persistence`
keeps Claude from writing a transcript of what the inbox received: without
it, a blocked message is still written there. So the event log is the only
record. A notification names the sender only, and text read from a message
is printed through `clean`, as prompt text is.

## Machine ids

Design for several machines now, build it in phase 7.

- **`MachineId`**: a UUID created once and stored at
  `$XDG_STATE_HOME/yo/machine-id`, with the hostname as its display name.
  Not the hostname itself, which changes and collides.
- **What carries it from the start:**
  - ledger records (`machine`, written on every put)
  - every event
  - every session as the daemon's API returns it, and every request that
    targets a session (`SessionRef { machine, key }`)
  - the daemon's own identity (`GET /v1/info`)
- **A session's global identity** is `(machine, key)`. The ledger key is
  derived from the worktree path, so two machines can have the same key; the
  session id alone isn't always known (`no-id`, and ids learned late).
- **What doesn't need it:** config. Each machine has its own config file;
  the hub will learn which machine can run which repo and harness from each
  daemon's registry.

## Events and status

The types live in `yo-core` from phase 1 so the ledger hook already writes
through them.

### The event log

JSON lines in `$XDG_STATE_HOME/yo/events/YYYY-MM-DD.jsonl`, one file per day,
so old days can be pruned. Writers append with `O_APPEND` under an advisory
lock (`flock`), one line per event, kept small. Hooks (the inbox's
among them) and the CLI (the relay's sends among them) write here. Nothing
else does yet; a daemon (phase 7) would only read it.

```rust
#[derive(Serialize, Deserialize)]
pub struct Event {
    pub v: u32,                      // schema version
    pub ts: i64,                     // unix ms
    pub machine: MachineId,
    pub harness: Option<String>,
    pub session: Option<String>,     // the harness's session id
    pub key: Option<Key>,            // ledger key, when known (YO_SESSION_KEY)
    #[serde(flatten)]
    pub kind: EventKind,
}

#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventKind {
    SessionStart { cwd: PathBuf, source: String },
    SessionEnd { reason: String },
    Prompt { text: String },                     // UserPromptSubmit; truncated
    ToolUsed { tool: String, summary: String },  // PostToolUse
    NeedsInput { why: String },                  // Notification
    Idle,                                        // Stop
    Usage { cost_usd: f64, context_pct: f32 },   // from the statusline
    Message { dir: Dir, from: String, to: String, text: String, via: Via, ok: bool },  // sent or received; see the timeline
    Yo { action: String, detail: Value },        // created, resumed, reached, down, swept
}
```

Phase 3 renamed phase 1's hook entry point, `yo _session-hook`, to
`yo _hook`, which reads the event name from the payload, and added Claude's
`UserPromptSubmit`, `PostToolUse`, `Notification` and `Stop` to yo's settings
layer. The old name still works, for sessions already running and for
Codex's hook, whose approval is tied to its command. Background sessions'
events come from the same hooks, as the same kinds, and a harness run over
ACP, later, would map its updates onto them (`tool_call` to `ToolUsed`,
`request_permission` to `NeedsInput`, `usage_update` to `Usage`), so nothing
downstream cares which harness or runner a session is on.

As built in step 2 (`events.rs`), from what Claude Code 2.1.332 sends:

- The four new hooks are `async`, so they don't hold the session up.
  `SessionStart` and `SessionEnd` stay waited for, since the ledger depends
  on them. Async hooks can write out of order, so a reader goes by `ts`.
- `PostToolUse` with an `agent_id` (a subagent's call) isn't logged, nor is
  the `UserPromptSubmit` Claude Code makes of a finished background task
  (`<task-notification>`). Of `Notification`'s types, only those asking for a
  person are (`permission_prompt`, which comes about 6s after the prompt,
  `elicitation_dialog`, `elicitation_url_dialog`, `agent_needs_input`).
- The kinds written so far are `session_start`, `session_end`, `prompt`,
  `tool_used`, `needs_input`, `idle` and `usage`, and from phase 5's step 5
  `message` ([the timeline](#the-timeline-as-built)); `yo` arrives with
  what writes it.
- `usage` is a line per status line run (about one or two per response), with
  `cost_usd` and `context_pct` each optional: `statusline.sh` hands its input
  to `yo _usage` in the background, finding this yo in `YO_BIN`, which the
  composed settings layer sets in `env`. It's its own command because a status
  line's input names no event, and the ledger hook takes that for a start.
  Claude's cost is a running total that a resume carries on. Usage doesn't
  count as activity.
- The log holds prompt and tool text, so it's `0700`/`0600`, each string is
  one line of at most 200 characters, days older than 14 are deleted (by the
  day's first event, and by `yo sessions` and `yo resume`'s listing, on their
  first look), and `eventText: false` keeps no
  text. Of the config, the hook reads only `eventText` and `notify` (it also
  reads the ledger); a config it can't read means no text and no
  notification.
- **Notifications** come from the hook too: a `needs_input` event raises a
  notification through `osascript` on macOS (its title and text in `argv`),
  else `notify-send` (after `--`, with a deadline),
  naming the session from the ledger and giving what it waits for and its
  title, never prompt text. Being the hook's, it needs nothing running, and
  comes when Claude Code's own `Notification` does. The maintainer chose it
  on by default (`notify`, `YO_NOTIFY`), with a config the hook can't read
  meaning none. macOS shows it as Script Editor's.
- Reading is a plain scan of the days kept, and only when something from it
  is shown: about 60ms for 22MB, more than a heavy fortnight writes. So
  `yo sessions --watch` scans again every 2 seconds, rather than following the
  files, and nothing caches the latest values.

### Session status

Status is derived, never stored: a fold over ledger records, the harness's
live sessions and status, and events.

As built in step 1, `status.rs` is the part without events: `statuses` reads
each record against the live sessions and the runner's tabs into a flat
`SessionStatus` (what `yo sessions -o json` prints), whose one `state` is
`needs-you`, `waiting?`, `idle`, `working`, `running`, `ready`, `ended`,
`gone` or `no-id`, with `waitingFor` and `since`; those waiting on a person
(`needs-you` and `waiting?`) sort first, the longest first. `idle`, a turn
done, isn't one of them: it sorts next, and `--needs-me` leaves it out. The
fuller shape below (what events add to state) isn't built.

Step 2 added the focus from the event log, flat like the rest: `lastPrompt`,
`lastTool`, `lastToolSummary` and `lastActivity`, then `costUsd` and
`contextPct`, read by `add_focus`. Events
don't set Claude's state: its session files already say. Step 3 has
`needs_input` set it for a harness that can't say it's waiting (Codex); see
below.

The rows are gathered in one place (#96): `status::Lister`, a small
synchronous refresher. Each `look` learns reported ids, adopts live sessions
(returning what it adopted, for the caller to say or not; a new record gets
the runner whose tabs show its terminal, #161), reads the records
(or `--from`'s), and builds, filters and fills the rows, asking git and the
event log only when its `Want` says to. It keeps the runner's tabs between
looks, asking again every fifth look or when the live pids change, and
prunes old event days on its first look. `yo sessions` is one look;
`--watch` and the TUI look again in a loop, and `yo-cli` keeps
only the columns, the drawing and the sleep. For the TUI, a `Want` can
also ask for each row's PR (`Want::prs`): its branch's in one `gh pr list`
per GitHub repo, the listing sweep reads (`github::pr_index`), kept for a
minute between looks.

```rust
pub struct SessionStatus {
    pub r#ref: SessionRef,
    pub name: String,
    pub codename: Option<String>,
    pub task: Task,                      // title + brief
    pub state: State,                    // running | ready | ended | gone | no-id
    pub activity: Activity,              // working | idle | waiting | unknown
    pub needs_me: Option<NeedsMe>,       // permission | input; since when
    pub focus: Option<Focus>,            // last prompt, last tool
    pub harness: String,
    pub runner: RunnerKind,
    pub repo: Option<String>, pub profile: Option<String>, pub agent: Option<String>,
    pub branch: Option<String>, pub pr: Option<u64>,
    pub usage: Option<Usage>,
    pub last_activity: Option<i64>,
}

impl SessionStatus {
    pub fn apply(&mut self, ev: &Event);              // pure; the TUI, app and `yo sessions` all use it
    pub fn observe(&mut self, s: &HarnessStatus);     // the harness's own report: its live session's status
}
```

`needs_me` is set by `NeedsInput`, and cleared by the next `Prompt` or
`ToolUsed`; `Idle` (a turn done) doesn't set it. A harness's own report, when it has one, wins over
what's inferred from events: Claude's `waitingFor` (a permission prompt, input
needed, a dialog) says more than a hook can.

As built in step 3, for Codex 0.172.0, which runs yo's sessions in their own
TUI (`--no-daemon`), so there's no app-server to ask:

- **Working and idle** come from the end of the session's rollout, which is
  Codex's own report, so `live` gives them as it gives Claude's: the last
  `task_started` (working) or `task_complete` / `turn_aborted` (idle), and
  when it last wrote. Its context is from the latest `token_count`, counted
  as Codex's status line does; Codex reports no cost. The format is
  undocumented: a rollout yo can't make out leaves a session `running`. It's
  read back from the end, at most 8MB of it, only for running sessions.
- **Needs you:** Codex doesn't write a permission prompt to the rollout, so
  `yo setup` adds a `PermissionRequest` hook beside the `SessionEnd` one,
  with the same command, approved the same way. It logs `needs_input`
  (`permission_prompt`) and raises the notification. Codex's hooks run for
  every Codex session, so the hook acts only on sessions in the ledger.
  Before a record has its id, a session with its `YO_SESSION_KEY` is its
  own only when `reported_id` finds it, as for an end: a `codex exec`
  inside it inherits the key, and its prompts would otherwise be logged,
  and notified, as the record's (#109).
  `status.rs` reads it for a harness whose own report can't say it's
  waiting (`Capabilities::says_waiting`, which Claude has): a working
  session whose latest `needs_input` is newer than the rollout's last line
  needs you. Answering either way has Codex write again, which clears it.
- Events don't hold Codex's state or usage: the rollout is read where
  they're shown. Last prompt and last tool come from there too, rather
  than from `UserPromptSubmit` and `PostToolUse` hooks, which would be one
  more approval and would put prompt text in the event log (#100): the
  latest `item_completed` of each kind, a `UserMessage` (what the person
  typed; the context Codex adds goes in as `response_item`s of the user's
  role, which aren't read) and a `CommandExecution` (`shell`, its command)
  or `FileChange` (`apply_patch`, its files). `LiveSession::focus` carries
  them, with when the rollout last wrote as the activity; `status.rs`
  prefers them to the log's, cleans and cuts them as the log does, and
  drops the text when `eventText` is off: the config's, or `YO_EVENT_TEXT`
  in `yo sessions`' own environment, since nothing reads the session's
  environment there (the hook reads it for Claude's). So an ended Codex
  session, whose rollout isn't read, shows none.
- `yo down` now knows when a Codex session is idle or working: it's still
  quit by typing `/quit` (a signal leaves its terminal in a mess), but one
  that's working is refused with `--yes`, like Claude's.

## The daemon

`yo serve`. It exists for what needs a long-running process; everything else
works without it. It stays small. Phase 5's research (#156) found that
starting, reaching and stopping background sessions, and the relay's sends,
don't: Claude's supervisor holds its background sessions, yo starts Codex's
app-server detached, and the relay is a `claude -p` per message. Step 5's
research (#178) found the relay's inbox doesn't either. Phase 6's (#194)
found the app doesn't: it runs the yo API in process, looks every 2 seconds
as the TUI does, and answers approvals itself while it runs (see
[the daemon, looked at again](#the-daemon-looked-at-again)). What does:

- being reached over a network: a phone, a browser, the hub (phase 7);
- status pushed as it changes to several readers, which can come with it.

So it lands in phase 7, with the opt-in HTTP. What follows is the plan for
then.

- **Started on demand** by whatever needs it, and left running. One per
  machine: a pid file and a lock in the state directory.
- **What it holds:** the event tailer and the API.
- **API:** versioned JSON over HTTP semantics (`/v1/...`), with server-sent
  events for the event stream, and an OpenAPI spec generated from `yo-proto`.
  Mostly the core's plan and execute functions, made remote.
- **Listening:** on a Unix socket (mode `0600`) only, by default. The TUI
  and the app use it when it runs. TCP is opt-in, for a phone, the hub or UI
  development, and bound to localhost or a tailnet address, never all
  interfaces.
- **Security:**
  - a bearer token in `$XDG_STATE_HOME/yo/daemon-token` (mode `0600`) on
    every request, even on the socket
  - over TCP, additionally: the `Origin` and `Host` headers checked on every
    request, so a web page can't call the daemon from your browser
  - remote access (a phone, the hub) needs real authentication on top
- **The web UI** is the same files the app wraps. Over opt-in TCP the daemon
  serves them too, for a phone or a browser.

## Phases

This replaces the phase list in #9. Each phase is useful on its own.

0. **Design:** this doc.
   Then, before any Rust is written: **the gates** (#11), as described in
   [how it's built](#how-its-built).
1. **Core with CLI parity:** port yo behind the same commands and effects, with
   tests ([below](#testing-the-port)). One harness (Claude) and one runner
   (iTerm), but both already behind their traits. `--name` is passed at launch.
2. **A second harness:** Codex, in iTerm tabs. Launch, resume, the ledger
   with ids learned late, `--harness`, messages by typing. This is what proves
   the `Harness` trait. It also moves what phase 1 left outside
   `harness/claude/`: looking agents up in `.claude/agents` (`agent.rs`,
   `git.rs`, `create.rs`), and `yo-cli` reading `CLAUDE_CODE_SESSION_ID`
   and `CLAUDECODE`, which become `Harness` methods.
3. **Status and events**, in three steps (#87): Claude's live status in
   `yo sessions`, with output options and filters; then the event log,
   Claude's extra hooks, focus, usage, `yo sessions --watch` and an optional
   macOS notification; then Codex's. There's no separate `yo status` or
   `yo watch`: both are `yo sessions`.
4. **`yo tui`:** session list with live status, a "needs me" filter, focus,
   send, start (with an editor for the brief), resume, sweep with checkboxes.
   Built on the yo API's in-process implementation (`yo-local`), since there's
   no daemon yet. In three steps (#119): look (#120), act on a session
   (#121), start one (#122).

   What the harnesses ship, checked at its start against Claude Code 2.1.332
   and Codex 0.172.0 (the same versions as phase 3's end): each has a board
   of its own sessions, `claude agents` (with `--json`, a list of the live
   ones, which passes through the session files yo already reads) and
   `codex agents`. Neither lists the other's, nor yo's records, branches,
   PRs or briefs, so the TUI is still yo's to build, and its rows come from
   what yo reads already. One for step 2: `codex queue --thread ID
   --message TEXT` queues a message for a Codex session without typing into
   its tab. Tried in step 2 on a yo session (`--no-daemon`), it does reach
   the running TUI: the turn starts within a second (`turn_trigger:
   "queue"` in the rollout). Step 2 still types, as `yo NAME 'text'` does,
   so a message reaches Claude and Codex the same way and its tab comes
   forward where the answer shows.

   Sending without focusing (#125) types too, for both harnesses: the
   message goes into the session's terminal with `Runner::type_line` (the
   way `yo down` types Codex's `/quit`), and the tab stays where it is.
   `yo tui`'s `m` sends that way, so the person stays in the TUI, and
   `yo NAME --no-focus 'text'` (and `yo agent`'s) does it from a shell, for
   scripts and for sessions messaging each other. `codex queue` wasn't
   used: Claude has nothing like it, so it would give the two harnesses
   different deliveries (a queued turn, `turn_trigger: "queue"`, against
   typed input) and different failures, for no gain to the person, since
   typing already leaves the tab alone. Typing still needs the session's
   own terminal shown: a tab showing iTerm's CLI view, or no tab, means
   the message isn't delivered, and yo says so rather than bringing the
   tab forward. Its Enter goes unseen, so a background send is planned
   against the session's state in yo-core (`reach::plan_focus`, #132): one
   that needs you (Claude's session file says `waiting`; Codex's
   `PermissionRequest` hook logged a prompt after its rollout last moved)
   is refused, saying why, since Enter could approve a tool call nobody
   saw. One whose state yo can't tell (a status it doesn't know; Codex
   working, with no prompt logged, when yo's hooks aren't current and
   approved, so a prompt would go unlogged, or yo can't read every day of
   its event log) falls back to the focused send, its tab brought forward,
   saying why. A prompt the hook logged counts whatever state the hooks
   are in, and whatever other days yo couldn't read (#143), as
   `yo sessions` reads it (`status::asked`). Idle is never at a prompt.
   The check is made again just before typing (`plan::execute`, #140), but
   stays best effort: a session can reach a prompt in between, and
   Claude's session file can lag one. A delivery that needs no tab is phase 5's: a
   background session's own server, and the relay (see [messages](#messages)).
   Typed input can join what a person is typing (#230, decided). A focused
   send to a session known not to be at a prompt types the message and its
   Enter first, then brings the tab forward (`reach::focus`), so keys pressed
   meanwhile stay in the window they were meant for; pressed in the session's
   own tab, they can still join the message. One at a prompt, or that yo
   can't tell about, is still brought forward first, so its Enter is seen. A draft in the
   session's input is never cleared, since it's the person's: the message is
   added to it and both are sent. Refusing on a draft would mean reading each
   harness's screen, and would hold up sessions messaging each other.
   A stopped session is still resumed in a tab. Nothing is started,
   though: a NAME with no session, an agent's home or a `NAME-home` repo
   with none, is refused with how to start it (#133), in yo-core: the
   agent's in `agent::plan_home`, as a plan with `background` set, and the
   others by `Resolved::check_background` (#136).

   Left after phase 4, for later:
   - an only-these filter on `plan_down_children_of`, as sweep has, so
     `Down::only` is the core's: done (#126);
   - placing a URL's unregistered repo from the TUI (the CLI asks where it
     goes; the TUI refuses, pointing to a shell), and asking a launch's
     questions (Codex's trust) there rather than answering no.
5. **Background sessions, the relay and messages:** background sessions
   for Claude and Codex on each harness's own (`claude --bg`, a Codex
   app-server yo starts), taken over live in a tab; the relay, a
   `claude -p` per message; and a timeline of messages between sessions.
   Planned in #156; see [background sessions](#background-sessions). ACP waits for
   a harness with no background mode of its own. Step 5 researched the
   inbox (#178): a message timeline from Claude's hooks, then `yo-inbox`
   for replies to the relay, with no daemon; see
   [seeing messages, and the inbox](#seeing-messages-and-the-inbox).
   The timeline was built (#182); `yo-inbox` waits until replies to the
   relay are wanted.
6. **`yo app`:** the Tauri app over the yo API (`yo-client`, to a `yo _api`
   it starts): the web UI, the
   menu bar icon, notifications, approvals from the app, and `yo mcp`, an
   MCP server. Planned in #194; see [the app, planned](#the-app-planned-phase-6).
   The daemon isn't in it: nothing in phase 6 needs one.
7. **Reach:** [the daemon](#the-daemon) (`yo serve`), `yo-client` over its
   socket, and status pushed as it changes; a phone (Remote Control for Claude sessions; for any harness,
   the same UI over the daemon's opt-in HTTP on a tailnet), then the hub
   and remote workers.

## Testing the port

bash `yo` was retired about a day after the Rust `yo` could run (#21, the
switch), so there was no harness running the two side by side: it would have
been scaffolding for that one day. Instead:

- **What a command does is tested in `yo-core`, on its plan.** A test builds
  a registry, a ledger and live sessions, gives a fake `Sys` its answers
  (git, gh, osascript, the process table, the clock, ids), and asserts on the
  plan the command builds. Executing a plan against the fake, under a
  temporary `HOME`, shows the commands it ran and the files it wrote. These
  tests stay as the regression suite after the switch.
- **The port was compared with `scripts/yo` by hand,** command by command as
  it was ported, in a throwaway sandbox: `HOME`, `XDG_STATE_HOME` and
  `YO_CONFIG` pointed at a temporary directory, and `YO_DRY_LAUNCH=1` (the
  README's "Making changes"). Effects (the ledger, config, git, files written,
  commands launched) had to match. Output could change, but only
  deliberately, and the list below says how. Each PR said what it compared.
  With the script gone, the plan tests are what keep the effects.
- **The CLI follows common CLI idioms, not bash's quirks.** Effects are what
  must match; how arguments are parsed and how errors read needn't. The
  Rust `yo` differs from `scripts/yo` in these ways (the
  [reference](../reference.md#changes-from-the-bash-yo) lists the ones a
  user notices):
  - arguments are parsed by clap: `--flag value` works as well as
    `--flag=value`, and usage errors are clap's (with `yo --help` and
    `yo <command> --help`); `yo help` still prints the guide and the
    registry
  - the `-d` and `--resume` spellings of `down` and `resume` are gone;
    `ls`, `rm` and `teardown` stay
  - `--discard` needs `--yes`, and `--here` and `--worktree` can't both be
    given
  - a bad config's error is serde's: the key and where it is in the file
  - creating a session has `--dry-run`, which prints the plan and changes
    nothing; `YO_DRY_LAUNCH` keeps its meaning (everything but opening the tab)
  - create's progress reads a little differently: `==> fetching origin/main`
    without the `[repo]`, git's own chatter isn't shown, and the codename, id
    and brief are listed as `codename:`, `session:` and `brief:` (was
    `persona:` and `seeding claude with:`, the whole first message)
  - a session name with an empty or dot-only part, or a part starting with
    `-`, is refused (bash let `..` climb out of the worktree root)
  - every argument on the launch line is quoted only where it needs to be
  - iTerm's Default profile is read through JXA (`osascript -l
    JavaScript`, with `NSUserDefaults`) rather than `plutil` and Python, so
    no plist parser is needed; the dynamic profile it writes has the same
    keys and values (whole numbers written as `1`, not `1.0`). The progress
    line says `opened iTerm2 tab ...` after the tab opens
  - an unknown URL's repo is placed before planning, since the plan needs
    its clone: with `--dry-run`, yo says where it would go and stops there
  - `yo NAME` takes `--dry-run` too (it doesn't count as a flag, so the
    lookup still runs); a resumed session is passed `--name` like a new one
  - `down --yes` with uncommitted work refuses with the changes in the
    error, rather than after printing the whole summary; under
    `YO_DRY_LAUNCH`, `down` doesn't close the tab it runs in (bash closed it)
  - sweep keeps a worktree whose `git status` can't be read (bash read it
    as clean), and warns about PR listings on stderr
  - `down` and `sweep` remove a worktree with submodules (bash failed: git
    removes one only with `--force`, which deletes the submodules'
    repositories too) once yo has checked each submodule, at any depth:
    uncommitted changes, or commits on no remote, are refused (`down`) or
    kept (`sweep`) like the worktree's own, naming the submodule (#236)
  - an agent's home in an untrusted repo gets no copied
    `settings.local.json` or `mirror` files (bash copied them, trust or
    not); a home's fetch happens while planning, before the agent check
  - `config add-repo` and the clones yo makes don't stream git's output;
    a failed clone says so in one line
  - a settings layer that can't be written stops the create, before the
    record and the launch, rather than launching without it
  - yo is a binary, from Homebrew or `cargo install`; `yo setup` does what
    `install.sh` did besides placing it, from copies built into yo (or
    links, `--link`), with no python3 (#34)
- **Fakes can't prove the AppleScript drives iTerm correctly.** A short manual
  checklist covered that, run once before the switch: start, start in a new
  window, reach with a message, title, down, resume-all.

What the tests cover, area by area, plus the error paths each command has
today (unknown flag, unknown repo, bad name, ambiguous match):

| area | cases |
| --- | --- |
| create | unnamed; a new branch; an existing branch, local and on origin only; a slashed name that isn't a branch; a PR URL; an issue URL; an issue in another repo; `--here` (cwd, a named repo, a profile's `dir`); `--worktree` over a `here` default; `--title`, `--model`, `--agent`, `--from`; `--new-window`, `--tab`; a profile's settings, memory and prefix; `mirror` and `mcp`; an unknown URL with `--add-to=profile` and `--add-to=guest` |
| `yo NAME` | each step of the lookup winning: repo, profile, agent, live Claude name, ledger name, id, id prefix, home (running, ready, none), new; ambiguity; a flag skipping it all |
| reach | running with and without a message; running but no tab found; stopped (resumes with the message) |
| ledger | `sessions`; `adopt` (new, already known, after `/clear`); `forget`; `title`, with and without a name; the hook for `SessionStart`, `SessionEnd` with `prompt_input_exit` and with other reasons |
| resume | by name, id, prefix, directory; a transcript-only id; a guest repo no longer registered; `resume-all` with and without `--dry-run` |
| down | in a worktree (clean, dirty, with unpushed commits; `--yes`, `--discard`, `--dry-run`); in place; an agent's home (refused); another session by name (idle, busy, unknown; its tab confirmed or left open; this session and homes refused); `--children` |
| sweep | each verdict (DEAD, STALE, SUSP, KEEP and its reasons); squash-merged; reused branch with an open PR; `--apply`, `--include-stale`, `--include-suspended`, `--delete-branches`, `--repo` |
| config | no config (single-repo mode); `show`, `path`, `add-repo` from a directory, a URL and `owner/repo`; unknown keys; env overrides beating the file |
| agents | `yo agent` bare, start, reach; an agent not merged on base |

Later phases extend the same tests: a fake `codex` (phase 2), and for phase 5, a
fake `claude -p` that plays scripted stream-json, and a fake Codex
app-server that plays scripted notifications, so the relay's delivery check
and the background runner can be tested without a model.

## How it's built

yo will be built and maintained mostly by coding agents. The compiler is the
first gate, but not the only one: every PR clears the same bar, whoever or
whatever wrote it. #11 sets this up before phase 1 writes any Rust.

Two rules shape it:

- **A check lives in the cheapest gate that can catch it.** Rules that can be
  checked mechanically become tests and lints, which are free and certain.
  Review agents cover what can't be, and the maintainer reviews last.
- **Everything CI runs can run locally.** CI is just another place to launch
  the same commands a developer or an agent runs on their machine. It holds
  no logic of its own.

### CI is a launcher

- **One entry point: `cargo xtask`.** It's the usual Rust pattern: a small
  binary crate in the workspace, run with `cargo`, so it needs no extra tool.
  `cargo xtask ci` runs every gate CI runs, in the same order, and each gate
  also has its own subcommand (`cargo xtask lint`, `cargo xtask arch`,
  `cargo xtask deny`, `cargo xtask test`, and `cargo xtask app`, the
  app's, which runs on macOS only and says it skipped elsewhere). How to run
  them, and the tools they need, is in `docs/dev/env.md`.
- **Workflows are thin.** A GitHub Actions job checks out the code, installs
  the toolchain, sets the environment, and calls `cargo xtask <gate>`. If a
  step does more than that, it moves into `xtask`.
- **Configuration through the environment.** Anything that differs between a
  laptop and CI (a token, a cache directory, a flag to skip a slow check) is an
  environment variable, documented in one list in `docs/dev/`. CI sets them
  from its secrets; locally they come from your shell, or from a gitignored
  `.env` that `xtask` loads if it's there. Nothing in `xtask` asks which of the
  two it's running in.
- **The default gates need no secrets.** Build, lint, tests and `cargo-deny`
  run offline, with fakes, so `cargo xtask ci` works on a fresh clone.
  The one exception is cargo fetching crates. Anything else that needs a
  secret or the network is its own subcommand, and says which variables it
  needs when they're missing. So far that's `cargo xtask advisories`, which
  downloads the RustSec database. CI runs it on every PR and weekly.
- **Linux as well as macOS.** `osascript`, `ps` and the harnesses are faked,
  so yo's own gates don't need a Mac, and CI runs them on Linux. The app
  is the exception: `yo-app` is in `app/`, a workspace of its own (from
  phase 6), so yo's workspace never needs WebKit's system libraries, and
  its gate, `cargo xtask app`, runs on macOS only. CI runs it in a macOS
  job of its own (standard runners are free for a public repository); the
  Linux job's `cargo xtask ci` skips it.
- **The review skills already run locally,** and so does setting the
  `yo-review` status. If they ever move into CI, CI calls the same skills.

### Gates, cheapest first

| gate | what it catches | runs |
| --- | --- | --- |
| the compiler, `cargo fmt`, `cargo clippy -D warnings` | type errors, unhandled cases, lint rules | `cargo xtask lint`: locally, and every PR in CI |
| architecture rules over `cargo metadata` | forbidden dependencies (below) | `cargo xtask arch`: locally, and every PR in CI |
| tests: unit, architecture, security | behavior, and the rules below | `cargo xtask test`: locally, and every PR in CI |
| `cargo-deny` | licenses, duplicate crates, new dependencies (`bans.allow` in `deny.toml` lists every crate allowed), sources | `cargo xtask deny`: locally, and every PR in CI |
| `cargo-deny` advisories | known vulnerabilities, yanked crates | `cargo xtask advisories`: needs the network; every PR in CI, and weekly |
| the app's gates | in `app/`: the same lint, arch rule (`yo-app`'s), `cargo-deny` (with `app/deny.toml`) and tests, then `yo.app` assembled | `cargo xtask app`: locally on macOS (part of `cargo xtask ci` there), and every PR in CI's macOS job |
| review skills (`review-pr`) | what can't be checked mechanically | by hand; sets the `yo-review` commit status |
| the maintainer | everything else, and any loosened gate | before merging |

`main` requires the CI checks and `yo-review` at the PR's head commit. Running
the review skills automatically in CI is left until the cost is clearly worth
it.

### Architecture rules as tests and lints

| rule | check |
| --- | --- |
| `yo-core` stays synchronous and light | `cargo xtask arch` fails if `yo-core` depends, other than for dev, on tokio, axum, the ACP crate (unused so far: kept out for a harness run over ACP later), ratatui or Tauri, directly or not |
| the app holds no yo logic | the same check, run on `app/`'s workspace by `cargo xtask app`, fails if `yo-app` depends on `yo-core`, `yo-local` or `yo-daemon`, directly or not; it may use only `yo-client` and `yo-proto` |
| the TUI sees only the yo API | the same check fails if `yo-tui` depends on `yo-core`, `yo-local`, `yo-client` or `yo-daemon`, or `yo-proto` on `yo-core`: `yo-cli` hands the TUI an implementation of the trait |
| the TUI and app don't care which yo API they have | `yo-local`'s tests, which pin what each call does, run on `Local` and again through `yo-client` to `serve` (what `yo _api` runs) over a pipe, from phase 6 on |
| the core never prints | `clippy::print_stdout`, `clippy::print_stderr` and `clippy::dbg_macro` denied in `yo-core` |
| every outside effect goes through `Sys` | `clippy::disallowed-methods` (`crates/yo-core/clippy.toml`) bans `std::process::Command::new`, the system clock, randomness, new uuids, reading the environment and `home_dir` in `yo-core` outside `sys.rs` |
| the fake `Sys` is for tests | `cargo xtask arch` fails if a crate turns on `yo-core`'s `fake` feature other than as a dev-dependency |
| a dry run changes nothing | each changing command (all have `--dry-run`, through plans) has a test that runs it dry against the fake `Sys`: the fake records no changing call (for sweep and `down`, no worktree removal or branch deletion), and its temporary `HOME` is byte-identical afterwards. sweep and `down` also have one dry run against a real temporary repo, with its worktrees and branches compared afterwards |
| Claude-specific, not Claude-assumed | the command tests run with a fake harness that has no optional capabilities, as well as with Claude |

### Security tests

- **Quoting:** randomized tests that pass arbitrary strings through the
  single-quoting, run the result through `sh`, and require them to come back
  unchanged. Messages and titles reach AppleScript as arguments, never pasted
  into the script's text.
- **Paths:** session names and URL inputs can't escape the worktree root.
- **Destructive operations:** over randomized repo states, sweep and `down`
  never remove a dirty worktree, the primary clone, the current directory, an
  agent's home, or a worktree a session still holds. These run against real
  temporary git repos, not only the fake `Sys`, so they check how git itself
  reports dirty and unpushed work and what it refuses to remove.
- **The daemon:** requests with no token or a wrong one are refused, on the
  socket and over TCP; over TCP, so are requests with a bad `Origin` or
  `Host`. The socket and token file are `0600`. With default settings it opens
  no TCP port at all, and when TCP is turned on it never binds all interfaces.
- **The app:** it's granted only the Tauri commands the UI uses, and a test
  fails if that list grows without the test being updated.
- **yo's Codex server:** its socket is refused unless it's a socket owned
  by the user, with no access for others, in a directory likewise, reached
  directly or through Codex's link; nothing is sent to one refused. Its
  files' directory is made `0700` again if it was loosened, and the server
  starts with the login's variables only.
- **The relay:** a fake stream with a changed recipient or changed text is
  a failed delivery. A relayed message is never reported as your voice.
- **The hook:** random and malformed payloads never make it fail or hang.
  From phase 6, the `PermissionRequest` hook's wait on the app is bounded:
  an app that stalls, closes, answers garbage or answers for another
  request gives no decision within the deadline, and a socket or peer that
  isn't the app's gets nothing sent.
- **The event log:** newlines and control characters in any text can't break
  the JSON lines format.

### Review skills

In the repo's own `.claude/skills/`, for working on yo. These are separate from
`claude/skills/`, which yo installs for its users. The checklists they apply
live as plain markdown in `docs/dev/`, so any harness can follow them, and
`AGENTS.md` (which `CLAUDE.md` points to) tells authoring agents which gates
to run before opening a PR.

- **`review-architecture`:** the diff against this doc's principles and rules.
  Is the doc, and its status table, still true?
- **`review-security`:** the points above, plus new outside commands, new
  places that accept input, and new dependencies.
- **`review-tests`:** tests at the right layer for each change, dry runs,
  nothing weakened.
- **`review-pr`** runs the three, each as a separate agent. An agent sees the
  diff, the code at that commit and this doc, but not the author's
  explanation (the PR description, commits, the issue), so it can't simply
  agree with it. The prompt keeps it to those, and the reviewer agent has
  only read tools, so it can't run `gh` or `git` to fetch them. It posts one PR comment with blocking and non-blocking
  findings (a few, past a bar: see `docs/dev/review.md`) and the commit it
  reviewed, and sets the `yo-review` status on that commit. A re-review
  covers only what changed since the last one. The findings are a second
  opinion: the author weighs them, and the maintainer decides.
- **The rules come from the base branch.** `review-pr` runs from a clean
  checkout of the branch the PR targets, never the PR's own branch, because
  the skill and the reviewer agent are loaded from the session's checkout.
  It reads the checklists, the area skills and `AGENTS.md` from the base
  too, so a PR can't be reviewed by its own edited reviewers. The code and
  this doc are read as the PR changes them.

`yo-review` records that review ran on that commit, so its state is always
`success`, and its description gives the counts of findings. It doesn't
prove the blocking findings were dealt with, and anyone who can run the
skill can set it. Checking the findings before merging stays the
maintainer's job. The rules for a review, for any harness, are in
`docs/dev/review.md`.

They focus on yo's own rules. General correctness is the built-in
`/code-review`'s job.

### Tuning the review skills

`tune-review-skills` runs at the end of a phase, or after a miss. It looks at
bugs found after merging that review missed, findings dismissed as wrong, and
changes to this doc since the last tuning, and proposes edits to the skills
as a PR.

- **Example cases for the reviewers.** Each review skill has planted-bad
  diffs it must flag and known-good diffs it must pass, as plain files beside
  the skill (`cases/`). They aren't a test suite: nothing runs them on every
  PR. `tune-review-skills` runs them once, on the skills it edits, because a
  reworded prompt can stop catching something without the diff showing it.
  Its PR reports the result. Every miss adds a case, and an edit lands only
  if every case still holds. When a case runs, the reviewer gets the rules
  without the cases, so it can't read the answer.
- **Misses are issues** labeled `review-miss`, and each tuning is logged in
  `docs/dev/review-tuning.md`, where the next one starts.
- **Only the maintainer can loosen a gate.** An edit that weakens a check,
  removes an example case (`cases/`), or relaxes a lint or `cargo-deny` rule needs the
  maintainer's explicit approval in that PR. Agents don't lower the bar
  they're measured against.

## Open questions

These stay open. Nothing in the design depends on how they're answered.

Answered by phase 6's research (#194; see
[the app, planned](#the-app-planned-phase-6)):

- **Approvals in yo's UI:** yes, from the app only, through each harness's
  `PermissionRequest` hook, which asks the app over its socket while it
  runs, for every harness and runner (Codex's background sessions too: the
  hook runs in its app-server threads). Allow or deny once, never a rule.
- **An MCP server:** yes, `yo mcp`, a stdio server in `yo` over `yo-local`,
  as phase 6's last step. It never answers approvals.
- **Does the app need the daemon?** No. The daemon moves to phase 7, and
  the app reaches the yo API through `yo-client` over a pipe to a `yo _api`
  it starts.

Answered by phase 5's research (#156; see
[background sessions](#background-sessions)):

- **ACP v1 or v2:** neither, for phase 5, which doesn't use ACP. For a
  harness run over ACP later: v1, with its stable `session/list`,
  `session/resume` and `session/close`, until v2 leaves preview (it entered
  it on 2026-11-20).
- **Sharing a live session** with the harness's own TUI: both harnesses do
  it, natively. Claude's `claude attach` is the live background session,
  and Codex's app-server shares a running thread with every client,
  `codex --remote` among them. Through an ACP adapter, neither does.
- **Approvals in yo's UI:** not in phase 5. A background session that needs
  you is shown and notified as one in a tab is, and `yo NAME` opens it in
  its TUI to answer there. Claude's background sessions can only be
  answered that way, and answering Codex's alone (its server would allow
  it) would make the two harnesses differ. Phase 6 can ask again, for the
  app.
- **The relay inside ACP:** moot. A plain `claude -p` has `ListAgents` and
  `SendMessage`, and the relay is one per message.
- **A background Codex session's "needs you":** Codex's `PermissionRequest`
  hook runs inside an app-server thread (step 3, #166), so it works as in a
  tab, with no daemon.
- **The relay's inbox** (step 5, #178): `yo-inbox`, a `claude -p` yo starts
  detached, with no tools, whose `UserPromptSubmit` hook records each
  message as an event and blocks it, so no turn runs. The relay's message
  names it for replies. A `claude --bg` one is stopped after an idle hour.
  See [seeing messages, and the inbox](#seeing-messages-and-the-inbox).

Still open:


- **Codex's app-server is experimental**, and so is much of its protocol
  (`experimentalApi`). The background runner uses as little of it as it
  can (`thread/start`, `turn/start`, `turn/interrupt`, `thread/resume`),
  and checks the server's version.
- **The relay's reach:** whether cross-machine messages to sessions that
  aren't connected over Remote Control are useful enough to need anything
  more, and how replies with no reply address show up. The inbox is
  reached from this machine only unless it's connected to Remote Control
  (not tried).
- **Messages between Codex sessions:** Codex 0.172.0's
  `agent_message_board` and `wake_on_agent_messages` are under development.
  Look again when they're stable.
- **The hub:** self-hosted, on a home machine, or hosted. Phase 7.
- **Codex's prompt while a hook runs:** whether Codex 0.172.0 shows its
  approval prompt while a `PermissionRequest` hook is still running. If not,
  the app can't answer Codex in a tab (phase 6's approvals step checks
  first).
- **Claude's channels:** a channel could deliver messages without typing
  and relay prompts. Looked at again when they leave research preview.
