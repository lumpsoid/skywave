# Decisions

Each entry: decision, reason, and what is deferred. MVP scope unless noted.

## D1. Rust everywhere except the Android head
`proto`, `skywaved`, `core`, `core-ffi`, `tui` are Rust. The Android head is
Kotlin and talks to the core through UniFFI.
**Why:** one implementation of sync, storage, and protocol logic.
**Superseded by D28:** the Kotlin head is gone; every head is Rust or a
Flutter head over a Rust hub.

## D2. Heads only render
All logic lives in `core`. The TUI is a head like any other and gets no
shortcuts around `dispatch` / `subscribe`.
**Amended by D72:** the rule stands, but "`core`" is now the Rust crates
under the heads (`skywave-replica`, `skywave-present`, `skywave-pages`), and the
GUI reaches them through page controllers. Only the TUI keeps `dispatch` /
`subscribe`, until it is ported.

## D3. Agent-agnostic
No type, message, or API outside the agent adapter names a concrete agent
(`AgentWorking`, not `ClaudeWorking`). Claude Code is the first adapter,
driven via its stream-json CLI mode.
**Why:** the adapter isolates the agent's protocol; swapping or adding agents
touches only `skywaved`.

## D4. Own wire protocol
Clients never see the agent's native protocol. `skywaved` translates it into
`proto` events.

## D5. One server, one account, many devices
Every device is a full view of the same data.
- Approvals: first answer wins; others receive `ApprovalResolved { by: DeviceId }`.
- Drafts are per-device.
- Read marks (what this device has seen of each session, behind the unread
  counts and the "new" divider) are per-device too and never synced.
**Deferred:** multiple servers per client.

## D6. Full local replica on every client
Not platform-specific.
- **Synced** means metadata synced. Blobs (tool outputs, file contents, logs)
  are fetched separately.
- Blob policy knob: `Eager` (download alongside metadata) or `OnDemand`
  (download on explicit user intent).
- Retention: forever; user can delete sessions locally (they stay on the server).
  Superseded by D62 for delete: a deleted session is erased on the server.
  Archive stays a flag.
**Deferred:** retention policies, storage limits.

## D7. Reconnect and resend
On link loss: reconnect with backoff, resume pull from last `seq`, resend
queued commands. Client-generated command ids make resend idempotent.

## D8. Approvals wait indefinitely while the agent session lives
The agent stays blocked until any device answers. A daemon restart cancels
the approvals still pending (`ApprovalCancelled { reason: "daemon
restarted" }`): the agent's request lives only in its process, over stdio,
and `--resume` restores the history, not an in-flight turn
(docs/agents/claude-code.md §5).
**Deferred:** configurable timeout / auto-deny / pre-approved tool list.
**Deferred:** an agent host process that survives `skywaved` restarts, the
only way to keep a pending approval across one.

## D9. Identity: mTLS with a server-owned CA
- `skywaved` creates its CA and server certificate on first run.
- Pairing: `skywaved pair` prints a one-time code and the server cert
  fingerprint (text + QR). The device generates its keypair locally, sends a
  CSR with the code, receives a signed device certificate, and pins the
  server certificate.
- Every connection is checked against the CA **and** the device registry,
  so revocation works.
- Android MVP: device key in app-private storage.
  **Deferred:** Keystore-backed signer via an FFI callback; the core's
  `Identity` abstraction must allow it.

## D10. Admin via daemon subcommands
Pairing and device management are `skywaved` subcommands, not head features:
`skywaved pair`, `skywaved devices list`, `skywaved devices revoke <id>`.

## D11. Risk focus is the link
The agent side on the server is not a major risk. Engineering effort goes
into the client–server link: jitter, low bandwidth, drops.

## D12. One global event log per server
A single monotonic `seq` across all sessions; each event carries its
`session_id`. A device keeps one cursor and one long-poll.
**Why:** one account per server (D5), so a global log costs nothing, and
sessions created on another device arrive through the same stream.
Seqs are contiguous (single writer), so an event batch carries its first seq
once (`from`) and events carry no seq on the wire.
**Status:** provisional — chosen until real usage shows we need something else.

## D13. MVP = `skywaved` + `skywave-core` + `skywave-tui`
The Android head is the first post-MVP milestone. The core is designed for it
from day one (D2), but no Kotlin ships in the MVP.

## D14. Sessions run in a server directory under configured roots
`CreateSession` names a working directory on the server. `skywaved` rejects
paths outside the `roots` list in its config.

## D15. Long-poll over HTTPS for the MVP
`GET /v1/events?after=&wait=` returns a batch or times out empty. Survives
proxies and the worst links; SSE/QUIC can replace it behind `Transport`.

## D16. UniFFI in proc-macro mode; mirror types live in `skywave-core-ffi`
No UDL file. `skywave-core-ffi` declares its own `#[uniffi::Record]` /
`#[uniffi::Enum]` / `#[uniffi::Object]` mirrors of `Action`, `ViewState` and
friends, with `From` / `TryFrom` conversions to and from the core types.
`skywave-core` never depends on `uniffi`.
Type mapping across the boundary:
- ids (`SessionId`, `ApprovalId`, command ids, ...) → `String`
- `Seq` → `u64`
- `Duration` → millis (`u64`)
- `DateTime<Utc>` → unix-epoch millis (`i64`)
- `PathBuf` → `String`
- draft cursor (code points in core) → `cursor_utf16` (`u64`, UTF-16 code
  units, what Kotlin `TextRange` indexes), converted against the draft
  text both ways; a unit offset inside a surrogate pair rounds down, past
  the end clamps. The core and the TUI keep counting code points.

No `Instant` crosses the boundary: a monotonic instant can only be shown as
wall time by reading a clock at conversion, which makes every snapshot of
the same value differ, and `CLOCK_MONOTONIC` stops while Android sleeps. A
view field that is a moment holds a `DateTime<Utc>` fixed when the core
learned of it (e.g. `Link::Reconnecting { retry_at, offline_since }`), and a
head counts against its own wall clock from there.

Mirrors are plain data. If a head would need logic to render something
(formatting, counting, deciding visibility), that logic goes into core's
`ViewState`, not into the mirror or Kotlin (D2).
**Why:** keeps the core free of FFI concerns and its types idiomatic Rust; the
conversion layer is the one place the boundary is visible.
**Superseded by D28:** `skywave-core-ffi` is removed. The rules about
`Instant` and plain-data mirrors still describe how the hub maps for Dart.
**Amended by D72:** for the GUI, logic a mirror would need goes into the
page controller's screen, not into `ViewState`.

## D17. One core per process, pushed to Kotlin as a `StateFlow`
- The Android `Application` opens and owns the single `SkywaveCore` for the
  process lifetime; activities and view models never open their own.
- `ViewState` reaches Kotlin through a Kotlin-implemented callback interface
  passed to `subscribe`. The core owns one delivery thread
  (`skywave-deliver`) that renders the latest snapshot and runs every
  listener, one at a time; `dispatch` only persists the action and returns,
  so a busy catch-up never holds the IO coroutine that consumes actions
  behind snapshot conversions. The listener must not block: it only hands
  the snapshot to a `MutableStateFlow`, which is thread-safe and conflates
  (the core may already skip snapshots, so conflation loses nothing).
- The device name is passed at open (`EngineConfig::device_name`):
  `Settings.Global.DEVICE_NAME` if set, else `Build.MODEL`. The core's
  host-name default is meaningless on Android.
**Superseded by D28** for the Kotlin parts. One core per process still
holds (D25, D27).

## D18. Kotlin + Jetpack Compose, Material 3, single Activity
- Navigation is driven by `ViewState.screen`: the core owns the route, the
  Activity renders whatever screen it is told. System back maps to
  `Action::Navigate`; no Jetpack Navigation graph.
- Manual dependency injection (the `Application` holds the core and its
  repository). Hilt/Dagger only if a later task shows a clear need.
**Why:** a second source of navigation truth in the head would violate D2.
**Superseded by D28.**

## D19. Android build: minSdk 26, arm64-v8a + x86_64, cargo-ndk from Gradle
- `minSdk` 26; `compileSdk` / `targetSdk` the current stable SDK.
- ABIs: `arm64-v8a` (devices) and `x86_64` (emulator). No 32-bit ABIs.
- Gradle runs `cargo-ndk` to build `skywave-core-ffi` into `jniLibs`.
- Kotlin bindings are generated at build time by the crate's own
  `uniffi-bindgen` binary (version-locked to the crate's `uniffi`), never
  checked in.
**Deferred:** armeabi-v7a / x86, if a real device needs them.
**Superseded by D28:** the Flutter head builds through cargokit (D26).

## D20. QR scanning without Google Play Services
Pairing scans the `skywaved pair` QR (D9) with `zxing-android-embedded`
(ZXing core plus its own camera handling). No ML Kit / Play Services
dependency.
**Why:** works on de-Googled devices and emulators; one small dependency.
CameraX + ZXing core stays the fallback if the embedded library's camera
handling proves inadequate.
**Superseded by D28, then restored:** the Flutter head scans with the same
library, launched from `MainActivity` over the `io.github.lumpsoid.skywave/scan`
method channel; the scanned text goes to the hub as `PairingIntent::Scanned`.

## D21. Background: suspend on stop, resume on start
The head calls `suspend()` when the app goes to the background
(`ProcessLifecycleOwner` `ON_STOP`) and `resume()` on `ON_START`. Actions
taken while suspended still persist and queue (D7).
**Resolved (A15, 2026-10-30): both.** One owner (`CoreAwake`) decides:
the link runs while any holder needs it (the visible app, a catch-up, the
service) and the core is suspended once none does.
- By default, a periodic WorkManager catch-up every 15 minutes (the
  minimum) with a network constraint, scheduled once paired: it resumes
  the core, waits up to 60 s for `Online` reached after the resume (or
  `Unpaired`/`Rejected`), gives the approval notifier 2 s to post, and lets
  go. A timeout is not retried: the next period is the retry.
- Opt-in "Stay connected" in Settings, a head-local preference (no rule in
  it, so not in `SettingsView`; D2): a foreground service of type
  `specialUse` (API 34+; `dataSync` is capped at 6 h a day on API 35+ and
  does not describe a standing connection) that holds the link up so
  alerts arrive within seconds, with an ongoing low-importance
  "Connection" notification. Started only from the foreground (the toggle,
  or the app coming to the foreground with it on); not restarted on boot.
- No wakelocks beyond WorkManager's and no polling in Kotlin: the core's
  long-poll is the only traffic. The core still decides which approvals
  are new; the notifier posts one notification per approval.
**Superseded by D28** for the Kotlin implementation. The hub's
suspend-on-leave follows the first paragraph; the A15 design above is the
reference for the Flutter head's deferred background work (D24).
**Flutter head (2026-11-05):** the opt-in "Stay connected" is back, on
Android only (the settings screen gets no switch elsewhere).
- The hub owns the preference, in `<app support>/skywave-gui.json` beside
  the core's data dir, so a replica reset keeps it. It is head-local: not
  in the core, not in `SettingsView`, not in `SharedPreferences`.
  (Since D72 it is a row of the replica's `settings` table, owned by
  `skywave_pages::preferences`; a reset still keeps it.)
- The hub's `Awake` has two holders, `Visible` and `Service`. `Service` is
  set only by Kotlin's report that `startForeground` succeeded, and cleared
  by its report that the service stopped or was refused; the preference
  itself never holds the link. Switched off, the service holds it until
  that report.
- The service (`StayConnectedService`, `specialUse`) is `START_NOT_STICKY`
  and started only from the foreground: on the toggle, on
  `AppForegrounded` and on each boot (since D72, with `Booted`).
  Starting a running service re-reports
  `running`, which a fresh head (after a hub failure) needs.
- The Flutter engine is app-owned (`FlutterEngineCache`), so the hub keeps
  running once the Activity is gone. The `start`/`stop` channel is bound
  with the engine, not per Activity, so the hub can stop the service with
  no Activity.
- A hub failure off screen with the service holding the link restarts the
  hub once without the user; a second one before the app is back on
  screen stops the service and notifies "Skywave stopped". The service
  never runs over a closed core for long, and a panic that repeats does
  not loop in the background.
- Doze needs no battery-optimisation exemption, so the app asks for none.
  Probed 2026-11-05 on a OnePlus 6 (Android 14, AOSP-based ROM) over Wi-Fi,
  forced into deep idle with the screen off and unplugged, toggle on, no
  exemption. The long-poll kept cycling every ~30 s, and an approval
  notified within ~4 s. The client also noticed a no-RST black-holed flow in
  deep idle and reconnected; after the flow came back, an approval notified
  within 0.1 s of being raised, with the screen still off.
- Still deferred: the WorkManager catch-up.

## D22. Android device key in app-private `filesDir`
MVP per D9: the core's data dir, including the device key, lives under
`Context.filesDir`, which only the app can read.
**Deferred (A19):** Keystore-backed signer via an FFI callback.
**Superseded by D28:** the Flutter head keeps the key in its application
support dir, also app-private (D25); A19 still applies to it.

## D23. Head-side presentation and policies live in `skywave-present`
What a head decides beyond `ViewState` (timeline sections and which item is
selectable or discardable, neutral wording for bytes, durations, failures
and rejections, UTF-16 cursor conversion, the filter agent content goes
through before it is shown (control characters dropped, bidi controls
escaped visibly so an approval reads as what will run), and the
clock-free policies:
draft debounce, read marks, approval alerts, prompt history, the workdir
picker, timeline search, the downloads expanded items need) lives in one crate above `skywave-core`. The TUI and the
Flutter hub both import it; each keeps only what is purely UI (key maps,
key hints, geometry, colours).
- Policies never read the clock: they take `Instant` and return the actions
  due plus their next wake-up, so they test without timers.
- It has no rinf and no UI framework. The TUI is the proof: if the GUI
  needed something the TUI could not use, it would have leaked.
- D16's rule ("logic goes into core's `ViewState`, not into the mirror")
  is about the FFI mirror gaining logic, and still holds there. Present is
  a separate crate, so the spirit holds: one Rust owner per rule.
**Why:** reimplementing in Dart would make another copy after the TUI, and
break "heads only render" (D2). The hub must stay pure mapping,
so it cannot own the logic either. Core's `ViewState` is the wrong home for
head wording ("press d").
**Amended by D72:** present stays the pure rules crate both heads share. In
the GUI the page controllers and concepts of `skywave-pages` run its
policies and hold their state, not the hub.

## D24. Flutter head over rinf; Flutter only renders
The GUI head (`gui/`) is Flutter, bridged to Rust by rinf 8.11. Its Rust
side, `hub`, owns the head's state and does the mapping; Dart holds one
holder per signal and performs platform effects with one plugin call each.
- **Intents:** one `GuiIntent` DartSignal enum. rinf orders signals only
  within a type, and order matters: an edit before the `Back` that saves
  it, a typed query before the step through it.
- **Timeline:** sent as a `Snapshot`, then `Upserted`/`Removed` diffs keyed
  by item (`s:<seq>`, `p:<command id>`). The core pushes the whole
  `ViewState` on every change; resending a long timeline per keystroke
  would rebuild all of it in Dart.
- **Dispatch:** one dedicated thread takes actions from a FIFO queue.
  `dispatch` blocks on SQLite, so it cannot run on the hub task, and
  `spawn_blocking` would not keep the order the policies rely on (a draft
  saved before the send that follows it).
- Leaving the app is reported, not decided: Dart sends
  `AppBackgrounded`/`AppForegrounded`, and the hub suspends and resumes the
  core on Android and iOS only.
**Why:** one owner per rule (D2, D23) and a bridge thin enough to read;
rinf's message passing keeps Rust's state off the Dart side.
**Deferred:** A15's periodic background catch-up on Android,
notifications while suspended and deep links. "Stay connected" returned on
Android (D21). QR scanning
returned on Android (D20).
**Replaced by D72:** the hub that owns the head's state, the
one `GuiIntent` enum, the timeline diffs, the dispatch thread and a Dart
holder per signal are gone; every page has moved. Flutter over rinf, Dart
that only renders, and leaving the app being reported and not decided all
stay.

## D25. The GUI has its own data dir and pairs as its own device
The hub opens the core in `<application support dir>/skywave`, which Dart
resolves with `path_provider`, and pairs under the host name (desktop) or
platform name (mobile). On desktop too it never shares the TUI's data.
**Why:** two processes driving one replica is outside D17 (one core per
process): two engines would race on the cursor and the outbox. Separate
devices is what the server already models (D5). On Android the app id is
`io.github.lumpsoid.skywave`.

## D26. GUI platforms: Linux and Android verified, Apple and Windows scaffolded, no web
- **Built and run:** Linux desktop and Android.
- **Scaffolded, never built:** macOS, iOS, Windows. Their platform folders,
  cargokit wiring, entitlements, local-network usage string and
  notification setup are in place, but no toolchain was at hand, so nothing
  says they build.
- **Web: not supported.** `skywave-core` cannot target wasm32: it needs
  tokio's multi-threaded runtime, `std::thread`, TCP sockets, bundled
  SQLite (C), `std::time::Instant` (panics on wasm32), and ring and
  getrandom built without their wasm backends. A web head would need a fetch- or WebSocket-based `Transport`,
  IndexedDB or OPFS storage, and no threads: its own project. `gui/` has no
  `web/` folder, so nothing suggests support that is not there.

## D27. A hot restart reopens the core, one at a time
rinf 8.11 reruns the whole Rust `main` on a Flutter hot restart, while the
old runtime is still shutting down. The hub closes the core on
`dart_shutdown`, and a process-wide `CORE_SLOT` lock makes the new
runtime's open wait until the old core has closed.
**Why:** D17 allows one core per process; two engines on one data dir
would race. Reopening costs a cold start from the replica, which is the
normal path anyway. Within one runtime, a rebuilt widget tree starts whole:
each page's `Open` asks for its screen, and Dart's `RouteStack` outlives the
tree (since D72; `AppReady` resent everything before).

## D28. Flutter is the only Android head; the Kotlin head is removed
`android/` (Kotlin, Compose) and `skywave-core-ffi` (its UniFFI bindings)
are deleted, with the `release-android` profile and the `uniffi`
dependency. The Flutter head (`gui/`, `io.github.lumpsoid.skywave`) is the Android
app. The acceptance rig in `scripts/android-acceptance/` targets it.
**Why:** two Android heads meant every head-facing change landed twice, and
the Kotlin one kept its own presentation outside `skywave-present` (D23).
One head over the shared hub keeps one owner per rule (D2).
**Lost until the Flutter head gains them (D24's deferred list):** periodic
catch-up in the background (D21), approval notifications while suspended
and `skywave://pair` links. QR scanning (D20) and "Stay connected" (D21)
are back. Git history keeps the Kotlin implementation as a reference.

## D29. Session contexts: sequential, stamped by the server
A Skywave session owns an ordered list of contexts, each its own agent
conversation with its own resume handle. Contexts are sequential: one is
current and at most one agent process runs. `ClearContext` starts a new,
empty context; `SwitchContext` makes an earlier one current again; the
supervisor treats either as a restart of the agent in that context. The
server stamps every event with the context it belongs to (`Event.context`)
when it logs it, so clients draw dividers, list contexts and filter the
timeline from the stamp, never from position. A session's first context has
the session's id, for new sessions and migrated ones alike. The id of a
later context is chosen by the client that clears, so an offline device can
address it (a message queued after the clear names it) before the server
answers. Names are two random words carried in the log: the server names the
first context in `SessionCreated`, the clearing client names the rest; a
blank name is replaced, never refused, because a refusal would cascade into a
`ContextChanged` refusal of the message the same device queued next.
"New context" always creates one, even when the current context is empty;
clients disable it while the current context has no message, and the picker
hides empty contexts other than the current one.
Grants (rules the agent was granted) are session-scoped and kept apart from
the per-context resume handle: rules are documented as granted for the
Skywave session, and clients list them session-wide.
**Why:** sequential contexts keep one agent per session and one ordering
owner (the log); stamping at append time keeps the fold trivial and correct
across switches (an `Interrupt` accepted after a switch but before the old
turn ended is stamped with the old turn's context).
**Lost on upgrade:** rules granted before the upgrade, since an opaque
handle cannot be split by a migration (alpha stance). Known consequence:
`SessionView::rules` folds from the log's `ApprovalResolved { rule }`, so
clients keep listing pre-upgrade rules the agent no longer has until they
are granted again. Pre-upgrade sessions have one context named "start".
**Rejected:** server-assigned context numbers (an offline device could not
address the new context); names derived from the id (locks the word lists
forever); reusing an empty current context (would need a fake event or a
cascading rejection).

## D30. Moving a context: one command, two events, only the last names it
`MoveContext { session_id, context, name }` continues a context of the
session that has a conversation and is not current as a new session in the
source's stored workdir. The server mints the new session's id (a create's
id is the device's, D68) and logs, in one transaction,
`SessionCreated { workdir, context_name: name, from:
Some(ContextRef { session, context }) }` in the new session (stamped with
its first context, naming no command), then `ContextMoved { to, by }` in the
source (stamped with the moved context, naming the command, at its
`Accepted { seq }`). The moved context stays in the source, never current
or started again (`SwitchContext` to it is `ContextMoved`); the new
session's first context records it as its `origin` and forks its
conversation on first start.
**Why two events:** clients fold each session from its own events only, so
both sessions need one. **Why only the last names the command:** the
settling rule is "the event naming the command is at its `Accepted` seq".
With exactly one such event and it the last the command appends, a device
that settles from the log already has the earlier `SessionCreated`, since
batches are contiguous. So "every accepted command logs exactly one event"
becomes "exactly one event naming it, the last it appends";
`logged_by_command` is per event (`SessionCreated` with a `from` is the
daemon's).
**Rejected:** both events naming the command (a pull split between them
would settle at the first seq while the source does not yet show the
move); the command id on `SessionCreated` with `ContextMoved` logged by the
daemon after (settles before the source shows the move); one event with
derivation across sessions (clients would fold a session from another's
events); `CreateSession { workdir, from }` (another command's validation
and events).
**Moving the current context** (decided 2026-11-01): the server refuses it
(`ContextCurrent`). A client sends `ClearContext` then `MoveContext`, so the
source goes on in a fresh empty context as after "New context"; switching
back to the previous context instead was rejected.
**Not carried:** the new session starts with the agent's defaults for
mode, model and effort (carrying them is deferred), and with no grants
(D29: grants belong to one session, never shared).
**Blocked on a client** while that device has unsent or unpulled
`SendMessage`s to the context: the clear right behind them would interrupt
the turn they start, and the fork would carry an interrupted answer.
**Deferred:** copying a context into a new session (it would reuse
`SessionCreated { from }`, `origin` and the fork, add a sibling
`ContextCopied { to, by }`, and must fork eagerly or snapshot: a claude
handle is a session id, not a point in time, so a lazily forked copy would
include the source's later turns); carrying grants, mode, model or effort;
showing the origin's history inline in the new session; naming the new
session after the source; a client-chosen id for the new session, so an
offline device could open it before the server answers; an agent
capability that lets clients hide the move for agents that cannot fork
(today such an adapter fails `start` with `AgentError::Start`); moving
into an existing session or merging; moving a new session's first context
again before it has had a turn (`NoConversation`); a different workdir for
the new session (blocked: resuming from another cwd is untested); and a
reason in the core for why a context cannot move, so heads can tell "the
agent never ran in it" from "a message of yours is on its way".

## D31. Background work: level sets, per-task stop, best-effort schedules
The agent's work outside a turn reaches the log as two whole-set events per
session: `BackgroundTasksChanged { tasks }` and `SchedulesChanged
{ schedules }`. Both are agent-agnostic (D3: `TaskKind` is `Shell`,
`Subagent`, `Other`; a schedule's `when` is the agent's own words, never
parsed). The last event wins, server and clients fold them with the one rule
`AgentWork::apply`. Neither is notable or activity. `Exited` and `recover()`
empty both sets, durable schedules too.
**Why whole sets:** a missed event cannot wedge a set, since the next one
replaces it and process exit empties it. **Rejected:** edge events
(`TaskStarted` / `TaskEnded`: a lost end leaves a task live forever, and the
keep-alive with it), and one combined event (a schedule change would restate
the tasks, and the two come from different CLI signals at different times).
**Bounds:** `TASKS_MAX` 32, `SCHEDULES_MAX` 16, the first N kept; an id over
`TASK_ID_MAX_CHARS` is dropped, not cut (a cut id names another task). The
keep-alive counts the uncut set, so a bound never lets the agent idle out
under live work. **Rejected:** keeping durable schedules across `Exited`
(nothing would clear them).
**Stopping a task.** `StopTask { session_id, task }` is validated against the
server's fold (`UnknownTask`) and logs `TaskStopRequested`. It never starts
an agent: with none running it is refused ("agent not running",
`TaskStopRefused`). Success is settled only by the level (the task leaves the
set); **rejected:** a `TaskStopped` ack, which would be a second truth. Every
stop the agent is asked gets exactly one answer, so the supervisor's FIFO of
asks stays aligned with the adapter's answers; stops left over at exit are
dropped. A refusal is `TaskStopRefused { answers }`.
**Schedules are information only** (user decision, 2026-11-01): they do not
keep the agent alive, have no limit, and Skywave cannot cancel one; the agent
ends one when asked. The CLI offers no way, and a stop only **pauses** a
loop: session-only jobs come back after `--resume`. So stopping the agent
(Stop agent, new context, switch, move of the current context) asks for
confirmation in both heads whenever non-ambient tasks run or a schedule
exists, with the shared `skywave-present::format::stop_warning`, which says
background tasks end and loops are paused, not ended. The work shows in a place
the user opens, and the session reads as working while any exists (D51).
**Subagents.** A subagent's own messages are dropped from the main timeline.
A background subagent's approval stays open past the main turn, tied to its
task, and is cancelled when the task leaves the set.
**`perTaskStopAffordance`.** The adapter declares it in `initialize`: an
interrupt then aborts the turn and spares background agents, instead of the
CLI killing them. It is a promise that the consumer can stop a task on its
own, true because both heads render a per-task stop.
**Deferred:**
- cancelling a schedule from Skywave by any means (revisit only if a CLI adds
  a control request);
- ~~an always-on indicator~~ done as the working badge (D51);
- ~~a subagent transcript view~~ done, read side only (D34); writing to a
  subagent is deferred there too;
- task output (`output_file`, `summary`, `usage`);
- backgrounding a foreground task (`background_tasks` control request,
  Ctrl+B);
- durable schedules across sessions (listing them while no agent runs;
  reading `.claude/scheduled_tasks.json` would break D3), moot while the CLI
  ignores `durable`;
- ~~push/desktop notifications when background work finishes~~ done for
  going idle (D64); errors stay deferred (task b75f0a);
- a per-task stop for tasks inside a subagent beyond what `stop_task` allows;
- waking a stopped agent for a pending durable schedule;
- showing a stop refusal's reason in the heads (core `task_stops` drops a
  refused stop silently; `TaskStopRefused` has no timeline entry);
- GUI sheet polish: the Stop button is not disabled while a stop is pending,
  and the contexts dialog's confirm uses the warning as of when it opened.

## D32. Adopting an outside agent conversation
`CreateSession { workdir, conversation: Some(id) }` creates a session that
continues a conversation the agent had outside Skywave, in `workdir`. The
server logs one `SessionCreated { workdir, from: Some(Agent { conversation
}) }`, followed since D37 by the imported history and the command's own
`ImportFinished` (D37 supersedes "named by the command": the
`SessionCreated` names none, and the command settles at the
`ImportFinished`'s `Accepted { seq }`). The
first context stores `from` as its `origin`: one JSON `SessionOrigin`
column for a move and an adoption alike, so a context cannot continue both.
On that context's first start the supervisor passes
`Conversation::Adopt(id)`; the Claude adapter forks it (`--resume <id>
--fork-session --session-id <new>`), so the outside transcript is never
written. Precedence at a start: the context's own handle (`Resume`), else
its origin (`Fork` for a moved context, `Adopt` for an outside
conversation), else `Fresh`. The own handle stays first, or every restart
would re-fork and lose Skywave's turns; until the copy reports a handle (its first message)
every start adopts again under a new id.
**Why fork, not resume** (confirmed by the user 2026-11-02): a terminal
`claude` may still be running the session, two CLI writers on one
transcript is untested, and nothing tells skywaved whether it is alive. A
fork keeps every stored handle one skywaved minted and reuses the move
path. The cost: the terminal and Skywave diverge, and handing back needs the
fork's id, which nothing shows yet. The fork reads the outside conversation
as saved at fork time.
**Why no existence check:** the log's transaction is synchronous, the
EventLog has no adapter, and the transcript is the CLI's internal storage.
The agent settles it at first start: an unknown id errors each message
(`Errored`) and leaves the session in place for the user to archive. The
server checks only the shape (`BadConversation`: blank, over 128 chars,
whitespace or control characters) and never cuts or rewrites the id. Core
does not check it either: `dispatch` has no failure channel and the GUI
closes its dialog on any accepted dispatch, so a silent drop would lose the
input; a refused id is a failed, discardable pending creation.
**Rejected:** adopt by resume (a nicer hand-back, but concurrent writers and
a server-written, adapter-shaped handle breaking D3: only the adapter knows
a handle's shape); a new `AdoptSession` command (extending `CreateSession`
fits instead: D30 rejected `CreateSession { workdir, from }` for moves
because a move has another command's validation and two events, and
adoption has neither); a second optional field next to `from`, since a
session continues at most one thing, so one `SessionOrigin` enum
(`Context` | `Agent`; `logged_by_command()` is true for `None` only, since
D37).
Both heads adopt by pasting the id (decided by the user 2026-11-02): TUI
`c` then `p` (since D37, `c` opens the conversation picker first), the GUI
dialog's second field (since D37 beside its "Pick a conversation…" sheet). An adopted session's first timeline item is a
divider, `Entry::Adopted`.
**Not carried:** mode, model, effort and grants (as D30). The outside
conversation's cumulative spend shows in the fork's `total_cost_usd`;
per-turn cost is unaffected. An adopted first context that never ran
(cleared before its first message) cannot be moved (`NoConversation`): its
only handle is stored at its agent's first start, and imported history (D37)
is not its agent's work, so the core does not offer the move either
(decided 2026-11-03). Adopting the same conversation again from the picker
continues it in a new session instead.
**Deferred:** showing the outside history and listing adoptable
conversations / picking from a list in a head, both since taken up by
D37; handing a conversation back to the
terminal (showing the fork's CLI id); adopt by resume; checking existence at
command time; adopting into an existing session as a new context; carrying
mode, model, effort or grants; an agent capability that lets clients hide
adoption for agents that cannot fork (today such an adapter must fail
`Adopt` with `AgentError::Start`); migrating old stored `from` events
(alpha: such databases are deleted).

## D33. Messaging a subagent: relay through the main agent
Decided by the user 2026-11-02, from the probe and binary reading in
docs/agents/claude-code.md §3.12. When a user writes to a subagent, the
adapter will send the main agent a user message asking it to forward the
text with its `SendMessage` tool: "the relay". Nothing is implemented yet;
this fixes the route for the subagent transcript feature (D31, deferred).
**Why the relay:** in `-p` mode it is the only way in. The control request
meant for this, `send_task_message`, is a stub in CLI 2.1.310 that answers
`Unsupported control request subtype`. A `user` line with
`parent_tool_use_id` reaches the main agent, not the subagent. The TUI
messages agents through in-process functions no stdin line reaches.
`SendMessage` calls the same functions as the TUI, so delivery is the same:
at the subagent's next tool round, or by resuming it if it finished.
**Costs accepted:** a main turn per message, which waits behind a running
turn; the text passes through the model, which is told to forward it
verbatim; the subagent sees it as the main agent's, not the user's; the
relay exchange shows in the main timeline, so heads should present it as
sent to the subagent.
**Acks**, settled only by what the CLI says: queued by the
`SendMessage` result (`success: true`); delivered only by the resume
`task_started` (same `task_id`, new `run_id`, `prompt` equal to the text).
Mid-run delivery leaves no line on stdout, so such a message stays queued in
the heads, never guessed delivered.
**`send_task_message` is not sent** (user decision): no try-then-fall-back
in the adapter while every known CLI answers `Unsupported`. Each CLI bump
runs `skywave-claude-compat`, which watches that answer; once it changes,
record a fixture and revisit this decision.
**Rejected:** sending `send_task_message` speculatively on every process;
writing a subagent's `pendingMessages` or task state from outside (internal
to the CLI process); the agent-team mailbox route seen in the TUI's submit
path (for teammates, not subagents; not traced).

**Update (D34, 2026-11-02):** the relay is not built. D34 defers messaging a
subagent until the CLI offers a native way in.

## D34. The subagent view: tags, fold-then-filter, logged call endings
Read-only view of a subagent's own transcript (protocol v13). Commits
faa75f2, 974081c, 39d9328, 602ce3a, ffc221e, 191b3ed, 73af6ee carry the
detail.
**Tags.** `AgentMessage.parent` and `ToolCall.parent: Option<CallId>` name
the `Agent` call that started the subagent that produced the event; `None`
is the main agent. A nested subagent chains through its own `Agent` call's
`parent`; there is no depth field. `ToolResult` has no `parent` (user
decision): a result is placed through its call, and a second tag could
disagree with it. `ApprovalRequested` has none either; its call places it.
`BackgroundTask.call` links a subagent's task to its `Agent` call. The v1
tool-event compat decoders are gone (every pre-v12 database was already
undecodable).
**Call endings are logged, never inferred.** `CallsUnanswered { calls }`
says these calls will never get a result. The mapper emits it at turn end
(main and foreground-subagent calls, just before the closing state event),
when a background subagent's task leaves the set, and on agent exit.
`Supervisor::recover` emits it on daemon start for calls a crash left open
(a raw log scan: 46 ms for 20k tool calls in 38k events; it grows with the
whole log, and no index would narrow it). The core marks the named `Running`
calls `NoResult` and no longer sweeps running calls at every
`SessionStateChanged`.
**Why:** the sweep derived an outcome from turn framing, which is wrong once
calls outlive turns (background subagents), and it guessed where the server
knows. One batch event rather than a `ToolResult` with a flag, because a
result claims an answer (preview, lines, output) and an unanswered call has
none. **Rejected:** patching the sweep with "unless its root task is live"
(keeps the guess and adds a second rule that must agree with the server).
**Mapper roots.** An `Agent` call named by any task reported in the process
is kept until exit: a subagent is woken again under the same call, possibly
after it finished inside a turn while its shell kept running. A subagent's
calls are kept until its task leaves the set, not until their result: a
nested subagent's inner `Agent` call is answered "Async agent launched"
before any task names it. An unknown parent becomes `None`, so the event
shows on the main timeline (a bounded failure).
**Adapter.** `task_started` (`local_agent` only) maps task id to `Agent`
call; when that changes a task in the last reported set, the set is reported
again with `call` filled (the level event comes first). Subagent tool names
live in a map `on_result` does not clear. Text in subagent `user` lines
(including a foreground subagent's prompt) and thinking stay dropped; the
prompt shows from the `Agent` call's display.
**Core: fold once, then narrow.** Every timeline item records `parent`. The
main view keeps `parent: None`; a subagent view keeps `parent == Some(call)`
(dividers dropped). **Why:** results, approvals and `CallsUnanswered` mutate
earlier items by index, so filtering events first would orphan them (the
reason `ViewContext` works the same way). `Action::ViewSubagent`; `Back`
steps to the shown call's parent (outer subagent, main, list) with no
navigation stack, since the parent chain is in the data. It lives in the core
because the core owns screens and Back; a head-side stack would be built
twice. With a subagent shown, the `viewing` context filter is skipped.
`ToolView.subagent: SubagentStatus { task, live, steps, last }` sits on
`Agent` rows and heads show it instead of the outcome. Subagent messages are
not notable (no unread bump); a subagent's approval is, since it blocks work,
and shows in every view as "from subagent: ...". Nothing is marked read while
a subagent view is shown. The composer always messages the main agent and
says so.
**Heads.** TUI: `o` opens (timeline row, Background picker), Esc leaves;
per-view state resets while composer, draft, history and read marker
survive. In a subagent view `S` stops that subagent's task, through a confirm
(`S` already meant stop the agent; inside a subagent view it targets the
subagent, and only when it has a live task: a foreground subagent has none
the server will stop, and Interrupt ends it with the turn). GUI: the session
page stays under the subagent page in the Navigator, so the main composer's
text survives; Open on rows and in the background sheet; AppBar trail and
Stop.
**Messaging a subagent is deferred** (user decision 2026-11-02; supersedes
D33's plan to build the relay). Writing to a subagent (a `MessageSubagent`
command, the relay, a subagent composer) waits for a native way in:
`send_task_message` implemented by the CLI (D33: not sent until then) or an
equivalent. Until then the user asks the main agent. **Why:** the relay's
outcome could only be judged by inferring which main turn carried it, and a
probe showed that inference fails. Findings (CLI 2.1.310, details in
docs/agents/claude-code.md §3.12):
- The CLI opens main turns on its own when a background task ends, and a
  user line written just then runs as a separate, later turn. `relay_race`
  wrote the relay with no turn open; the CLI first ran its notification turn
  (no `SendMessage`), then the relay's turn. "The next `result` after
  writing is the line's turn" is false.
- `--replay-user-messages` echoes each stdin `user` line as
  `{"type":"user","isReplay":true,"uuid",...}` right after the `init` of the
  turn that takes it up, before any `assistant` line: a definitive marker of
  the line's turn if a relay is ever revived. Unverified: whether an input
  `uuid` is echoed back. (Since verified, 2026-11-05: it is, and a `uuid`
  alone brings `command_lifecycle` lines naming the line, which the adapter
  now reads for every message; docs/agents/claude-code.md §3.11.)
- This CLI blocks a standalone `sleep 25` in a subagent ("use Monitor"). The
  relay fixtures were re-recorded on 2026-11-05 through `skywave-claude-compat`
  with subagents that sleep in `python3`; both relays still deliver ZEBRA.
- The raw recordings in `/tmp/skywave-race/` are not fixtures; nothing
  replays them. The retired probe `tests/support/probe-subagent-message.py`
  (in git history) regenerates them with `relay_race` / `relay_race_echo`.
**Known debt:**
- GUI: a nested subagent replaces the top page instead of getting a page per
  level (the header signal has no trail call ids); stepping out of a nested
  one animates as a push; the page underneath rebuilds with the subagent's
  rows while the new page animates in, and its scroll position is not kept
  on return.
- `recover`'s open-call scan grows with total tool events (about 1.2 us per
  event; millions of events cost about a second per daemon start). The fix is
  persisting the open set or a high-water mark.
- `ViewSubagent` and `Back` each re-run the session fold (one `view()`'s cost
  per action).
- In the main view a subagent's pending approval shows without its gated call
  (the label says where to look).
- Not covered by fixtures: nested subagents (`spawn_depth` > 1); a foreground
  subagent stopped with a call in flight; a live CLI attaching
  `tool_use_result` to a subagent's result (no recording has one; the
  `sub_tools` path is proven by a synthetic test).
**Deferred:** stopping a foreground subagent on its own (it has a task id and
`stop_task` works on it per §3.13, but `StopTask` is validated against the
level set, which never lists it); moving a foreground subagent to the
background from Skywave (`background_tasks`, see D31); run dividers in the
subagent view ("woken: shell finished", `run_id`s); per-subagent unread
counts and finish notifications; subagent token usage and cost, task output
(`output_file`, `summary`); stopping tasks nested inside a subagent beyond
what `stop_task` does; size caps on subagent transcripts (full sync for now;
tool outputs are already blobbed); showing a subagent's thinking.

## D35. Shell commands from devices: a one-shot runner beside the agent
A device runs a command with the server's shell in a session's workdir
(protocol v14, architecture.md "Protocol" and "Server"). The daemon's shell runner
(`crates/skywaved/src/shell.rs`) runs it; `[shell] enabled` turns it on.
**Security.** With `enabled`, any paired device can run arbitrary commands
as the daemon's user, and the session roots (D14) do not confine `cd`. That
is no wider than an agent in bypass mode, but it is explicit, so it is off by
default.
**One-shot, not a PTY.** Each run is `sh -c` with no terminal: output is
collected, previewed and kept as a blob. A live terminal would make the UI
wait on the network for every keystroke, the one thing this product avoids.
Only the cwd carries over between runs (written by the wrapper's `pwd -P` to
fd 3); `exit` or `exec` in the command skips it and the session keeps the
cwd before. The command is never parsed: it goes to the shell verbatim.
**Unconditional by default, an explicit toggle otherwise.** A run's `when`
(`Always`, `OnSuccess` "if ok", `OnFailure` "if failed") is a field, never
shell syntax, matched against the session's last status like `$?`: the
newest finished run that was not skipped, from any device (`Exited 0` is
success; a non-zero exit, a signal, `Stopped`, `Lost` and `NotStarted` are
failures; no run yet is success). A run that does not match is `Skipped`
and leaves the status alone. There is no implicit safety: a simple system
whose rules the operator can picture beats a smart one. Two devices
interleaving see each other's runs as "previous", as two people sharing one
terminal would; a guaranteed chain is one command (`cd build && rm -rf
out`). "Newest" is by finish, not request: a queued run stopped while an
earlier one runs finishes first. **Rejected:** an implicit `after` chain the
core fills in from the device's previous run (definitive, but unpredictable
to the operator, and it needed cascading discards when a link failed).
**At most once.** `ShellStarted` is logged before the spawn; on start the
runner settles a started, unfinished run as `Lost` (a crash between the
event and the spawn reads the same: never a second run), finishes one with
a stop as `Stopped`, and queues the rest again. No cursor is persisted: the
log's runs and head, read in one transaction, are the starting point. A
spawn that fails after `ShellStarted` is `NotStarted { reason }` with
`started_at` set, since a start was logged.
**A run ends at the shell's exit, and takes its group with it.** Waiting for
the output's EOF would hang on any `cmd &` that keeps the pipe. So the shell
leads its own session (`setsid`: no controlling terminal, so `ssh`, `sudo`
or `git` prompts that open `/dev/tty` fail instead of hanging the run), and
when it exits (or a stop arrives) the runner SIGTERMs its group, SIGKILLs
what is left after the grace (5 s), takes what the pipe already holds
without waiting for EOF, and logs `ShellFinished`. Nothing in the group
outlives the run. A process that left the group (`setsid`, a daemonizing
tool) survives it and is not waited for: the run does not stall on it, and
it is not killed. Shutdown kills every running group and logs nothing, so
the next start settles them `Lost`, after a crash or a clean stop alike.
**Settled even when disabled.** The runner always starts; disabled, it
settles what an earlier enabled daemon left (`Lost`, `Stopped`, and
`NotStarted { "shell disabled" }` for queued runs) and ends. Otherwise every
device would show those runs queued or running forever.
**Progress backs off.** `ShellOutput` is logged at 2 s, 5 s, 10 s and 30 s
after the start, then less and less often (D39), and only when there is new
output. Each one is kept in the log and copied to every device forever; a
2 s tick would be 1800 events an hour on exactly the links this product is
for.
**The agent never sees runs.** The supervisor ignores shell events, so a run
neither reaches the agent nor disturbs its turn, and runs go on across
`StopSession`, context changes and idle shutdowns. Agent-agnostic (D3): the
CLI's own `bash_command` input is not used, and the runner is a sibling of
the supervisor, not part of it.
**Deferred:** per-run timeouts and a concurrency cap across sessions.

## D36. Reading a session's workdir: read-only, confined, on by default
A device sees a session's git changes, lists its workdir and reads its files (protocol v15,
architecture.md "Protocol" and "Server"; `crates/skywaved/src/workdir.rs`).
A request names a session, never a raw server path, so a device reads only
workdirs sessions run in.
**Security.** Any paired device can read any file under a session's
workdir, `.env` included. That is no wider than what the agent there can
already read for it, and narrower than the shell runner (D35), so it is
**on by default with no config switch**.
**Confined to the canonical workdir.** The stored workdir must still
canonicalise to itself under the roots, else the answer is `WorkdirGone`. A
requested path must be relative, must not climb out with `..` (decided
lexically, so an escape is `NotAllowed` even when its target is missing),
and must canonicalise under the canonical workdir, so a symlink inside that
leads out is `NotAllowed`. Answers name the canonical path. A file is opened
only if it is a regular file: a FIFO read would block forever while holding
the workdir lock. The git changes view (next) never follows an untracked
symlink: its "diff" is the link text, as git shows a tracked one, so
`x -> ~/.ssh/id_ed25519` cannot publish a file outside the workdir.
**The check-then-open race is accepted.** Canonicalising and opening are not
atomic: whoever can write the workdir can swap a symlink between them. That
is the agent, which can already read the target itself, so the race is
written down, not defended. (The open is non-blocking and the opened handle
is checked to be a regular file again, so a FIFO swapped in is still
refused.)
**One snapshot at a time, with one deadline.** Reads run on their own
database connection behind a mutex, never the API's. An outer timeout only
drops the request's future, not its blocking work, so each request carries
a deadline from its handler's start: a request that gets the lock past it
does nothing, and work in progress stops at it. Otherwise N presses of
refresh would run N snapshots back to back. Each git child leads its own
process group, SIGKILLed at the deadline, so a filter's own children die
too; the changes answer is then `Failed { "timed out" }`, a 200 like every
other way git can fail, rather than list and file's 503.
**Repository config cannot run code through the changes view.** It runs
the `git` CLI (what the user's own tooling sees, honouring `.gitignore`,
attributes and `safe.directory`), and a repository's config is the agent's
to write. So every call sets `core.fsmonitor=false` and passes
`--no-ext-diff --no-textconv`, and there is no pager. Submodules are
always shown `--submodule=short` (and `diff.submodule=short`): the repo's
`diff.submodule=diff` makes git run an inner diff inside the submodule
without `--no-ext-diff`, so the submodule's own `diff.<driver>.command`
would run. `--no-ext-diff` and
friends do not cover filter drivers: `git diff HEAD` runs a driver's
`clean` on every stat-dirty file. Before the first diff, `git config
--show-scope --get-regexp '^filter\.'` (a config read runs nothing) lists
them, and each driver with a `clean` or `process` in `local` or `worktree`
scope (an `include.path` counts as the scope including it, so an outside
file included from `.git/config` is `local`) is emptied, with `required`
off, on every later call. Drivers from global or system config, such as
git-lfs, do run, as they would for `git status`, so LFS files don't all
show as modified. Hooks never run on these read commands. Inherited `GIT_*`
variables, other than where the global and system config and git's own
programs live, are removed from each child (a daemon started from a git
hook would otherwise read another repository), and lazy fetches in a
partial clone are off (`GIT_NO_LAZY_FETCH`). git does follow the
repository's own pointers (a `.git` gitfile, `objects/info/alternates`),
so a diff, a "Deleted" one say, can show content from a repository the
workdir's `.git` names outside the workdir. That is the same class as the
check-then-open race: the agent that wrote those pointers can read the
content anyway, so it is accepted.
**Content-deduplicated blobs.** File contents are blobs looked up by
`(sha256, size)` in `workdir_blobs`: unchanged content keeps its `BlobId`,
so a refresh costs no server disk and no device fetch. Only workdir content
is looked up, so a snapshot never shares a blob with an event, whose
per-session deletion on the device could then remove it.
**Workdir blob GC:** a workdir blob lives while
the latest answer to some read (any session) names it; a refresh that
replaces an answer deletes what only it named, in the same transaction,
under the snapshot mutex that already serialises every store, so a blob a
store just reused is named before any pass can run. Definitive (the rows
of answers sent), not a time window: a device still holding a replaced
answer gets a 404 and refreshes. **Deferred:** event blob GC; they live
as long as the log, which is never pruned.

## D37. Browsing and importing outside conversations
An adopting `CreateSession` (D32) imports the outside conversation's
history into the log, so every head shows what the agent remembers. It
logs, in one transaction: `SessionCreated { from: Some(Agent) }` naming no
command, an `Imported { at, item }` for each history item (stamped, like
the `SessionCreated`, with the first context), then `ImportFinished {
outcome }` naming the command at its `Accepted { seq }`. The ack rule
stays "the command names its last event": every adopting create's own
event is its `ImportFinished`, whatever the outcome (`Imported { items }`,
`NotFound`, `Failed { reason }`, `Unavailable`), so heads always have the
fork point to draw. A fresh create is unchanged.
**At command time, before the transaction.** The API reads the history
from the agent's source (`OutsideConversations`, built next to the
adapter; for Claude Code the transcripts under the projects dir) on a
blocking thread, off its database connection, and bounds it with the
live mapper's helpers into blobs it writes but does not record; the
transaction records them with the events. Every path that does not commit
them (stored, refused, failed transaction, abandoned past the deadline,
workdir canonicalising differently than when read, `Failed("workdir
changed")`) removes their files. A resend while the first request is still
preparing waits for it; a resend after it is answered from the stored
result without reading anything. **Why not in the supervisor** when it
reaches the `SessionCreated`: a device that queued a message behind the
create would see it land before the history, so heads would reorder by
kind; at command time the history is always between the `SessionCreated`
and the ack. **Rejected:** importing inside the write transaction (blob
fsyncs would hold the lock the supervisor and shell runner need), or while
holding the API's connection (every other device's command would wait).
**A separate wrapper kind, `Imported`,** not existing kinds plus a flag:
an imported `UserMessage` would be delivered to the agent, unarchive the
session, need a device and command id and count as activity, and every
fold would need a flag check a new fold forgets. `Imported` keeps the item
nested, so the top-level `type` of an imported call is never `tool_call`:
`open_calls` and the supervisor never see one.
**The 20 s deadline** (`IMPORT_DEADLINE`, user decision 2026-11-03). The
reply waits for the import, and a device treats a reply later than its
30 s request timeout as a dead link (drop, reconnect, resend), so the
deadline sits well under it (the user asked for ~60 s, which would drop the
creating device's link on every slow import). Past it the outcome is
`Failed("timed out")`, a recorded result; the session is still created.
The workdir's canonicalisation before the read shares the deadline, but
past it the reply is a 503 and the command is not handled: the transaction
canonicalises again, unbounded and on the API's connection, so a hung mount
would block every device; the device resends instead.
Measured: the biggest local transcript parses in 77 ms with ~800 blob
writes at worst.
**No cap** on the number of imported items (user decision): every item is
logged and replicated like any event (D6). **No rejection:** `NotFound` or
`Failed` is an outcome, not a `RejectReason`; the agent's own lookup at
first start still decides (D32), and a reader bug must not block an
adoption the agent would accept. Skywave's own conversations are listed
too, with a hint naming their session.
**Known gap:** the history is read at command time and the fork made at
first start; turns the terminal adds in between are in the agent's memory
but not in the imported history. **Deferred:** forking eagerly at create
time; re-importing or importing into an existing session (the only way
back from a timed-out import); subagent lines, thinking, attachments and
per-turn usage of imported turns; event blob GC (as D36).

## D38. Bypass mode only where the operator accepted the risk
**Amended by D67:** a device's default can start a new session in bypass, as a mode switch right after launch; the launch itself still never starts in bypass.
Bypass (`PermissionMode::Bypass`: every tool runs, nothing asks) can be
chosen from a head only when the server's operator set `[agent]
allow_bypass = true` in `skywaved.toml` (protocol v17). It is off by
default. One keypress, perhaps on a phone over a bad link, would otherwise
turn off every prompt of a session that keeps running unattended, so the
risk is accepted once, where the agent runs, by whoever runs it.
**Advertised, then confirmed.** `HelloResponse::bypass` tells heads; the
core keeps it with the settings, so the pickers are right offline too.
`skywave_present::format::offered_modes` leaves bypass out where it is not
allowed, so both heads offer the same modes; where it is, choosing it still
asks once more (`mode_needs_confirmation`).
**Refused by the server, not the agent.** Without the opt-in a
`SetPermissionMode` to bypass is `RejectReason::BypassDisabled`, from the
config, before anything is logged or the agent asked: a definitive answer,
not a guess from the agent's error text. A head that offered bypass from a
stale `hello` gets that refusal. A bypass request accepted before a restart
that turned the opt-in off is refused by the supervisor
(`PermissionModeRefused`, "bypass is not allowed on this server",
answering its command) and never sent; nor does a start ask again for a
bypass the agent last ran in, so the agent's own mode replaces it.
**One switch.** `allow_bypass` is the only way in: the config refuses
`agent.args` that would enable bypass behind it (Claude Code:
`--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`,
`--permission-mode bypassPermissions`), so `hello` always tells the truth.
The list is the adapter's (`claude_code::bypass_arg`); the config only
calls it.
**Never a rule grant.** The agent's own "always allow every tool"
suggestion is dropped from approval prompts even with the opt-in, and a
stored grant of it is never applied: bypass is reached only through the
mode switch above, so the one knob that unlocks it is the operator's, and
an approval answered in a hurry cannot turn off every prompt.
**Launch, not start, in bypass.** With the opt-in the agent is launched so
that it may switch to bypass mid-session (Claude Code:
`--allow-dangerously-skip-permissions`), never so that it starts there; a
session's mode stays what the user picked. Agent-agnostic name (D3): the
opt-in says what it allows, not which CLI flag it sets.
**Rejected:** offering bypass everywhere and leaving the refusal to the
agent (an option shown only to fail, and the agent's flag the only guard);
never offering it (an operator who wants it would have to start every
session in it through `agent.args`); offering the agent's bypass suggestion
on approvals where the opt-in is on (a second, easier way in, one keypress
on a prompt).

## D39. A long shell run's progress backs off further, and skips repeats
A run's `ShellOutput` checks (D35) are at 2, 5, 10 and 30 s, then every
minute while the last check was before 10 min, every 5 min while it was
before 1 h, and every 15 min after (`crates/skywaved/src/shell.rs`,
`Progress`). With no timeouts (D35), a long-running command (`npm run dev`)
at a flat 60 s logged ~1440 events a day, each kept forever and copied to
every device; this caps it at ~115. A check also logs nothing when the
tail equals the last one reported, even if bytes arrived (a line rewritten
in place, a repeating status line), so its `lines` and `bytes` may lag
until the next change or `ShellFinished`. No wire change: devices still see
the latest tail, only less often.
**Rejected:** progress that replaces rather than appends (a new event kind
or log compaction, for a problem a plain schedule bounds); a cap on the
event count (a run past it would go silent).

## D40. A low disk pauses the agents; it never kills them
Agents share the server's disk with whatever else runs there (build
trees of several GB), and a failed append ends the supervisor. So `serve`
keeps a floor of free space on the data dir's file system (`[disk]
min_free`, 1 GiB by default), read with `statvfs` through an injectable
source (`crates/skywaved/src/disk.rs`). **Read on demand, not on a
timer:** by the API when a work-starting command arrives, by the
supervisor and the shell runner as they write, each reusing a reading up
to 5 s old, so a burst costs one read and an idle server none. Below the
floor the API refuses commands that start new work with
`RejectReason::DiskLow`, the supervisor stops reading its agents' events
(the adapter's event channel is bounded, so an agent waits to report with
nothing lost, alive and supervised), and the shell runner stops reading
running runs' output (the command blocks on its full pipe). Control still
works: interrupts, task stops, stops and approval answers are taken, and a
session the user interrupts or stops a task in is read until that
settles. **The only poll** is while low, since nothing writes then: every
5 s until the space is back, then everything goes on by itself and the
poll ends. A start below the floor comes up paused. The poll exists
because nothing announces free space; what follows is decided by the
space read.
**Full anyway.** A disk filled between checks still fails an append, and
that stays fatal to the supervisor (skipping an append would break what
the mapper counts as logged). Its agents are then stopped as at a
shutdown, with SIGTERM and its grace, never dropped (a SIGKILL of the
group leaves a CLI's `setsid` jobs running). `serve` stops, and the next
`serve` waits in the same poll for 64 MiB free before its first write
instead of failing on it at every restart.
**Shell output pauses rather than drops.** Pipe backpressure costs one
guard on the read and loses nothing, as for agents; discarding output
while low would lose what the user ran the command to see.
**Wire.** One new reject reason (v20); the heads show it like any other
refusal. A device learns of the pause when it sends work.
**Rejected:** a fixed 5 s poll at all times (it wakes an idle server for
nothing); interrupting the running turns at the floor (it throws away
work the user did not stop); killing the agents (orphans their jobs);
coming up at 0 bytes free serving reads only (every write path, the device
`last_seen` touch included, would need a read-only mode); a live
"paused" status pushed to devices (a new event or hello field for a rare
state the refusal already names).

## D41. A safe stop: confirm what is lost, or stop after it
A stop ends every running turn and shell run (D8: an agent does not
outlive `serve`, so a runaway one can always be stopped). Deploying often
made losing them easy. The guard rails are in `skywaved stop` and
`skywaved restart`, which ask the running `serve` over a Unix socket in
its private data dir (`control.sock`). They do not open the database:
from a binary deployed since, that would migrate it under the running
`serve`. Its own state decides, never a timer:
- **Now:** with nothing running, stop. Otherwise refuse and list the
  sessions with a turn active or a message owed, and the shell runs not
  finished. The CLI asks (y/N) and sends the list back. `serve` stops if
  nothing outside that list runs, and refuses again if something does.
  With no terminal it refuses, unless `--force`. Nothing stays armed
  between requests.
- **After the work** (`--after-work`): the log refuses the commands that
  start new work with `RejectReason::ServerStopping` (v21; the same set as
  `DiskLow`, checked first inside the write transaction), and `serve`
  stops once no shell run is unfinished and the supervisor's published
  activity (cursor plus "a turn runs or is on its way") is idle with the
  cursor past the head recorded under the write lock when the refusals
  began. The head is what catches a message accepted just before the
  refusals whose agent still starts. Approvals, interrupts and stops still
  work, so a turn waiting on an approval can be finished.
  `--cancel` takes work again.
- **Restart** is the same graceful stop, then `exec` of the binary path
  read at start, with the same arguments. Same pid, so a service manager
  sees one process, and a binary replaced since is the one that starts.
SIGTERM is unchanged: a service manager escalates a refused SIGTERM to
SIGKILL.
**Not listed:** background tasks (they are not turns), and a turn the
agent starts on its own after the stop is decided; both are lost as before.
**Rejected:** refusing the first SIGTERM (systemd's SIGKILL follows);
arming the daemon on a refused request so the next one goes through (it
needs an expiry: a timer, or a rule for when the work changed); holding
messages sent during the wait for after the restart (new delivery
semantics for a minute's convenience); a restart action in the heads
(wire, UI and a who-may-restart rule for a task done where the deploy
is, on the server); an agent host that survives the restart (D8's deferral stands).

## D42. Deleting and cropping an event blob: every device applies it
The storage view (v22) shows what takes the server's disk; event blobs
(tool inputs, outputs, diffs, approval inputs, shell output) are most of
it. A device can now remove one, after the user confirms:
- **Two commands, one event each** (v23). `DeleteBlob { blob }` removes
  the whole blob and logs `BlobDeleted { blob, holds, by }`.
  `CropBlob { blob, keep }` keeps the lines `keep` names, as a new blob,
  and logs `BlobCropped { blob, holds, into, kept, lines, by }`. Only a
  tool output or a shell run's output can be cropped (`NotCroppable`);
  inputs, diffs and approval inputs can only be deleted. A blob no event
  referenced is `UnknownBlob`; one already deleted or cropped is
  `BlobGone`.
- **The event stays; its blob changes.** The log is append-only: the
  event that referenced the blob keeps its preview, and the new event is
  stamped with that event's session and context (as `ApprovalResolved`
  takes its approval's, D29), so it folds where the item is. Neither is
  activity nor notable.
- **The server mints `into`.** Every other blob id is the server's; a
  client-chosen one would add a collision rule for no gain. The deciding
  device needs only `into.sha256` to check its own crop.
- **Line spans, not bytes.** `keep` is a list of `LineSpan { first,
  count }` (at most `CROP_SPANS_MAX`). The command stays tiny: it fits the
  command body limit, survives a bad uplink and is resent cheaply, and the
  server's bytes are the authority. One pure function in `skywave-proto`
  crops on the server and on every device, with one line definition (cut
  at `\n`, bytes verbatim), so a device's crop hashes to `into.sha256`.
- **Every device applies the event to what it holds.** The event reaches
  every device through the log and carries all it takes: a device holding
  a deleted blob removes it; one holding the whole of a cropped blob crops
  its own copy and checks it against `into`; one holding nothing
  downloads `into` or shows that the content was deleted. Nobody
  downloads what it already has, the server never tracks who holds what,
  and no convergence protocol is needed. Accepted consequence: after a
  delete or crop no device keeps the full content. That is what the user
  asked for when they freed the space.
- **Not work.** Neither command starts work, so both are taken while the
  disk is low or `serve` stops: freeing space is what a low disk needs.
  A delete removes the `blobs` row in its transaction and the file after
  the commit; a crash in between leaves a file without a row, which the
  startup sweep removes. The blob's `event_blobs` row stays, which is how
  a later command tells `BlobGone` from `UnknownBlob`.
**Rejected:** devices that already hold the bits keeping them (the first
answer, superseded by the user on 2026-11-06: every device applies the
event alike, whichever device decided); uploading the kept bytes (large, and
untrusted); rewriting or dropping the referencing event (the log is
append-only; compaction, task 899242, is where history shrinks); cropping
running shell output (no blob yet; its progress events are bounded).

## D43. A protocol bump migrates stored data; the wire still matches exactly
Until v23 a bump made every server database and replica unreadable, and the
fix was to delete them (the alpha stance). From v23 on (decided by the user
on 2026-11-07), upgrading keeps the data:
- **Stored data migrates; the wire does not.** Client and server still
  match `PROTOCOL_VERSION` exactly at `hello`; you upgrade both. What a
  new build reads from the old data is migrated: the server's database
  and a device's replica, the outbox's unsent commands included.
- **One step per version, on each side, chained.** `MIGRATED_SINCE`
  (`skywave-proto`, 23) is the oldest version migrated. `db.rs` and
  `store/migrations.rs` each hold `PROTOCOL_STEPS`, an array whose length is
  `PROTOCOL_VERSION - MIGRATED_SINCE`, so a bump does not compile until
  both sides have a step for it. Step `i` rewrites the stored wire JSON
  from `MIGRATED_SINCE + i` to the next; a bump that changes nothing stored
  adds a no-op that says so. Opening runs the steps from the stamp on, in
  the schema migrations' transaction and after them, then restamps.
- **Both sides rewrite events alike.** The replica holds the server's
  events by seq; a step that changes `Event` JSON must change it the same
  way on both sides, so that transform lives in `skywave-proto` and both
  steps call it.
- **Refused, untouched:** a stamp before `MIGRATED_SINCE` (from before this
  decision) or after this build's version (a downgrade).
**Rejected:** speaking the previous version to devices not yet upgraded (a
wire compatibility layer, much larger, not needed while one person runs
both sides); resetting the replica instead of migrating it (it would drop
unsent commands); migrating only from the previous version (a skipped
release would again mean deleting data).

## D44. Event blobs are not deduplicated by content
Every event blob is its own: the server mints a fresh `BlobId` for each
one, even when another event already stored the same bytes. Reading one
large file ten times stores ten blobs, and `Eager` downloads all ten.
Workdir blobs are deduplicated by `(sha256, size)` (D36); event blobs are
not, and this is an accepted cost:
- **A blob id is one item's content.** `DeleteBlob` and `CropBlob` (D42)
  act on a blob id, and every device applies `BlobDeleted` and
  `BlobCropped` by that id: it purges the row and keeps the fate
  (`blob_fates`, keyed by blob id; a blob with a fate never registers
  again). With one blob per event, deleting or cropping one item's
  content touches only that item, which is what the user chose.
- **Sharing would cost refcounts and cross-item effects.** If two events
  named one blob, a delete on one would remove the other's content, and a
  crop would rewrite it. Keeping the effect per item would need refcounted
  `event_blobs` rows on the server, delete and crop commands and events
  that name the item (event, field) and not only the blob, a fate per
  item rather than per id on every device, and the file removed only when
  its last item lets go: a wire and storage change through the server,
  the replica, the eager queue and every head, for a saving only repeated
  large content gets.
- **The common case is already small.** A tool output of at most
  `limits::INLINE_MAX_BYTES` (4 KiB) travels inline with no blob, and a
  call's input is no blob when its body's blob already holds it whole, so
  a big Write, Edit or command is stored once. What still repeats is large
  content the agent produces more than once: the same big file read
  again, the same long command output. The storage view (v22) shows it,
  and `DeleteBlob` or `CropBlob` frees it per item.
**Reopen if:** repeated large outputs are a real share of the server's
disk or of eager traffic in use (the storage view's largest event blobs
show the same size again and again), or compaction (task
899242) changes how event content is kept anyway.
**Rejected:** looking up event blobs by hash like workdir blobs (a delete
or crop on one item would reach every item sharing the bytes); sharing
across workdir and event blobs (D36 keeps them apart for the same reason).

## D45. Event batches and blobs travel zstd-compressed; ranges count decoded bytes
Most of what a device downloads is text (tool output, diffs, file
contents, the log's JSON), which shrinks several times, and the link is
the cost on a bad network. So `GET /v1/events` and `GET /v1/blobs/{id}`
send a body as one zstd frame (`Content-Encoding: zstd`, level 3) to a
request that sends `Accept-Encoding: zstd`; the device's transport sends
it on every request and decodes every reply that is marked
(`skywave_proto::encoding`).
- **A blob range counts decoded bytes.** Plain HTTP ranges a
  `Content-Encoding` by its encoded bytes, which per-response compression
  makes useless for resuming (another response's frame differs). Here
  `Range` and `Content-Range` count the blob's own bytes: the server seeks
  to the decoded offset and compresses the rest as a fresh frame, the
  device decodes and appends. Downloads resume from `.part` files as
  before, progress (`Downloading { got, size }`) and the SHA-256 check stay
  on decoded bytes, and nothing compressed is stored. A compressed blob
  response names its decoded length (`skywave-decoded-length`) instead of
  a `Content-Length`. Only Skywave's own client reads these responses, so
  departing from RFC 9110 here costs nothing.
- **One simple skip rule:** bodies under 1 KiB (`COMPRESS_MIN_BYTES`)
  travel as they are, an empty long-poll answer among them. There is no
  sniffing for content already compressed: binary workdir files are never
  blobs (`FileBody::Binary`), event blobs are text, and zstd stores
  incompressible blocks raw at a few bytes' cost.
- **Asked for, not assumed.** The wire is exact-match versioned, so the
  header is not version negotiation; it keeps a request that does not ask
  (curl while debugging, the server's API tests) reading plain bytes, at
  the cost of one header check.
- **Modest CPU.** Level 3 is zstd's default: hundreds of MB/s on a desktop
  and still far above any link on a small server; decoding is faster
  still, with a window of at most 2 MiB per download at this level. The
  server encodes on blocking threads (a batch after its read, off the
  database connection; a blob a piece at a time), never on a connection's
  task. A blob's encoder is flushed every 8 KiB of content, so a link that
  drops every few tens of KiB still makes progress on every try (a whole
  128 KiB block would never arrive); the cost is a few bytes of block
  header per 8 KiB and fresh entropy tables, small next to the ratio since
  the window carries across flushes.
- **zstd through the `zstd` crate**, which builds the C library with
  `cc`, as rusqlite's bundled SQLite already is on every target the hub
  builds for (Android included).
**Rejected:** storing blobs compressed (the store, its hashes, crops and
the storage report would all change, for a CPU saving the server does not
need); tower-http's compression layer (it knows nothing of ranges counting
decoded bytes or of the decoded-length header, and adds
`async-compression`); gzip (`flate2` is pure
Rust, but compresses text worse and slower than zstd); compressing
commands and the other JSON replies (small, or rare; the device would
decode them already, so the server could start any time).

## D46. Context fill and a subagent's figures: two numbers, shown apart, at the end
Two figures tell a user how much room the agent has. The main thread's
context fill goes in the session footer of every head (`ctx 19k/1M · 2%`).
A finished subagent's own figures go in its run view and its `Agent` call's
row (`finished · 1 step · 4.3s · ctx 12k`).
- **Separate, never added.** A subagent's context is not the main
  thread's: its requests never appear in the main turn's figures, and the
  main thread holds only its report. The two numbers sit in different parts
  of the UI. The subagent's is labelled as its context at its end, never as
  tokens used: it is not what the subagent spent.
- **Updated at turn end only.** The fill rides on `TurnUsage`
  (`context_tokens`, `context_window`); no extra log events. Within a turn
  the footer shows the fill as of the last turn's end.
- **Display only.** No warning threshold and no colour levels: the agent
  compacts on its own, and a level would be a guess at a limit it may not
  use.
- **Last known, per context.** Each context keeps the fill its newest
  turn that reported one left. A turn that reports none (an interrupt
  while text streamed) keeps it, and switching back to a context shows its
  own. The fill is unknown (`ctx ?`) only in a context no turn has
  reported one for, and after a `/compact`, whose turn reports none and is
  marked `context_compacted`, until a turn reports one. An automatic
  compaction needs no rule of its own: its turn already reports the fill
  after it.
- **A subagent's figures only when it finished.** A stopped subagent shows
  none, as its agent reports none. Figures logged as `SubagentUsage` by its
  call, at most once.
**Rejected:** the main thread's per-message usage (its output count is a
mid-stream snapshot); a compaction's own token count as the fill (it leaves
out the system prompt and tools); asking the agent for its effective limit
after each turn (an extra round trip on an undocumented request, for the
rare user who lowered the compaction point; the window shown is the model's
own).

## D47. A question is an approval whose answer is a choice
When the agent asks the user to pick (Claude Code's `AskUserQuestion`),
the log holds a `QuestionAsked { id, call, questions }`: each question
with its header, text, options (label, description, optional preview)
and whether several may be picked. It is an approval in every way but its
answer: it shares `ApprovalId`, the session's pending list
(`AwaitingApproval`), the indefinite wait (D8), first answer wins (D5),
and every cancel (`ApprovalCancelled`: interrupt, turn end, exit, daemon
restart).
- **Its own events, not a field on `ApprovalRequested`.** Heads draw a
  picker, not Approve/Deny, and an approval's rule suggestions and input
  blob mean nothing for a question; a separate variant keeps both kinds
  free of fields the other cannot use.
- **Answers by index.** `AnswerQuestion { id, answers }` gives one
  `QuestionAnswer { picked, other }` per question: option indexes,
  ascending, and the user's own text. A single-select question takes
  exactly one of an option or text; a multi-select one at least one of
  either. The server checks the shape against the question it logged
  (`answers_fit`, else `BadAnswer`) and logs `QuestionAnswered`; the
  adapter turns indexes back into the agent's own words.
- **Declining is a denial.** `ResolveApproval` with `Deny` declines a
  question; approving one without answers is `BadAnswer`.
- **The answer shows as the call's result.** The `AskUserQuestion` call
  is an ordinary tool row; what was picked reads in its result, from the
  agent's own report, not from the answer event.
**Rejected:** free text only (the options and previews are the point on a
phone); answering with labels on the wire (indexes are what the user
picked; labels may be cut to the limits).

## D48. Agent messages render as markdown in the GUI, parsed in Rust
An agent message (live or imported) is parsed as CommonMark with GitHub's
tables, strikethrough and task lists by present's `markdown` module, and the
Flutter head draws the blocks. User messages, tool output and the TUI stay
plain text.
- **Parsed in Rust.** Flutter only renders (D23–D28): the hub sends flat
  blocks of styled spans beside the raw text, so a later head can reuse
  them. Every span is cleaned after parsing, since an entity decodes to the
  characters `text::clean` escapes.
- **No wire change.** Markdown is how a head reads a message, not a property
  of the event; nothing is stored or sent differently.
- **Search shows raw text.** Search ranges point into the raw text; a row or
  section with matches shows that text marked rather than mapping ranges
  through the parse. The search page is that rework (D66); its snippets are
  raw text too.
- **Nothing fetched, few links.** Images show as their alt text. Only `http`,
  `https` and `mailto` links (with nothing cleaning would change) are
  tappable, and open only after a dialog shows the whole URL: link text may
  say anything.
**Rejected:** a Dart markdown package (a second parser deciding what a
message says, outside Rust); a `BodyFormat::Markdown` on the wire (every
agent the server runs writes markdown today); syntax highlighting in code
blocks (later, if wanted).

## D49. The agent login runs over request/response, and nothing of it is kept
A device logs the server's agent in with `POST /v1/agent-login/start`
(answering a URL to sign in at and a random `LoginFlowId`) and `POST
/v1/agent-login/finish` (the flow and the code the sign-in page showed).
- **Never the log.** The URL carries the flow's state and the code is a
  credential: neither belongs in a permanent, replicated log every device
  pulls. Neither is logged (tracing included) or stored, and the flow
  appends no event; the outcome shows as `hello`'s `login_expires` and
  `agent_logged_out`.
- **One flow, in memory.** The server keeps one slot. Racing starts join
  (one agent process), a finish is idempotent per flow (a retry after a
  lost reply never sends the agent a second code, which the CLI would
  refuse since any callback ends its flow), and a restart forgets the flow:
  its finish is `NoFlow` and the device starts again.
- **No timer, no cancel.** A flow left open 15 minutes goes at the next
  start, finish or `hello`; a device that gives up just stops.
**Rejected:** commands and events (they would store the code and the URL
forever, and a replayed command would resend the code); a flow per device
(the agent has one login, and two flows would race to write it); a cancel
endpoint (an abandoned flow costs one idle process until the next touch).

## D50. Images travel apart from their message, staged by hash
An image is uploaded before the message that names it. The device PUTs each
image to `/v1/attachments/{sha256}`, and `SendMessage` names the images by
hash (wire v30), so a message carries no bytes and a resend carries no image.
The staged file is a cache until a message uses it; the message's own blob
is what the log keeps.
- **Staging is not dedup.** D44 still holds: each message image is its own
  blob. The server hard-links a staged file into the message's blob and
  unlinks the staged file when the message is accepted, so a later message
  with the same bytes stages them again.
- **Eviction is safe.** The staging cap (256 MiB, the oldest evicted on each
  upload) and its age limit (7 days) can drop a staged file before a message
  names it. That surfaces as a stored `UnknownAttachment` rejection:
  discardable, and Edit restores the draft with its images.
- **Prepared like a crop.** The server prepares a `SendMessage`'s images on
  the `Preparation` contract (`commands.rs`): the files are linked off the
  database, the rows are written in the command's transaction, and a refusal
  removes the links and keeps the staging.
- **Staged as soon as attached.** A background stager per connection uploads
  each image when it is attached. That only saves time: the outbox still
  HEADs every hash on every attempt before posting, and never trusts a cache,
  since a staged file is unlinked once a message uses it.
- **Withdrawn is not posted.** A message the user takes back while its images
  upload is not posted: the outbox checks before each image and again right
  before posting.
- **Device refusals settle the message.** A refusal on the device (`TooLarge`,
  `HashMismatch`, or a missing local file) settles the message
  `AttachmentRefused`: never posted, discardable. An outbox entry stored before
  v36 may carry `NotAnImage`, which the server no longer answers (D55).
- **A low disk refuses, never waits.** A low disk refuses an image message with
  `DiskLow`, as it does text (D40). The outbox posts it anyway instead of
  waiting, so control commands keep moving.
- **Caps.** 3.75 MB per image after shrinking, 8 images and 10 MB per message,
  because the CLI re-sends the whole conversation's images on every turn.
- **Shrinking on the device.** The long side is cut to 1568 px. A JPEG or WEBP
  becomes a JPEG, re-encoded, which strips EXIF and applies orientation. A PNG
  stays PNG and keeps its original bytes when it was not shrunk and they are
  no larger than the re-encode. A GIF passes through unchanged when it is under
  the cap, since resizing it would turn an animation into a still.
- **Own images stay local.** The device's own images are not downloaded back:
  when the message's event arrives, the local file is hard-linked from
  `attachments/` into the blob store.
- **Collected when the store opens.** Local image files are collected only
  when the store opens, and only once nothing needs them: no draft, no queued
  or editable failed message, and no accepted message the replica has not
  applied names them. Collecting while running races a head re-attaching the
  same image.
- **Known outcomes, accepted.**
  - Two devices sending the same image bytes at once can leave the second
    message `UnknownAttachment`, since the first unlinked the shared staged
    file. Edit and send recovers it.
  - If the disk recovers between a `DiskLow` upload answer and the post, the
    stored refusal reads `UnknownAttachment`, not `DiskLow`.
  - A resend whose local file vanished after a lost reply settles
    `AttachmentRefused(Missing)`, though the first post may have been accepted.

**Rejected:** inline base64 in the command (a 2 MB body, resent on a bad link);
a path in the workdir (it pollutes the repo, and the agent must choose to read
it); content-addressed event blobs (D44); auto-resending under a new id on
`UnknownAttachment` (implicit); `super_clipboard` and `super_drag_and_drop` for
paste and drop (they do not build for Android with Gradle 9: irondash's
cargokit calls `project.exec`).

## D51. Background work reads as working
A session whose turn is idle but whose agent still has background work (any
task, ambient ones too, or any schedule) shows as working in every head.
Core derives it: `session_state` maps an idle, not stopped log state with a
non-empty `AgentWork` to `SessionState::BackgroundWork`. Heads draw the
working badge with their own label ("background work running") and offer no
interrupt, which would spare the tasks anyway; tasks stop from the
background view. The wire and the server's state stay turn-only.
**Why:** a loop or shell the agent started and forgot is otherwise hard to
discover (user decision, 2026-11-13). Schedules count too, though they do
not keep the agent alive (D31). **Rejected:** a server-side state event
(it would change what the logged state means and tangle with turn
recovery).

## D52. Sessions in git worktrees
A session can run in a git worktree of its repo. `CreateSession` with a
`worktree` branch name makes one at `<repo>.worktrees/<dir>`, beside the
repo, where `<dir>` is the branch with each `/` as `-` (`feat/x` is
`feat-x`), on a new branch from the workdir's `HEAD`, and the session runs at
its root. A branch whose `<dir>` already exists is refused as
`WorktreeFailed`. Removal is explicit only: `RemoveWorktree` removes it, and
is refused when the branch or the worktree's `HEAD` is not merged into the
main repo's `HEAD`, when the worktree is dirty, or when a turn runs or waits
in its directory, or a shell command does.
Archiving never removes a worktree. Heads group sessions by repo, from the
worktree the create logged, so a plain create runs no git. Work for any
session in a removed worktree's directory is refused until a worktree is made
there again.
**Why:** several sessions on one repo can run in parallel without stepping on
each other (user decision, 2026-11-13). The layout and archiving never
removing a worktree are user decisions too. **Rejected:** removing on
archive (it loses work silently); a server-side repo column, or git reads on
every create for grouping (the first event already carries the repo);
picking an existing worktree (out of scope for now).
A crash between `git worktree add` and the session's commit no longer leaves
an orphan. The intent row (`worktree_intents`) is recorded before git runs and
dropped with the commit or the discard. At startup skywaved undoes each
leftover row's worktree and branch, but only while git still matches the row
(registered by the add, or a half-made directory; the branch's tip still at
its start). It keeps a branch it cannot prove it made, and a branch someone
committed on.

**Update (D52, 2026-11-15):** a worktrees page lists every worktree of the repos that sessions' worktrees came from (`GET /v1/worktrees`, read when asked, recorded nowhere; still no repo column) with the sessions in each, and Remove worktree is offered for any session in a skywave worktree, archived or not (user decision, 2026-11-14); the server's refusals are unchanged and archiving still never removes. **Rejected:** removing a worktree no session runs in (`RemoveWorktree` is per session; such worktrees are listed read-only).

## D53. Shell history: every session's commands, picked like fzf
A device keeps one shell history across all its sessions: every command
logged in any session (`ShellRequested`), newest first, each command once
at its newest run, at most 1000. Core derives it from the event log, with
no wire change, so every device with the same log has the same list (how it
is stored: the update below). Only logged commands
count; a command still in the outbox is not in it.

In the GUI's shell mode, Ctrl-R opens a picker, and closes it again (the
input menu's "Search history" opens it too). In the shell composer Ctrl-R
opens the picker instead of retrying the link (the composer's key handler
takes it first); everywhere else, and in the agent composer, Ctrl-R still
retries while offline. The picker is an inline list above the composer
field, not a modal, so the field keeps focus, and the composer text is its
query. The query matches as an fzf-like subsequence with smart
case (an upper-case letter makes it case-sensitive). Every match is listed
in recency order with no scoring, so the same query always lists the same
rows in the same order. Up and Down (or Ctrl-P and Ctrl-N) move, Enter or
Tab fills the field with the selected command and never runs it, a tap
picks a row, and Esc closes and keeps the text. Up and Ctrl-P recall while
the picker is closed is unchanged and stays per session. The TUI has no
picker yet; the GUI is the primary head.
**Why:** the user wanted shell history that is global rather than per
folder, with an explicit trigger and a list of every match like fzf, not a
modal dialog (user decision). Subsequence matching, smart case and recency
order are the simple-over-smart choice: predictable rows, no ranking to
explain. Deriving the history from the replicated log keeps it device-local,
like prompt history, and needs no protocol change. Ctrl-R is the bash, zsh
and fzf history key, and retry stays a press away (focus outside the field,
or the banner). **Rejected:** a modal dialog, and scored matching.

**Update (D53, 2026-12-27):** the replica keeps the commands in a table of
their own, `shell_commands`, filled as events are stored and backfilled from
the log by its migration. Reading them out of the log at each boot ran
`json_extract` over every event: ~415 ms of a ~610 ms warm boot on a OnePlus 6
with 135,000 events, and more with each event logged. The list is the same
and still comes from the log alone. **Rejected:** a partial index over the
events' JSON: SQLite evaluates it for every event stored, which made a batch
~10% slower on the phone, where the table costs a row per shell command.

## D54. Repository files download as workdir blobs
A head saves any workdir file through `GET /v1/workdir/download` (v36). It
answers a `FileResult` like `file`, but serves binary content too and has
its own cap (`[files] download_max`, 64 MiB by default). The bytes travel as a
workdir blob over `GET /v1/blobs/{id}`, so a download resumes, is
hash-checked and compressed like every blob, and no second transport
exists. A download is not fetched on open; the head asks for it. Its
answer is recorded under its own kind (`download`) for GC, so a file-view
answer and a download answer for the same path never replace each other's
blobs; schema v25 widens the CHECK on `workdir_answer_blobs` to allow it.
**Why:** the user wanted repository files, binary ones included, saved to
the device without a second transport. Reusing the workdir read and the
blob route gives resume, hashing and compression for free. **Rejected:** a
raw streaming route (no hash up front, and the file can change between
resumed ranges).

## D55. Staging takes any file (v36)
`PUT /v1/attachments/{sha256}` stages any file, not only an image. Staging no
longer sniffs: image-ness is decided where a staged file is used as an image,
a message's attachment, which is refused `UnknownAttachment` when the file is
not one. One staging then serves a message's images and the files a workdir
write names. An existing staged file is trusted only while it still hashes to
its name. Nothing stored changes: `UploadResult` is an HTTP answer, not stored
on either side.
**Why:** the check that matters is where the bytes are used as an image, not
where they arrive, and one cache of uploads is simpler to evict and sweep than
one per kind of file.

The upload cap is `[files] upload_max` (64 MiB by default, at most the 256 MiB
staging cap, and refused at load when larger). The PUT streams its body to a
temp file in the staging directory and never buffers it; a body over the cap
is `TooLarge` and leaves no file. `ATTACHMENT_MAX_BYTES` stays the per-image
limit for images on a message.

## D56. Writing a file into a workdir (v36)
`POST /v1/workdir/write` writes a staged upload into a session's workdir. It
is a route with a typed answer, not a command: a `RejectReason` carries no
data, but a replace must say which file it replaces, and the answer
`Exists` carries the sha256 the file holds now. A retry is definitive: a
write that already landed answers `Same`, so a device that lost the reply
settles from the answer, not from a guess.
**Why:** the user confirms a replace against the file they saw. A `replace`
flag would replace whatever is there when the write runs, which can be a
file the user never looked at.

The replace rule is a hash, not a flag. `replace` names the sha256 of the
file the user saw, and the write replaces only that file. A file that changed
after the user looked answers `Exists` again, with its new hash.

The path rules: no `.git` component anywhere in the path, since git's own
directory runs hooks and a device must never write into it; nothing outside
the workdir (an absolute path, or one climbing out with `..`). Both are
refused as `NotAllowed` before the file system is touched. A symlink at
the target is refused when the file is opened (`O_NOFOLLOW`), never followed,
and a parent that resolves outside the workdir is `NotAllowed`.

Two callers use this route: the GUI's push action in the directory pane, and
the outbox sender, which writes a composer's non-image file at
`<workdir root>/<file name>`, the path the user sees (D57).

## D57. Composer files go into the workdir root at send (v36)
The agent only sees the session's workdir, so a non-image file attached in a
composer is put there before the message that names it is posted. The
message's text says where it is: one `Attached file: ./<name>` line per file.
Images are not written: they stay native image blocks (D50).

**Decided:** "Composer non-image file: one rule, no setting, no user-chosen
target. It is written at the ROOT of the session's workdir as `<file name>`,
then the message names that path for the agent. Same collision guard as
push-to-workdir (an existing file is refused unless the head resends with
`replace` = its current sha256 after the user confirms)."

- "Written at SEND time by the outbox sender (works queued offline), not at
  attach." Writing at attach time fails offline, and writes for a draft that
  may never be sent.
- "Same file name twice in one draft: second attach is a no-op - root/<name>
  is one target."
- **Collision.** The sender uploads the file (`PUT /v1/attachments/{sha256}`,
  D55) and writes it with the write route. A file already there settles the
  entry `AttachmentRefused(FileExists)`, and keeps the hash found on it.
  `Action::ResendReplacing(CommandId)`, which the GUI asks the user about
  first, requeues the same command with `replace` set to that hash. A file
  changed again meanwhile is refused again.

**Rejected:**
- Copying the file into a server-side path outside the repo. The agent would
  see a path the user does not.
- A configurable default directory. It is a setting for one rule.
- Writing at attach time. See above.

## D58. An interrupted upload resumes where the server stopped (v37)
A dropped link used to restart `PUT /v1/attachments/{sha256}` from byte
zero, so a large file on a bad network might never finish. The server now
keeps what an interrupted PUT wrote, as `attachments/.part-<sha256 hex>`,
and the device resumes from there.

**Decided:** "HEAD stays 204/404; a 404 carries `skywave-upload-offset: N`
when the server holds N bytes. PUT takes an optional `skywave-upload-offset:
N` (absent = 0 = restart) and appends; any other N answers
`OffsetMismatch { have }`, and the device re-PUTs from `have`."

- One PUT per sha256 writes at a time; the others wait on a per-hash lock.
- Partials survive a restart, are never evicted, and are swept by age (7
  days) like staged files. `TooLarge`, `HashMismatch` and `Stored` drop
  the partial.
- The device starts at the held bytes (0 if more than the file), re-PUTs
  from 0 once after a `HashMismatch` to a resumed PUT, and gives up after
  3 PUTs (`Uploaded::GaveUp`), so the next attempt starts from the HEAD
  again. Until coreaudit-05 (2026-12-24) giving up was a made-up
  retryable transport error; it is its own verdict, which each caller's
  rule handles.

**Rejected:**
- A `Range`-style `Content-Range` on PUT. A custom header with one meaning
  is simpler to check than a range grammar.
- Keeping partials in memory. A restart would lose them, which is the
  failure the feature exists for.

## D59. Skywave's safety check approves provably read-only shell commands (v38)
**Amended by D61:** user-written rules approve commands beside the read-only proof, as trust rather than proof.
**Amended by D67:** a device can make its new sessions start with the check on.
A session that opts in lets `skywaved` answer some approvals itself: a
shell command it can prove read-only and confined to the session's
workdir is approved without a prompt, and the log says the safety check
did it, not a person. Everything else waits for a human as before (D8),
so a wrong "unsure" costs a tap, never a broken turn. It is a first step
toward the pre-approved tools D8 deferred.

**Decided:** "Per session, default off, switched from any device by
`SetSafetyCheck`, logged as `SafetyCheckSet { on, by }` and in effect
once logged. When on, an approval whose adapter names a `shell` command
is checked by `skywave_safety::check`; `Safe { reason }` answers it and
logs `SafetyCheckApproved { call, tool, summary, reason }` in place of
`ApprovalRequested`. It approves only, never denies."

- The checker parses with `brush-parser` (a real shell AST, so later
  work can widen it); a parse error, a command over 8 KiB, or anything
  not on the reviewed allowlist asks. Every path must resolve inside the
  workdir.
- Agent-agnostic (D3): the adapter supplies `ApprovalRequested.shell`
  only when the command runs in the session's workdir. The Claude
  adapter sets it for `Bash` and starts `claude` with
  `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR=1`: probed on claude
  2.1.310, without it a `cd` carries over to later Bash calls.
- Subagents' shell approvals are checked too.
- A safety approval is never pending: no notification, nothing to
  answer.

**Rejected:**
- Auto-deny of commands it judges dangerous. A wrong denial breaks the
  agent's turn; a wrong "ask" costs a tap.
- A server-wide switch. Trust is per session and its workdir.
- Reusing `ApprovalResolved` with a widened `by`. A device id would
  mean a person; the new event says it was Skywave's heuristic.

**Deferred:** widening the allowlist (`find`, `rg`, `sort`, ...; read-only
`git`, which first needs a guard against repo-configured programs such
as `core.fsmonitor`, `diff.external` and filters); a timeline line for
the switch; the TUI's toggle.

## D60. Feedback on the safety check is a session event, exported from the server (v39)

The safety check (D59) gets better only from its mistakes, and the people
who see them are the ones answering approvals. A shell call's row lets
them say the check judged it wrong, and the server keeps what they said
beside the command it was about, for whoever improves the checker.

**Decided:** "A device sends `SafetyCheckFeedback { session_id, call,
judgment, note }`. `ShouldApprove` is accepted only on a call whose newest
`ApprovalRequested` names a `shell` command (it asked a person);
`ShouldAsk` only on one whose newest `SafetyCheckApproved` does (the check
approved it). Anything else is `NotAShellCall`. The server re-runs the
check on the command and logs `SafetyCheckFeedback { call, judgment,
note, shell, checked_safe, checked_reason, by }`, synced like any event."
- Both `ApprovalRequested` and `SafetyCheckApproved` carry the `shell`
  command, so the server decides eligibility from the log, not by
  guessing from the tool name.
- The verdict stored is the checker's when the feedback is logged, not
  when the call ran: it is what the next change to the checker must beat.
- The note is optional and trimmed; blank is none. Over 2000 bytes is
  `MessageTooLong`, not cut.
- Any number of feedbacks per call; a row shows the newest, or this
  device's own while it is on its way. Not notable, not activity.
- `skywaved safety-feedback` prints every feedback as JSON lines (command,
  workdir, verdict and reason, judgment, note, session, time), oldest
  first, for review off the device.

**Rejected:**
- A review screen in the GUI. The reader is whoever changes the checker,
  at a terminal on the server; JSON lines feed scripts and tests.
- Sending feedback anywhere but the user's own server.
- Feedback on a call that never reached the check (no `shell`): there is
  no verdict to judge.

**Deferred:**
- The TUI's way to send it (the GUI's row menu has it).

## D61. A person's safety rules approve the commands they trust (v40)

The safety check (D59) approves only what it can prove read-only, so a
tuned workflow (build, test, commit) still asks at every step. A person
who has watched it run can say which commands they trust; the check then
approves those too, without Claude Code's auto mode.

**Decided:**
- A rule is a program and its literal leading words (`git commit`,
  `cargo test -p skywave-core`). A simple command matches when it starts
  with exactly those words. No patterns, no regex.
- A rule is trust, not proof: it may approve a command that writes. A
  match skips the read-only table and the path rule for that simple
  command, but its redirections are still checked, so a `>` write outside
  what the table proves still asks.
- A shell line is approved only when every simple command in it is
  covered, by a rule or by the read-only table. Rules are tried first, so
  a rule can approve what the table asks about (`tail -f`).
- `$(cmd)` passes when the inner command passes; its value is unknown, so
  a rule accepts unknown words after its own, while a table program asks.
  Backquote substitutions always ask: bash un-escapes `\\` and `\$`
  inside them before parsing and `brush-parser` does not, so proving them
  would prove a different command.
- Rules only approve, never deny, so a wrong rule costs at most what the
  person chose to trust.
- A device sends `SetSafetyRule { session_id, words, on }`; the server
  logs `SafetyRuleSet { words, on, by }` in that session. Rules apply in
  every session: the newest event per `words`, across all sessions, wins.
  They live in the server's event log (synced, audited), never in a
  workdir the agent can edit.
- `SafetyCheckApproved.reason` names what approved it: `read-only: cat,
  grep; rules: git commit` (unchanged when no rule was used).
- The GUI adds a rule from a shell row's menu ("Trust command…"): one
  line per simple command, prefilled with its literal words; the person
  taps a word to stop the rule there, and never edits the text, so a
  quoted word like `-m "fix it"` stays exact. Settings lists the rules,
  each with a remove button. The approval panel offers the same rules as
  **Trust…**, and it also approves: a rule does not re-check an approval
  already pending. That is how a subagent's shell command, which has no row
  in the timeline, is trusted (D63).
- The server reads rules per approval through a new `events_type`
  expression index; no cache to keep coherent.

**Known gap:** a rule on `cd` makes later path checks in the same line
relative to the wrong directory. Trusting `cd` is trusting where it goes.

**Rejected:**
- Generalizing a refused command into a pattern: guessing intent (simple
  over smart).
- Rules in a file in the workdir: the agent could edit its own trust.
- A wrapper special case (`timeout 60 cargo test`): a literal rule
  `timeout 60 cargo test` covers it.
- Per-session or per-workdir scope: not needed yet; it can come later as
  an optional field.

**Deferred:**
- The TUI's way to add and list rules.

## D62. Deleting a session erases it on the server (v41)

D6 kept every session on the server forever, so deleting one left its
events, blobs and agent transcript there for good. A device that deletes
a session means it to be gone everywhere, so the server erases it.

**Decided:** `DeleteSession { session_id }` is accepted for a known session
with no running turn, no message or setting request the supervisor has not
handed to its agent, no unfinished shell run, no open approval or question,
and no worktree still on disk (one its `RemoveWorktree` has not removed).
The first of those that holds refuses it, as `TurnRunning`, `ShellRunning`,
`ApprovalPending` or `WorktreeNotRemoved`; an unknown session is
`UnknownSession`. Archived is not checked here: the client deletes only an
archived session. An accepted delete, in one transaction, frees nothing:
- marks the session `requested` (`sessions.deletion`). Every later command
  on it is `UnknownSession`, and it is in no storage report. The supervisor
  still lists it, so it can finish the erase, and appends for it still
  succeed.
- logs `SessionDeleted { by }`: the tombstone, the one event of the session
  that is not erased.

The supervisor erases the session once it has read the tombstone and nothing of the session runs, starts or stops: queued work is dropped, a running agent is stopped (its exit is logged, then erased), and a restart finishes a deletion it had not.
The supervisor deletes the agent's own transcript of each of the session's conversations (`AgentAdapter::forget`; for Claude Code `<projects>/<dir>/<id>.jsonl` and `<id>/`, which Claude otherwise keeps forever), except a context moved to another session, which that session still forks (D30). Best effort: a conversation already gone is not an error, and a failure is logged, so the erase always runs. It runs before the erase, so a restart repeats it.
Erasing, in one transaction:
- erases the session's events in place. Each keeps its seq, session,
  time, command and context, and its kind becomes `Erased`. The log stays
  contiguous (`EventLog::read` rejects a gap), so the rows are not removed.
  The `session_created` and `worktree_removed` rows stay: the worktree state
  of other sessions at a path is read from them. So does the tombstone, and
  so do its `models_offered` events: the newest offered model list is the
  server's, not the session's.
- deletes the blob rows its events name, and its `event_blobs`,
  `workdir_answer_blobs`, `open_calls`, `supervisor_held`, `approvals` and
  `shell_runs` rows. An event blob is never shared (D44), so its file goes
  too, once the erase commits. A workdir blob is shared by content, so it
  stays until the workdir collection finds nothing names it.
- clears its contexts' `agent_state` resume handles, except a context moved
  to another session.
- marks the session `erased`. Its `sessions` and `contexts` rows stay,
  because other rows reference them. Appends for it are refused from then
  on, and it is in no session list.

The delete is irreversible.

Compaction is the explicit `POST /v1/storage/reclaim` (`VACUUM`), never automatic: `VACUUM` blocks writers and needs free disk about the size of the database, so it runs only when asked.

## D63. Approvals are answered from one page

An agent can wait on an approval in any session, and a subagent's shell
approval has no row in the timeline. Answering one meant opening its
session, so an approval in a long run could wait unseen. The Approvals page
lists every approval this device can answer, from every session, and
answers it there, without opening each session.

**Decided:**
- Oldest first, each with its session's title and an Open button. Its
  panel is the approval panel (Approve, Deny, Always allow, Trust…), so an
  answer goes as it does in the session and carries that session's id.
- A question is listed but not answered there. Its options and draft are
  the session's, so the item says where it is answered.
- The facts come from the replica on demand, not from a new store table.
  The page reads a session's events only while it is shown, and only for a
  session with a pending approval it holds no facts for. A request missing
  from those events is cached as unknown, so it is not read again. No
  store or wire change.
- Facts are cached raw, and the input's blob state and this device's answer
  are read when the page is drawn, so they stay live.
- The app bar's bell opens this page. Ctrl+G still opens the next approval,
  for the one-key path.

**Rejected:**
- Persisting approval facts in the store: a schema change to keep a second
  copy of what the replica already holds.
- Answering questions on the page: their options and draft belong to the
  session.

**Deferred:**
- The TUI's page. Its Approvals screen only counts them.

## D64. Notify when an agent goes idle

A turn or background job left running ends unseen, and nothing says it
ended. A session's agent going from working to idle now rings once, on each
device that saw it work. The count and the sessions are the core's
`Attention::idle_alerts` and `idle`, so every head rings alike.

**Working** is a foreground turn, a pending approval, or a background task
that is not ambient (`SessionSummary::busy`). **Idle** is no work at all.
Schedules (loops: `/loop`, `CronCreate`) and ambient tasks are not work
(user decisions, 2026-11-17). This is separate from D51's display rule,
which still shows a session with only schedules or ambient tasks as working.

**Decided:**
- Only work this device saw. A session counts as seen working if it was busy
  in the stored replica at `Model::new`, or became busy after an event folded
  while the link is `Online`. Nothing counts while catching up or offline, so
  a fresh device's first sync alerts nothing, while a turn this device saw
  start and that ends while it is offline alerts once the catch-up brings the
  end. A resync (`Client::resync`, which calls `Model::reload`) keeps the set
  and does not seed it, since it can run mid-catch-up. A replica reset for a
  new server (`Model::replica_reset`, also used by a lost history) clears the
  set and `idle`.
- Settled per batch (`note_went_idle`, at the end of each applied batch). A
  seen session that is no longer busy leaves the set, and rings only if
  settled: log `Idle`, not stopped, not deleted. Stopped, errored and deleted
  sessions never ring. A session that works again, is deleted or is gone
  leaves `idle`.
- In memory only: nothing stored, no migration, no protocol change. A restart
  forgets what it saw: a turn busy at start alerts when it ends, while one
  that ended with the app closed does not.
- Heads: `IdleWatcher` (`skywave-present`, `policy/alert.rs`) counts from 0,
  like the shell watcher, and turns growth into one notice per session,
  `agent idle · <title>`. The hub posts it as `Notify` with `Kind::Idle` and
  dismisses it once the session works again or is gone.
- Switches, all on by default (user decision): `Prefs.notifications` in
  `skywave-gui.json` holds `{ all, approvals, idle, shell }`. An older file
  without the field keeps them on. (Since D72 they are rows of the replica's
  `settings` table, and the file is moved in once.) A notice posts only if `all` and its kind
  are on. The switches stop new notices only: dismissals and watchers go on,
  and the hub-stopped notice is not affected. They are edited on the
  Settings → Notifications page.
- Android: the idle notice has its own `activity` channel ("Agent activity",
  default importance), not the `approvals` one (high). Android fixes a
  channel's importance once it is created, so the idle notice cannot share
  the urgent channel without being urgent too.

**Rejected:**
- Schedules and ambient tasks as work (user decision, 2026-11-17): a loop
  never ends on its own, so counting it would mean the alert never comes.

**Deferred:**
- error notifications: an errored session does not ring (task b75f0a);
- TUI parity: the TUI has approval and shell alerts only, no idle notice
  (task d04c64).

## D65. Driving an app's screen from a device (v42)

A device clicks through an app under development on an Android device or
emulator attached to the server: list devices, capture the screen, tap,
swipe, type text, press keys, install an APK, launch and stop an app. The
daemon's screen runner (`crates/skywaved/src/screen/`) does it beside the
shell runner (D35); `[screen] enabled` turns it on.

**Security.** Off by default, with the same power as `[shell]`: any paired
device can install and run code on the attached device.

**Captures, not a stream.** A screenshot is a blob, and an input is a
command. A live video stream would make the UI wait on the network, the
thing this product avoids. After every action but a device listing the
runner takes a fresh capture: scaled so its longest side is at most 1280 px
and JPEG-encoded (quality 70, about 100-200 KB), or the full-resolution PNG
when asked (`full`). A capture whose pixels equal the latest is not stored:
the outcome says `Unchanged` and names the latest capture.

**Aimed at a capture.** Every input that depends on what is on screen (tap,
swipe, text, key) names the capture it was aimed at (`aim`, the id of the
request that produced it) and gives coordinates in that image's pixels; the
server scales them to the screen. An input aimed at anything but the
device's latest capture in that session is refused as stale: at accept
(`ScreenStale`) and again when the runner reaches it (`Stale`). The user
re-aims on the new image. This is a definitive signal, not a timeout, and it
is also the outbox rule: a tap queued during a long drop is refused, never
applied blindly to a screen that moved on. **Rejected:** applying a stale
input and flagging it (a tap lands on whatever is there now); an outbox
expiry (a guess).

**One at a time, at most once.** One FIFO for the whole server, one action
at a time. `ScreenRequested` is logged by the command and `ScreenDone` by
the runner; there is no "started" event, so at start every request without
a `ScreenDone` is settled `Lost` and never run again, and disabled, the
runner settles them `NotStarted`.

**Per session.** Screen events live in a session's log like shell runs, so
replication, sync and blob GC are the session machinery. The attached device
is a field of each action (its serial). **Rejected:** a server-wide screen
(a new non-session event stream through every layer).

**Captures pile up.** The server keeps the newest 20 capture blobs per
session, and never a device's latest (inputs may still aim at it); a
`ScreenDone` deletes the older ones in its transaction and lists them in
`pruned`, so devices drop them with no deletion event per blob. A low
disk refuses new requests (`DiskLow`, D40) and fails one the runner reaches
(`Failed`): an input is cheap to redo.

**Backends.** A backend trait hides the platform; Android (adb) is the
first. adb calls time out (30 s, 300 s for an install) and fail the action.

**Devices.** Three rules for the replica. A queued screen action has no
expiry: the server's `ScreenStale` at accept is the stale signal. A
`ScreenDone` lists the captures it pruned, and they become `Deleted` fates,
purged as `BlobDeleted` is. The open session's latest capture of each device
downloads eagerly, whatever the blob policy. Hello advertises `[screen] enabled`
as `HelloResponse::screen`, so heads hide the screen entry on a server that has
it off; `ScreenDisabled` still refuses a command sent anyway (from an old
replica, say).

**Deferred:** an iOS simulator backend (needs `skywaved` on macOS) and a
low-fps live mode for good links.

## D66. One search page, over every session or one

A session's search and the search over every session are one page with a
scope. Its controller (`skywave_pages::pages::search`, D72) holds the query
and the newest results; the worker runs each search in short steps. A hit opens its session at the item, and the in-place
search marks the matches there, so the results only lead into a session.

- **One system for both scopes.** What is searched, the cap, the order and
  the partial note are the same whichever scope is open, so they cannot
  drift apart.
- **Short steps.** The worker searches in steps, when nothing else is
  queued, so sync and the pages wait at most one step. A step searches one
  session, but stops before the next item once it has read 2 MiB of
  downloaded output heads (`search::SEARCH_STEP_HEAD_BYTES`), and the next
  step goes on in the timeline it kept, so the hits and their order are
  those of one pass. A bound by bytes, not by outputs, holds for small
  heads and for the slow char-by-char fold alike. A new query, scope, close
  or stop drops the search under way, and the session it was partway
  through with it.
  Measured 2026-12-25 (dba756, 391582c6) on a session as large as the
  largest real one (4.5 MB of event JSON): one step holds the worker 128 ms
  on the OnePlus 6 (43 ms on the maintainer's machine), plus about 39 ms
  (17.5) for each downloaded output whose 1 MiB head it reads, so 916 ms
  with 20 outputs and 4.08 s with 100. Past about three outputs a step keeps
  a tap waiting longer than the 250 ms of DESIGN-PRINCIPLES rule 6, so the
  output heads are to be read a few a step (f0f3fa). Most of that was case
  folding; with an ASCII query folded byte by byte (c5c7f8) the step costs
  68 ms on the phone (10.4 ms on the machine) plus about 7.7 ms (1.46) an
  output: 224 ms with 20, 842 ms with 100, under 250 ms up to about 23.
  Jumping to the query's first letter with `memchr` brings that to 63 ms
  (12.2) plus about 6.1 ms (1.08) an output: 186 ms with 20, 675 ms with
  100, under 250 ms up to about 30. With the 2 MiB step bound (f0f3fa) the
  slowest step at 0, 20 or 100 outputs is 62-66 ms on the phone (16 ms on
  the machine) for an ASCII query and 125-135 ms (61) for one folded char by
  char, whose first step builds the timeline; the whole search takes as long
  as before (658 ms and 4.08 s at 100 outputs, in 51 steps).
- **Bounded.** At most 200 item hits (`search::SEARCH_HITS_MAX`), with `more`
  when the search stopped there. Session hits come first, items newest first.
  Only the main timeline's logged items are searched: not subagent items and
  not pending ones.
- **Dart waits for typing to pause.** The search runs 250 ms after. The worker
  keeps no timers, so the wait lives in the page.
- **GUI only for now.** The TUI keeps its `/` search. It gets the page when
  someone needs it.

## D67. A device's defaults for new sessions (v44)

A person who always wants a new session to start in plan mode, or with the
safety check on (D59), should not have to set it each time. The defaults
belong to the device that the person set them on, and every session that
device creates starts with them.

**Decided:**
- Two defaults, the permission mode (`default_mode`: one of the modes the
  server offers, or the agent's own) and the safety check
  (`default_safety_check`). The core keeps them per device in its
  `settings` table (`SetDefaultMode`, `SetDefaultSafetyCheck`). A replica
  reset keeps them, as it keeps every setting.
- A bypass default counts only where the server allows bypass (D38). The
  core sends no mode where it does not, so the create is not refused, and
  the stored default stays bypass: it applies once the server allows it.
- The core sends both on every `CreateSession` and `CreateSessionLike`
  (`CommandKind::CreateSession { mode, safety_check }`, wire v44; v45 adds
  the `session_id` the create is made under, D68). A create that adopts an
  outside conversation sends no mode, since the server refuses one.
- The server refuses a bypass `mode` unless `[agent] allow_bypass` is set
  (`BypassDisabled`), and a `mode` with an adopted `conversation`
  (`BadConversation`). Both are refused before anything is logged, as any
  rejected command.
- The create logs its starting events in order: `SessionCreated`, then
  `SafetyCheckSet { on: true }` if the check starts on, then
  `PermissionModeRequested` if a mode was given, the last of them naming
  the command. An adopting create logs its `SafetyCheckSet` right after
  its `SessionCreated`, before the imported history.
- A mode starts the agent at once, as a mode switch on a fresh session
  always did. Bypass still never starts a launch (D38): the agent is
  launched with the opt-in and switched. Without a mode the agent starts
  on the first message, as before.
- Settings → New sessions sets both: a permission-mode picker (the agent's
  own first, then the offered modes, bypass confirmed first) and a
  safety-check switch.

**Rejected:**
- A server-wide switch: D59 rejected it, "Trust is per session and its
  workdir". A default on one device is still a choice the person made for
  the sessions of that device.
- Defaults synced through the server. That needs a server-side setting, its
  own events and sync, and the person asked for this device's setting.

**Deferred:** the TUI's way to set both defaults. The core and the wire
already carry them.

## D68. A session opens before the server creates it (v45)

A create used to show nothing until the server answered, and on a bad
network that answer can be slow or never come. A person who starts a
session should see it at once and write in it, offline too. So the device
names the new session itself, and its page opens before anything is sent.

**Decided:**
- The device mints the session's id (a UUIDv7) and sends it in
  `CommandKind::CreateSession { session_id, .. }` (wire v45). The server
  creates the session under that id and refuses an id already used,
  deleted ones included (`RejectReason::SessionExists`). The rest of the
  create is unchanged: its refusals, its events and the defaults of D67.
- The core's store step v44→v45 gives each create still in the outbox the
  id its logged events carry, or a fresh one. The server's step is a no-op.
- `CreateSession` and `CreateSessionLike` (from a list or the source
  session) open the new session's page at once. Until its `SessionCreated`
  is in the replica the session is creating (`SessionView.creating`): it
  takes `SendMessage`, `SaveDraft`, `Attach` and `AttachFile`, and nothing
  else. A message sent meanwhile queues behind the create. The outbox is
  FIFO and the server serial, so the message lands after the session.
- A refused create keeps its page. Dismissing it, refused or still queued,
  withdraws its queued messages too, drops the session's drafts, and leaves
  the page. Back leaves a creating page as it does any other.
  `Action::RecreateSession` asks again
  under the same id and re-queues its refused or queued messages behind the
  create, in their order.
- A fresh session's timeline starts with `Entry::Created` ("Session created
  · <workdir>"), so the page has a first row before the server answers.
- The GUI draws a creating session with `AgentState::Creating` (the
  `pending.svg` icon) in its header and on its list row, not a spinner. A
  refused create has a row at the top of its page with Recreate and
  Dismiss; Recreate opens the create dialog on the page, prefilled. A queued
  create has Dismiss alone, and a creating row in the list reopens its page.
  The TUI shows a creating line at the top of the page, and its keys work in
  the timeline: `R` recreates a refused create, `Del` dismisses one that is
  queued or refused.

**Why:** a create that waits for the server's answer blocks the person on
the network, and offline it cannot start at all. Writing at once keeps the
person in the session. The core needs no hold on the messages: the outbox
sends oldest first with one command in flight, and the server takes
commands in that order, so a message queued behind a create always lands
after it.

**Rejected:**
- Server-reserved ids: a `ReserveSessionId` command and a stock of ids on
  the device. That costs a round trip and server state, and a create offline
  fails once the stock is empty.
- Holding a create's messages in the core until the create lands. That is
  more state, waits a round trip, and breaks the plain FIFO outbox that
  orders them.

**Deferred:** workdir completion in the recreate prompt. The core completes
workdirs on the session list only.

## D69. Speech to text through the server (v46)

Typing a prompt on a phone is slow, and speaking it is not. A device
records, and a speech-to-text provider turns the recording into words. The
provider may be a paid API (OpenAI, OpenRouter, Groq) or a model on the
server's own machine, and a paid one needs a key.

**Decided:**
- The server calls the provider, never a device. Its `[transcribe]` table
  is the one place holding the provider's address and key, so no secret
  is copied to every phone and changing the provider touches one file.
  `hello` says whether the server transcribes (`transcribe`).
- Two providers. `url` + `model` is any OpenAI-compatible
  `audio/transcriptions` API, which covers the hosted APIs and the local
  servers (whisper.cpp, faster-whisper, LocalAI). `command` runs a program
  with the recording's path and takes its stdout, for anything else. The
  key comes from `api_key_file` or `api_key_env`, read at startup; the
  config never holds it.
- The recording travels as an upload (`PUT /v1/attachments/{sha256}`): it
  resumes over a bad link and is checked against its hash. `POST
  /v1/transcribe { audio }` names it by that hash.
- A transcription is a job keyed by the recording's hash. A request that
  waits too long is a 503 while the job goes on, and a retry joins it or
  gets the transcript, kept an hour. The hash, not a timer, decides what
  a retry sees.
- The recording is thrown away once it has a transcript. A failed one stays
  staged for a retry, and staging's eviction removes it if none comes.
  Nothing about a transcription is stored or logged as an event.
- The words go into the composer, at the cursor, for the person to read
  and edit. Nothing is sent on its own. The hub puts them in, since it
  holds every keystroke; a draft rewritten by the core would drop the ones
  not saved yet.
- On the device a transcription lives in memory, one per session, and the
  core owns the recording's file until it ends. The engine retries over a
  bad link until the server settles it.
- Android first. The GUI records AAC in an M4A file (mono, 16 kHz,
  32 kbit/s), which every provider takes.

**Why:** one place for secrets and config is the point of having a server.
The OpenAI request shape is what the hosted APIs and the local servers all
speak, so one client covers both kinds. Reusing staging gives resumable,
verified uploads for free, and keying the job by hash makes a retry after
a dropped reply cheap and exact. A transcript is a guess at what was
said, so the person checks it before the agent acts on it.

**Rejected:**
- Devices calling the provider directly: the key would live on every
  device, and a local model on the server would be out of reach.
- Sending the audio to the agent: Claude Code takes no audio, and a
  transcript the person never saw would be sent as is.
- The core appending the transcript to the stored draft: simpler, but the
  refill it causes replaces keystrokes the GUI has not saved yet.
- Storing recordings or transcripts in the log: they are a step in writing
  a message, not part of the session.

**Deferred:** a microphone in the TUI, and on desktop and iOS in the GUI.
Keeping a recording across an app restart. Proxies and redirects for the
API client.

## D70. A context's agent conversation id reaches devices (v47)

A context runs its own agent conversation, and the agent's own id for it
(for Claude Code, the CLI's session uuid) is what finds that conversation
outside Skywave: a person resumes it in the CLI, archives it or looks for
its transcript. The id lived only on the server, inside the resume handle
the adapter keeps (D3), so no device could show which conversation a
session ran.

**Decided:**
- The server logs `AgentConversation { conversation }` in a context when
  its agent first reports a resume handle naming a conversation, and again
  whenever that id changes. It is neither notable nor activity: it adds no
  timeline item and moves no `last_activity`. Core keeps the newest one as
  `ContextView::conversation`.
- Only the adapter reads the id out of its handle:
  `AgentAdapter::conversation(handle)`, an associated function, so the
  server core never learns a handle's shape.
- The id is trimmed, and one that is then blank, longer than
  `limits::CONVERSATION_ID_MAX_CHARS`, or holding whitespace or a control
  character is not logged.
- The server keeps the last id logged for each context
  (`contexts.conversation`, schema v29), so a resumed process reporting the
  same handle logs nothing. Erasing a session (D62) clears it along with
  the resume handles.
- A database from before v47 has contexts that hold a handle and no logged
  conversation. At startup the server logs one for each, through the
  adapter, once.
- v47 stores nothing new: the event is a new kind, and every stored event
  reads back unchanged (D43).

**Why:** A logged event keeps the replica whole. A device has the id while
offline, as it has every other fact of the session, and no query or round
trip is needed to show it. `conversation` is D32's word for the agent's id
of an adopted conversation, so the wire and the docs name the thing one
way. The event carries the id and not the handle, because the handle is
the adapter's own state and may hold more than the id; a device needs only
the id.

**Rejected:**
- An on-demand query for a context's id: the replica works offline (D6),
  and a page would wait on a round trip for what the log already holds.
- A protocol step in `db.rs` that fills the column for old data: it would
  have to know Claude's handle shape, which D3 keeps in the adapter. The
  startup backfill goes through the adapter instead.
- Sending the whole resume handle: it is the adapter's own state, and a
  device needs only the conversation id.

## D71. Big blocks and messages open fullscreen in Dart, over the session

A table, a code block or an agent message worth reading opens in a
fullscreen dialog over the session (`showDialog`, root navigator), not as
a screen the hub chooses. The view shows blocks Dart already holds, so it
adds no state to Rust, and the timeline stays mounted under it: back
returns to the same place. It opens zoomed out to fit the screen's width.

**Why:** the view is geometry, which D23 leaves to the head; a screen in
the hub would make Rust track a transient view and rebuild the timeline
on return.

## D72. The GUI moves to the core → hub → head architecture

The GUI stack is rebuilt on `ARCH-CORE-HEAD.md` (user decision, 2026-12-22):
one page controller per page in Rust, one `<Page>Intent`/`<Page>Shown` pair
per page, a hub that only maps, one worker thread that owns the pages, and
failures shown on the page they belong to. It amends D2, D16 and D23 and
replaces most of D24; each says how.

**Decided:**
- **Crates are named for the one thing they know** (user decision), in the
  roles of `ARCH-RUST-WORKSPACE.md`:
  - `skywave-replica`, formerly `skywave-core`: the device's copy of the log
    and the outbox, its storage and its pure rules. One crate, because
    applying a batch changes events, outbox and blobs in one transaction.
  - `skywave-sync`: keeps the replica in step with the server (reconnecting,
    pulling, sending the outbox, blob transfers).
  - `skywave-replica-https`: the HTTPS connection to the server, an adapter.
  - `skywave-present`: the display rules both heads share, as before.
  - `skywave-pages`: the GUI's page controllers, and the concepts that need
    present's rules (`link`, `alerts`) or that its pages share
    (`preferences`, what the user chose on this device). Apart from the replica because the
    TUI needs the replica without them. Where the file says
    `core/src/pages/<page>/`, read `crates/skywave-pages/src/pages/<page>/`.
- **Sync** (user decision) follows C5 and C7 as written, in two parts. What to
  do next (reconnect, wait, send again, give up, settle) is pure rules in the
  replica crate, tested with plain values. `skywave-sync` has the runtime, so
  it is the edge: it reports what happened and carries out the answer. It has
  no access to the replica. The worker hands it a start position and commands
  already claimed on disk; it sends back events, answers and failures as
  requests, and the worker writes the replica. Server answers a page asked
  for carry their request id, and stale ones are dropped.
- **The architecture file is not changed to fit the code being refactored**
  (user decision). Where today's code breaks a rule, a task fixes the code.
- **The session page** (user decision) starts as one controller with one
  `SessionIntent`/`SessionShown` pair, covering the frame, composer,
  timeline, shell and app screen. It is split only once its state is big,
  its parts update unrelatedly and a clean cut shows. There are no timeline
  diffs; they may return only after a split, as an optimization.
  Amended 2026-12-25 (bde6fc, the user): the timeline splits off, and row
  diffs return on its channel. Measured on the OnePlus 6 in profile mode
  (e681ca52), each agent event costs the UI thread, at the p50, about 30 ms
  at 500 events, 40 ms at 2,000 and 100 ms at 10,000 (decode 56, the page's
  deep `==` 12.5, the frame 28 to 45). Decoding the whole screen and
  comparing it grow by about 18 µs a row and are most of the cost on a long
  session, and only diffs remove them. Rust's side adds about 55 ms on a
  Pi 5 at 10,000 events (0491e4dd). The rows and the search stay on one
  channel, since a jump's expand and unfold need both (1ee34533). The
  frame's own floor, about 27 ms at any length, is a separate problem
  (d65512).
  Done 2026-12-26 (3d1bc6) as an output split, not a controller split
  (the user): `SessionPage` stays one controller with every intent, since
  a row's actions are tied to the composer, the Shell tab and the ask, and
  every row guard reads the screen's rows. Its rows and search leave
  `SessionShown` for a second signal, `TimelineShown`: one intent channel
  and two shown channels, a stated deviation from C2's one pair. A `Reset`
  with every row follows each `Open`, then a `Patch` of splices from the
  rev Dart holds, or nothing; a Dart page that sees a patch on another rev
  sends `Open` again. The hub sends it before the `SessionShown` of the
  same answer: rinf posts every signal from Rust to one Dart port under one
  lock (rinf 8.11, `send_rust_signal_real`), so signals out, unlike
  intents, keep their order across types. Measured per event, p50: the hub
  sends about 1.5 KB at any length (was 88 KiB at 500 events, 1,772 KiB at
  10,000). On the OnePlus 6 in profile mode, three runs, decode is 0.12
  to 0.18 ms and take 0.13 to 0.22 ms at 500, 2,000 and 10,000 events
  alike (were 3.9 / 15.7 / 56.5 and 1.4 / 3.1 / 12.3); the frame stays at
  25 to 28 ms. The
  hub's side, release, machine / phone: building the screen (synced) 0.8 /
  8.1 ms at 500 events and 16.8 / 102 ms at 10,000; mapping and
  serializing, now with the row diff, 0.07 / 1.0 and 2.5 / 13.6 ms (was
  0.12 and 2.6 on the machine). Building the screen is now the cost that
  grows, on the worker.
  The frame's floor went 2026-12-26 (d65512). It was not the rows: the
  page rebuilt whole for each `SessionShown`, which the hub sends with
  every change of the rows, mostly equal, and each rebuild built every row
  in view again. Dart now skips a page equal to the last, builds the
  composer again only when its fields change, and keeps a row's widget
  while the patch keeps its object. On the OnePlus 6 in profile mode,
  semantics off, a frame per event is 6.8 to 8.0 ms at the p50 at 500 and
  2,000 events and 7.2 to 15.3 at 10,000 over three runs (was 16.1, 16.8
  and 29.7); the earlier 25 to 28 ms counted the semantics pass that
  `testWidgets` turns on.
- **The workdir page's text has a signal of its own** (7e2d04, the user,
  2026-12-30): the second output split, as the timeline's: `WorkdirPage` stays
  one controller with one intent channel, and the text of the diff or file
  shown leaves `WorkdirShown` for `WorkdirTextShown`, sent whole, once per blob
  shown, before the screen that names it. C2's conditions held: the text is up
  to 1.26 MB, a download's count moves the screen once a second and never the
  text, and the lines were one field. Decoding them with every screen took
  20 to 24 ms on the OnePlus 6 (e485f04c). No window of lines and no diff: the
  cut ends the repeated decoding, and a selection still spans the whole text.
- **Ordering.** rinf orders signals only within a type, so:
  - `DraftEdited` names the `draft_rev` its composer was filled at; an edit
    on an older revision changes nothing. This stops a late keystroke from
    overwriting a queued message just taken back into the draft.
  - While the app is backgrounded the worker saves a draft edit at once, so
    an edit that arrives after `AppBackgrounded` is not left to a debounce.
  - Each page's `Open` carries the hub's failure epoch, and each forward
    task drops its own channel's intents until an `Open` of the current one.
    `Open` also takes over `AppReady`'s resend (D27).
- **Notifications** (user decision). An `alerts` concept owns the watchers
  (D64), the preference check and the ids it posted. It runs on every sync,
  with or without a page open, and sends one `AlertShown`. Dart turns it
  into a notification or a dismissal.
- **Signals of no page**, which C2 asks the project to name (coreaudit-15,
  2026-12-25): `AlertShown`, decided by the `alerts` concept, and
  `BackgroundServiceShown`, what the preferences ask of Android's
  stay-connected service (D21); the hub's `run::Recovery` also asks it to
  stop when it gives up. Dart performs each and keeps nothing. `Booted`,
  `BootFailed` and `HubFailed` answer the boot and the hub's failures (C6,
  C7), and `LifecycleIntent` is the one channel in of no page.
- **The link banner** is a page of its own, `LinkIntent`/`LinkShown`.
- **Page lifetime.** A page opens and closes with its widget. The widgets of
  the link banner and the session list live as long as the app.
- **Navigation** is Dart's (`ARCH-CORE-HEAD.md` C11), no longer the core's.
  Dart's route stack holds only Dart's pages. The stack is Dart state that
  lives as long as the engine; no route is stored.
- **Problem text** is the core's English `Display`; the app has one language.
- **Reference page** (user decision): worktrees moves first, and is named the
  reference once it is finished and CI passes.
- **The TUI** keeps `Core::subscribe` and `ViewState` until it is ported,
  last. Retiring the GUI's old stack leaves them in place.
  Amended 2026-12-24 (corehead-26, -73, the user): both went before any
  port. The TUI reads the core again when `Core::changes` moved, into its
  own `Snapshot` of the replica's `screen()`, `link_facts()` and
  `attention()`; the replica's `Screen`, `Route` and `Action::Back` stay for
  it. Porting it onto `skywave-pages` is a decision of its own, filed apart.
- **The app's lifecycle stays on the hub's loop**, an exception to C6 and
  C7 (coreaudit-07, 2026-12-24). Who holds the link (`lifecycle::Awake`:
  on screen, the background service) and what a hub failure does
  (`run::Recovery`: wait, restart once off screen, give up) are pure rules
  with plain tests, but they live in the hub and run on its tokio loop, not
  in a concept on the worker. Both must outlive the worker: a failure
  restarts off screen from the holders the failed loop had, and the
  engine's `suspend`/`resume` must still follow the app while the worker is
  gone. The worker hears only the outcome, `OnScreen` and `RetryNow`.
  Everything a failure posts is still worded by a concept
  (`alerts::stopped`).
- **A follow sends only a screen that changed**, an optimization C2 asks
  the project to name (coreaudit-11, 2026-12-24). A page's `synced` may
  answer `None` when its screen is the one it last answered with: a working
  agent changes the replica all the time, and most pages' screens seldom
  move with it, so sending each again would rebuild every open page in Dart
  per event. Such a page keeps its last screen to compare; a screen it
  sends is still whole, never a diff. The reference page always answers.
- **The crop page is handed its title** with the blob's id, an exception to
  principle 10 (coreaudit-11, 2026-12-24). What an output is called depends
  on where it was opened: a timeline item's title, a run's command, or a
  storage row's name, which comes from the server's report that the storage
  page holds, for a session that may not be on this device. No shared
  concept can load it. The page cleans the title and uses it only in its
  own sentences.
- **The workdir page reads its text on the worker** (019e2a, 2026-12-25).
  Its `follow` reads the shown diff or file once per blob, up to 1 MiB and
  20,000 lines. Measured (08d062b4), that read takes about 31 ms on the
  OnePlus 6 (41 at most) and 2 ms on the maintainer's machine, well inside
  the 250 ms a tap may wait (DESIGN-PRINCIPLES rule 6). So it stays on the
  worker, and is not moved off it the way crop's `ReadLines` is.
- **Migration** goes page by page. The new worker runs beside the old
  `Head` over one replica, and each step deletes what it replaced, so the
  app works at every commit.

**Crates beyond the file's list:**
- `skywave-sync`: `tokio`.
- `skywave-replica-https`: `hyper`, `hyper-util`, `http-body-util`, `bytes`,
  `tokio`; `rustls`, `rustls-pki-types`, `tokio-rustls`, `rcgen` (mutual TLS
  with the pinned CA, D9); `libc` (socket options); `zstd` (D45).
- `skywave-replica`: `rustls-pki-types` (checks a server name and reads the
  certificates of a PEM; no TLS); `libc` (the data dir lock); `chrono` (wall-clock times
  from the wire); `image` (image attachments; it runs in a plain test, so it
  needs no adapter); `uuid` (command ids).
- `skywave-pages`: `skywave-proto` (the answers of a page's own server
  requests), `skywave-safety` (the simple commands of a shell approval),
  `chrono` (when the agent's login expires), `thiserror`, `tracing`.
- `skywave-present`: `pulldown-cmark` (markdown blocks, D48), `chrono`
  (durations and ages).
- `hub`: `skywave-version` (the version it gives the settings page, so
  that only binaries rebuild on each commit), `tracing-subscriber` (it is
  the composition root). `chrono` and `uuid` only as dev-dependencies, for
  the views and replies its tests build; it parses the ids Dart sends
  through their `FromStr`.

**Why:** in the D24 design the hub grew into the place where decisions are
made (`Head` holds about 30 fields of page state, runs the policies and
decides notifications), no page can be followed from tap to screen, and one
page's failure shows as a snackbar over another.

**Rejected:**
- A sync engine inside the core, or a replica it writes behind its own lock,
  as exceptions to C5 and C7 (user decision): they describe the code before
  the refactor. A page's long work that would hold up the worker, and so the
  link, becomes a job (C9) when its length lies outside the replica: the
  server, a file, a small copy. Work whose length is reading the replica is
  not one. Its copy would itself be read on the worker, and a read on another
  thread would still hold the one connection. Giving this device's free space
  back, reading its storage report, and the search page's search (D66) run on
  the worker in short steps. The search takes one session a step, or part
  of one with many downloaded outputs (2 MiB of their heads a step, D66),
  whenever nothing else is queued. Measured on a real replica (174 MB, 135k events,
  119 MB of event JSON, 332 sessions, largest 4.5 MB), a copy would decode all
  119 MB at once, while a step reads one session. (Amended 2026-12-24,
  coreaudit-04, the user.)
- Keeping the timeline diffs as an exception from the start (user decision):
  one shape first, and an optimization only where it is shown to be needed.
- Controllers inside the replica crate: the TUI would carry the GUI's pages.
- `app` or `client` as a crate name (user decision): too broad. One looks for
  application logic in `app`, and both heads are clients.
- One cut-over at the end: the app would not work in between.

## D73. Screens stay whole; what a change touched and what a widget shows decide the work

Every change to the replica had each open page build its whole screen again,
and Dart build every widget in view for each screen it took. perf-03, 04, 07
and 19 each fixed that for one page, so the design itself was put to the
question (perf-22 `7121b3`, perf-23 `2b4f22`; user decision, 2026-12-27).
Measured on the OnePlus 6 with prototypes, medians.

**Decided:**
- **C2 stays.** A page answers with its whole screen. The timeline's
  `Reset`/`Patch` (D72) stays the one named diff.
- **A list derives in one pass.** What a view reads of the outbox per
  session is looked up in an index built once per call, never scanned per
  row. The session list at 330 sessions and 10,000 answered commands: 265 ms
  to 5.7 ms.
- **The replica says which session a change touched**, as a version per
  session and one for everything else, beside `Core::change_count`. The
  worker leaves the session page alone while its session's has not moved, and
  the session info page while its own has not (perf-35 `b8056e`).
  Until then an event in any other session builds the open session's whole
  timeline to send nothing: 101 ms at 10,000 events, 5.6 ms without. A write
  counts as touching everything unless its path says otherwise. A batch
  does when it brings what other sessions show (offered models, safety
  rules, shell history, a dropped session, a deleted or cropped blob, a
  session's new title, which a moved context's other end names), and it
  touches the session of each accepted command whose seq the cursor passes.
- **Dart keeps a part's widget while its data is equal**, with one shared
  widget around each row and section, compared by the bindings' `==`.
  Flutter skips a widget that is the same object, and only the rows in view
  are compared. The session list at 330 sessions: 1,876 elements built per
  change to 776, a frame 19.4 ms to 11.1 ms. With the page's frame and scope
  bar kept too (perf-21 `e405bb`): 300 elements, 7.0 ms, p90 13 to 17 ms.
- **A covered session list is sent nothing**, as the session page already is
  not (`Cover`): it lies under the session page most of the time. Uncovered,
  it opens again and gets a fresh list, so going back can show the older one
  for a moment.

**Rejected:**
- Rebuilding only the touched rows of a screen, or keeping each session's
  derived state in the model: a new invariant over every outbox write,
  settle, cursor move and resync, to save the few ms the index leaves.
- Rows with an id and a revision that Dart keeps by id: `==` gives the same
  skip with nothing added to the signals.
- `Reset`/`Patch` for every keyed list: beyond the kept widgets it saves the
  decode alone, 3 to 4 ms at 330 rows, for revisions and re-sync rules on
  each page.

**Left as is:** an event in the open session itself costs about 120 ms at
10,000 events, under the 250 ms bound (perf meta, follow-up 03).
