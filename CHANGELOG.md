# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0,
a minor version may break the wire protocol or stored data; an upgrade
migrates the stored data (see the README).

## [Unreleased]

## [0.6.2] - 2027-01-02

The wire protocol is unchanged (v48): this app and a 0.6.0 or 0.6.1 server
work together, and so do a 0.6.2 server and a 0.6.0 or 0.6.1 app.

### Changed

- A shell run marked lost no longer says that the server restarted, which
  was not always so. It says that the server lost track of it.

### Fixed

- The app stopped responding a moment after you typed a draft. 0.6.1 did
  this on every draft; no release before it did.
- When a part of the app fails in the background, the Restart page shows at
  once. Before, the app could stay on screen and answer nothing.
- On Android, after a back swipe closed Settings or another page, that page
  could fail to open again or come back later under a session.
- On Android, a back swipe with a dialog open closes the dialog, not the page
  under it. On the workdir page it goes up inside the page first.
- Back and Escape close an open sheet or menu first. Before, they closed the
  page under it too, or left the app.
- A shell run that the server lost track of through an internal error no
  longer shows as running until the server restarts, and the session's next
  commands run.

## [0.6.1] - 2026-12-30

The wire protocol is unchanged (v48): a 0.6.0 server works with this app.
The app migrates its database on its first start, which can take a moment
on a large one.

### Changed

- The app is faster and stays responsive on long sessions: its pages now
  run on a worker beside the sync engine, and the session page, the
  session list and the storage, workdir and crop pages redraw only what
  changed.
- The app opens faster: it no longer reads the whole event log to find the
  shell history.
- Removing sessions from the device returns at once; their data is purged
  in steps in the background, and goes on after a restart if the app was
  closed midway.
- Freeing the device's space runs in steps, so the app stays usable while
  it works.
- Searching a session with many command outputs no longer stalls the app.
- A running download no longer redraws the open session page several
  times a second.

### Fixed

- After the server refused the device, connecting again could stay on
  Connecting for good.
- Trusting a command and approving it is saved as one step, so a failed
  save no longer sends the trust rules without the approval.
- The session list and the worktrees card no longer offer Remove worktree
  while a removal is already on its way.
- A session removed from the device or deleted elsewhere closes its open
  page instead of showing its last screen.

## [0.6.0] - 2026-12-17

This release changes the wire protocol (v48): upgrade the server and every
device together. The server and the app migrate their stored data on start.

### Added

- Supports Claude Code 2.1.351.
- The context fill is measured against the point where Claude Code
  compacts, which can be well below the model's window (400k against 1M).
- When the agent compacts its context, the session says so while it works,
  and the timeline marks each compaction with its tokens before and after.
- A `/rename` sent to the agent renames the session.
- In the app, a run of tool calls folds into one Steps row that a tap
  unfolds. It replaces the Conversation only switch.
- The app's session page switches between Chat, Shell and Screen from a
  tab row, with Search and Conversation only beside them.
- A Now strip above the app's composer shows what the agent is doing, asks
  for approvals and questions, and shows when you are offline, with a retry.
- The agent's settings (mode, model, effort) sit in a pill in the composer,
  and session actions in a session panel, with its usage one figure a row.
- A long agent message opens in a reader view from its menu; a code block
  or table opens fullscreen. Tables fit the bubble.
- A tap opens a workdir file with the system's handler.
- Settings are ordered by use and say what each one does.
- `scripts/deploy/deploy-release.sh` installs the server from a published
  release: it needs only curl and sha256sum, no build tools.

### Fixed

- A drag selects a markdown message across its blocks, and a selected
  message copies as markdown.
- The shell prompt sits inside the composer's field, which keeps its height
  between Chat and Shell.
- The background work count opens that work, not the whole panel.
- The side session panel fills the window's height.
- A fullscreen block scrolls with the wheel and zooms a step at a time; a
  table scrolls sideways only when its columns can't fit.

## [0.5.0] - 2026-12-09

This release changes the wire protocol (v47): upgrade the server and every
device together. The server and the app migrate their stored data on start.

### Added

- Voice messages in the Android app: with `[transcribe]` set in the server's
  config, a mic button in the composer records what you say, and the server
  turns it into text at the cursor. It works through any OpenAI-compatible
  speech-to-text API, a local whisper.cpp server, or a command. The server
  deletes the recording once it has the text.
- The session info page lists each context's agent conversation id (for
  Claude Code, its session id), so you can find that conversation outside
  Skywave. The app has a copy button for each one. Contexts from before
  this release get their id when the server starts.
- A tap on a session in the app's storage page opens it.
- A session's menu in the app asks whether to delete it from this device or
  everywhere. Everywhere is off, with the reason, while its worktree is
  still on disk.

### Fixed

- Selected inline code shows the selection highlight over its background.
- Scrolling a long message in the composer no longer tints the app bar.

## [0.4.0] - 2026-11-27

This release changes the wire protocol (v45): upgrade the server and every
device together. The server and the app migrate their stored data on start.

### Added

- A new session opens at once, before the server has created it: write and
  queue messages right away, and they go out once it exists. Its timeline
  starts with where it was created. If the server refuses it, recreate it
  with its queued messages, or dismiss it, which drops its messages and
  drafts too.
- A context clear or switch, or a mode, model or effort switch, shows in the
  timeline while it is on its way, marked pending with its delivery state.
- A refused or undeliverable context or setting switch can be dismissed:
  Del in the terminal, Dismiss in the app. Earlier failed ones of the same
  kind go with it.

### Fixed

- Only this device's switches show as on their way, and only in the context
  being viewed.
- Back leaves the page of a session that is still being created.
- The server refuses a new session whose id is already a context's.

## [0.3.0] - 2026-11-25

This release changes the wire protocol (v44): upgrade the server and every
device together. The server and the app migrate their stored data on start.

### Added

- Settings → New sessions: choose the permission mode new sessions start in
  and whether their safety check starts on. The defaults belong to the
  device and are kept across a re-pair. Bypass is offered only where the
  server allows it.
- Save a shell run's command as a snippet from the bookmark button on its
  tile, including runs that have finished.

### Changed

- Usage and Storage moved from the session list's app bar to Settings →
  Usage and storage.

### Fixed

- The systemd unit no longer overrides `PATH`, so the server and its agents
  get the user manager's environment (`environment.d`). Set anything else
  with `systemctl --user edit skywaved`; that survives a deploy.

## [0.2.0] - 2026-11-24

This release changes the wire protocol (v43): upgrade the server and every
device together. The server and the app migrate their stored data on start.

### Added

- App screen: drive an app on an Android device or emulator attached to the
  server, from a session's More menu. List devices, see the screen, tap,
  swipe, type, press keys, install an APK, launch and stop an app. Off by
  default; turn it on with `[screen] enabled` in `skywaved.toml`, which
  gives every paired device the same power as `[shell]`.
- Search across every session's history, or within one session, from the
  app. A hit opens the timeline at its item with the matches marked.
- Cancel a blob download, a workdir download or a file upload from its row.
- Approve and deny with `Ctrl+Shift+A` and `Ctrl+Shift+D` in the app.
- `Escape` goes back on every page of the app.
- The app asks before re-pairing, forgetting a server address, or resetting
  local data.
- A session created from the new session dialog opens right away.
- `scripts/deploy/deploy.sh --local` deploys to the machine that builds the
  server, and `scripts/deploy/setup-build.sh` installs the tools the deploy
  build needs (zig, cargo-zigbuild, the musl Rust targets).

### Changed

- Session activity shows in local time and relative ("5 min ago"), and
  stays current.
- Each pairing failure says what to do next.

### Fixed

- A slow connect no longer eats into a request's deadline.
- An interrupted blob download keeps the progress it made.
- Back from a session returns to the list you came from, also when the open
  session is deleted.
- A held `Escape` goes back only once.

## [0.1.1] - 2026-11-17

The first public release.

### Added

- `skywaved`, the server daemon: runs and supervises Claude Code sessions,
  keeps an append-only event log, its own CA and device registry, and
  serves devices over mutual TLS.
- Pairing with a one-time code and a pinned fingerprint, shown as a QR code
  too; revoking a device from the server.
- `skywave-tui`, the terminal head, and a Flutter app for Android and Linux
  desktop. Each keeps a full local replica, so history opens offline and
  sending never waits on the network.
- Commands sent at most once: every command carries an id, retries are
  deduplicated, and a queued message shows `Queued`, `Sending`, `Accepted`.
- Approvals from any paired device, offline answers queued; approval
  notifications, in the background too on Android with "Stay connected".
- Large tool inputs and outputs as blobs, previewed in the timeline and
  downloaded on demand with resume.
- A session's workdir: its git changes with a diff per file, its files, and
  file download and upload.
- Sessions on a branch in their own git worktree, and a Worktrees page.
- Shell commands on the server from a device (off by default).
- A safety check a session can opt into: the agent's shell commands that are
  provably read-only inside the workdir, or match a rule you trust, are
  approved without asking.
- Continuing a Claude Code conversation started outside Skywave.
- Per-turn and per-session cost and token usage.
- The version and commit in `--version` and on the app's settings page.
- A Licenses page in the app's settings, with the bundled font's license
  and every package's.
