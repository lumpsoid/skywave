# Skywave

[![CI](https://github.com/lumpsoid/skywave/actions/workflows/ci.yml/badge.svg)](https://github.com/lumpsoid/skywave/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

**Drive your coding agent from anywhere, even over a terrible connection.**

Skywave is a remote client for coding agents (Claude Code first). The agent
runs on your server, next to your code. You talk to it from a terminal on any
device: a laptop on a train, a phone tethered through one bar of signal, a
hotel Wi-Fi that drops every five minutes. Typing, reading history and queuing
work never wait on the network, and nothing you send is ever lost or sent
twice.

```
 ┌──────────── your server ───────────┐            ┌──────── your device ────────┐
 │  claude (the agent)                │            │  skywave-tui                │
 │     ▲                              │  mTLS,     │     ▲                       │
 │  skywaved                          │◄──────────►│  skywave-replica            │
 │   · runs and supervises the agent  │  small,    │   · full local replica      │
 │   · append-only event log          │  resumable │   · outbox for your sends   │
 │   · private CA + device registry   │  payloads  │   · sync, blobs, link state │
 └────────────────────────────────────┘            └─────────────────────────────┘
```

---

## Why Skywave exists

Coding agents work best on a real machine: your repos, your toolchain, your
GPU, your secrets. *You* don't always sit at that machine. The usual answer
is SSH plus `tmux`, which works fine until the link gets bad:

- **Every keystroke is a round trip.** At 800 ms of jitter, typing a prompt
  becomes painful.
- **A dropped connection loses context.** You reconnect and scroll back to
  work out what happened, if the session survived at all.
- **The agent stalls on you.** It asks for permission, you're offline, and
  nothing happens until you're back on that exact terminal.
- **Big outputs eat your bandwidth.** A 2 MB test log scrolls through your
  connection whether you wanted to read it or not.

Skywave treats a bad network as normal, not as a failure case. The server
keeps the truth, the device keeps a full copy, and the two sync small,
resumable pieces whenever the link allows.

## How it helps you

### ✍️ You never wait for the network
Everything you do is written locally first. Compose a message in a tunnel and
hit Enter: it shows `Queued`, then `Sending`, then `Accepted` once the link
comes back. Exactly one copy reaches the agent, because every command carries
an id and the server deduplicates retries.

### 🔁 Drops cost you nothing
The server keeps one append-only event log with a contiguous sequence number.
Your device remembers how far it has read. After a drop it picks up from that
point, with no gaps and no duplicates, however long you were gone.

### 🧊 Cold start shows everything at once
Quit the TUI, open it offline days later, and the full history of every
session is there right away, read from the local replica. Syncing catches up
quietly in the background.

### 🛂 Approve from any device
When the agent asks permission to run a tool, it waits for you with no
timeout. Approve or deny from whichever paired device you have. Other devices
see "resolved on \<device\>". Answering while offline works too: the answer is
queued like any other command.

### 📦 Bandwidth for what you read
Large tool inputs and outputs become **blobs**: you get a short preview in the timeline
and fetch the full content only when you open it. Downloads resume where they
stopped. Prefer everything up front on a good link? In Settings, set
**Download tool details** to **Right away** (the TUI's blob policy `Eager`).
Workdir diffs and files still download only when you open them.

### 📂 See the workdir
Check what the agent actually changed without a shell on the server. Open a
session's workdir to see its net git changes, with a diff per file, or browse
its files. Nothing is fetched until you ask, and what you read stays on the
device, so you can still read it offline. A file can also be saved to the
device, and a file from the device pushed into the workdir at a path you name;
a push replaces a file already there only after you confirm.

### 🌿 Parallel sessions on one repo
Give a new session a branch name and it runs in its own git worktree on that
branch, so several sessions can work one repo at once. The list groups them
under their repo. The GUI's Worktrees page lists every worktree of those
repos, with its branch, uncommitted changes and merge state. Once a session's
branch is merged, remove its worktree from the session's menu or from that
page.

### 📡 You always know where you stand
The link's state is always one glance away: `Connecting…`, `Syncing · 4/9`
or `Offline · server unreachable`, under the title on phones and desktops,
and in the TUI's banner. Offline, the session page counts what waits to send
(`2 queued`) and retries on a tap. Input stays enabled in every state.

### 🔐 Private by default
`skywaved` runs its own certificate authority. Devices pair with a one-time
code and a pinned fingerprint (shown as a QR code too), then use mutual TLS
for every request. No public CA, no third-party relay, no account. Revoke a
lost laptop with one command and its next request is refused.

### 🖥️ Many devices, one view
Pair as many devices as you like with one server. Sessions created on one
show up on all of them, in the same order.

---

## Quick start

> **Status:** early (0.x). The server, sync core, TUI and Android app are in
> place and pass end-to-end tests under a simulated bad link. The wire
> protocol may still change between minor versions: an upgrade migrates
> stored data, but the server and its devices must run the same version.

The server needs the [`claude`](https://docs.anthropic.com/en/docs/claude-code)
CLI on `PATH`, logged in as the user that runs `skywaved`. Release binaries
are for Linux.

### Install from a release

Each [release](https://github.com/lumpsoid/skywave/releases) has:

| File | For |
|------|-----|
| `skywave-X.Y.Z-x86_64-linux.tar.gz` | A 64-bit Intel/AMD Linux server or terminal: `skywaved` and `skywave-tui` |
| `skywave-X.Y.Z-aarch64-linux.tar.gz` | The same for 64-bit ARM (Raspberry Pi 4/5, ARM servers) |
| `skywave-X.Y.Z.apk` | The Android app |
| `SHA256SUMS` | Checksums of the above |

The Linux binaries are static and need nothing else installed. Check the
download, then put the binaries on your `PATH`:

```sh
sha256sum --check --ignore-missing SHA256SUMS
tar xzf skywave-X.Y.Z-x86_64-linux.tar.gz
install -m 755 skywave-X.Y.Z-x86_64-linux/skywaved skywave-X.Y.Z-x86_64-linux/skywave-tui ~/.local/bin/
skywaved --version
```

For the app, open the APK on the phone and allow installing from your
browser or file manager when Android asks.

### Build from source

Requires Rust (the version in `rust-version` in [`Cargo.toml`](Cargo.toml)).

```sh
git clone https://github.com/lumpsoid/skywave.git
cd skywave
cargo build --release -p skywaved -p skywave-tui
ls target/release/skywaved target/release/skywave-tui
```

The app's build steps are in [`gui/README.md`](gui/README.md). To build for a
server reached over ssh (or this machine, with `--local`) and install it
there as a service, see
[`scripts/deploy/README.md`](scripts/deploy/README.md).

### 1. Start the server

```toml
# ~/.config/skywave/skywaved.toml, or --config (every key is optional;
# relative paths resolve against this file's directory)
listen = "0.0.0.0:7443"              # default 127.0.0.1:7443
roots = ["/home/me/code"]            # where sessions may run
server_names = ["devbox.example.net"] # names in the server certificate
# data_dir = "/srv/skywave"          # default $XDG_DATA_HOME/skywave
# log_file = "/var/log/skywaved.log" # default stderr

[agent]
command = "claude"                   # default: claude on PATH
args = []
# allow_bypass = true                # let devices switch a session to bypass
                                     # mode (every tool runs unasked); off by default

[shell]                 # shell commands from devices; off by default
enabled = true
program = "/bin/sh"     # any POSIX sh
# rc = "/home/me/.config/skywave/shellrc" # sourced before every command
output_max = "64MiB"    # output kept per command; the rest is dropped

[disk]
min_free = "1GiB"       # below this free on the data dir's disk, agents
                        # pause and new work is refused until space is
                        # freed; 0 turns it off

[files]
download_max = "64MiB"  # largest repository file a device can download
upload_max = "64MiB"    # largest file a device can upload; at most 256MiB

[transcribe]            # speech to text for the Android app's microphone;
                        # off without it
url = "https://openrouter.ai/api/v1"   # any OpenAI-compatible API, e.g.
                                       # "http://127.0.0.1:8080/v1" for a
                                       # local whisper.cpp server
model = "openai/whisper-large-v3"
api_key_file = "/home/me/.config/skywave/stt.key"  # or api_key_env = "VAR";
                                                   # none for a local server
# language = "en"       # what is spoken; unset lets the model tell
# command = "/usr/local/bin/stt"  # instead of url: run with the recording's
# args = []                       # path last, print the words to stdout
```

```sh
skywaved serve
```

The first run creates the CA, the server certificate and the database.
In a container, run it under an init (`docker run --init`, or `tini`):
`skywaved` reaps its own agents, and on Linux each shell command runs under
a small host process that reaps that command's orphans, but nothing reaps
the other orphans reparented to PID 1.

> **Shell commands run as the daemon's user.** With `[shell] enabled`, any
> paired device can run arbitrary commands on the server, and the `roots`
> do not confine `cd`. That is no more than an agent in bypass mode can do,
> but it is why the shell is off by default. Each command is a one-shot
> `sh -c` with no terminal, so a prompt for a password fails rather than
> waits. When the shell exits, everything still in its process group
> (`cmd &` included) is killed; a process that escaped the group (`setsid`,
> a daemonizing tool) keeps running and is not tracked. With `program` set
> to bash, aliases from `rc` need `shopt -s expand_aliases` in it.

> **Recordings go where `[transcribe]` points.** With a hosted API, what
> you say leaves the server for that provider; with a local server or
> `command`, it stays on the machine. The server deletes a recording once it
> has its text, and keeps neither in the session.

> **Bypass mode is the operator's call.** Without `[agent] allow_bypass`,
> the heads don't offer bypass and the server refuses a switch to it. With
> it, any paired device can turn off every prompt of a session after one
> extra confirmation. A device can also make bypass the mode its new
> sessions start in (Settings → New sessions), with the same confirmation.
> It is the
> only switch: `agent.args` that would enable bypass (such as
> `--dangerously-skip-permissions`) are refused at startup.

> **Old conversations need their transcripts.** Resuming a session needs the
> agent's transcript under `~/.claude/projects/`. Claude Code deletes
> transcripts older than `cleanupPeriodDays` (30 days by default). `skywaved`
> runs its agents with a 100-year retention, so they never delete them, but
> a `claude` you run yourself as the same user still sweeps them with your
> own setting, and a `--settings` in `agent.args` replaces skywaved's. If you
> do either, raise `cleanupPeriodDays` (in `~/.claude/settings.json`, or in
> your `--settings`) yourself. A context whose transcript is gone anyway tells you so on the
> next message; start a new context to go on.

### 2. Pair a device

On the server:

```sh
skywaved pair            # prints code, address, fingerprint and a QR code
```

On your device:

```sh
skywave-tui
```

Enter the address, code and fingerprint, or paste the `skywave://pair?...`
URI to fill all three. Done: the device holds its own certificate and trusts
only your server.

### 3. Work

Press `n` to create a session in a directory under one of your `roots`. The
directory list is always shown: recent workdirs first, then the roots, and it
narrows as you type (recent workdirs stand in while offline). `↓` highlights a
row; Enter or `Tab` on it opens that directory and lists its subdirectories.
With nothing highlighted, `Tab` completes the path, and Enter creates the
session. Then start talking to the agent. Each session is titled by the
first line of its first message until you name it: `r` on the session list
(or `R` on the timeline) renames it on every device, and an empty name brings
the default title back.

`c` on the session list continues a Claude Code conversation you started
outside Skywave: it lists the conversations the server's `claude` keeps under
your `roots`, newest first, and Enter continues the highlighted one in a new
session (`o` opens the session already running one, `p` pastes an id
instead: the directory `claude` ran in, then the session id). The GUI's New
session dialog has the id as an optional field. The session starts with the
earlier history the server could read, imported once on every device, dimmed
and marked "imported", and never unread; Skywave works on a copy (a fork), so
the terminal's session is untouched and the two diverge.

`a` on the session list archives the selected session on every device, and
`A` switches between the active and the archived sessions (`a` there brings
one back). An archived session keeps running, opens and works as usual, and
a message to it from any device brings it back; its pending approvals still
alert and still count for `Ctrl-G`.

`D` on the archived list deletes the selected session from this device only,
after a y/N question: its events, blobs, draft and read mark go, freeing
their space. It stays on the server and on other devices, and never comes
back here, not even when it is used elsewhere. It cannot be deleted while it
has a pending approval, a running turn or a command from this device still
waiting to be sent or answered (one given up on as undeliverable, or with an
image it could not upload, does not count).

When the agent reports them, each turn ends with its time and cost, the
session's status line shows the last turn's time, tokens and cost, the
session's cost and the model, and the session list shows each session's cost.

| Key | Session view |
|-----|--------------|
| `i` / `c` | Focus the composer |
| `Enter` | Send (`Shift`/`Alt`+`Enter` or `Ctrl-J` for a newline) |
| `Tab` | Switch between composer and timeline |
| `j` / `k`, `PgUp` / `PgDn` | Move through the timeline |
| `t` | Conversation only: hide the tool calls, or show them again (the apps fold each run of tool calls into one row instead; tap it to unfold) |
| `Enter` / `Space` | Expand a tool output |
| `d` | Download a blob |
| `y` / `Y` | Copy the selected output, diff, file or message / its command |
| `a` / `x` | Approve / deny a pending request |
| `A` | Approve and always allow a rule the agent offers (timeline); with several, pick one with `↑↓` `Enter` |
| `Ctrl-X` | Interrupt the agent's turn; in shell mode, stop the running shell command (else the newest waiting one) |
| `Ctrl-T` | Switch the composer between the agent and shell commands (only when the server runs them) |
| `Ctrl-O` | Shell mode: run the command only if the previous run succeeded, then only if it failed, then always |
| `S` | Stop the agent (timeline); the next message restarts it |
| `R` | Rename the session (timeline); empty restores the default title |
| `Ctrl-R` | Retry the connection now while offline (any screen) |
| `Ctrl-G` | Open the next session waiting for an approval (any screen) |
| `?` / `F1` | Help |

In shell mode (`Ctrl-T`, when the server's `[shell] enabled` is on) the
composer writes shell commands for the server, prompted `<dir> $` in its own
colour, and the session's runs stand in for the timeline. `Enter` runs the
command in the session's workdir; `↑` / `Ctrl-P` recall earlier commands.
`Ctrl-O`'s condition shows beside the prompt (`work [if ok ✓] $`), never in
the text: `&&` is just text, passed to the shell. On the runs, `j` / `k`
select, `Enter` shows a run's whole output, `d` downloads it, `y` copies it
with colours stripped, and `e` / `Del` edit or take back a command the server
has not accepted yet. One already sent may still have reached it; then it shows
as run. A run of yours that took ten seconds or more alerts when it finishes
while you are not watching it.

Copies go to your local clipboard through the terminal (OSC 52), so they work
over SSH. Inside tmux, enable `set -g set-clipboard on`. Content over 74 KiB is
not copied (the notice names the blob's file); `SKYWAVE_OSC52_MAX` sets another
limit in bytes.

When an agent asks for an approval the TUI rings the terminal bell, once per
new batch of requests. `--notify` (or `SKYWAVE_NOTIFY`) picks how: `off`, or
any of `bell`, `osc9`, `osc777` separated by commas; `osc9` / `osc777` send a
desktop notification naming the session (never the tool's input). Inside tmux
those two need `set -g allow-passthrough on`; the bell always works.

An upgrade migrates the local data and the server's database from any
protocol version since 23. If the local data cannot be read (written by a
newer skywave or one older than that, or damaged), the TUI says so and
exits. `skywave-tui --reset-replica` drops the
local copy of the sessions, queued commands and downloaded blobs and syncs
everything again from the server, keeping the pairing, settings, drafts and
snippets. The GUI offers the same as "Reset local data".

### Managing devices

```sh
skywaved devices list
skywaved devices revoke <id>
skywaved safety-feedback
```

Admin commands work on the database directly, so `serve` can keep running.
`skywaved safety-feedback` prints every safety check feedback sent from a
device as JSON lines (command, workdir, the check's verdict now, the judgment
and note), oldest first.

### Stopping and restarting the server

```sh
skywaved restart               # stop serve, then start it again (new binary included)
skywaved restart --after-work  # wait for running turns and shell runs to end first
skywaved stop                  # stop serve
skywaved stop --cancel         # call off a stop that is waiting (--after-work)
```

A stop ends whatever runs: a running turn or shell run is lost and reported
so in its session. So if anything runs, `stop` and `restart` list it and ask
before stopping. Without a terminal they refuse instead, unless you pass
`--force`. `--after-work` refuses new messages and shell runs and stops once
the running ones have ended. Approvals, interrupts and stops still work in
the meantime, so you can finish them from a device. `restart` executes the
`serve` binary at its path again in the same process, so it works under
systemd, `nohup` or a terminal, and picks up a binary you deployed since.
SIGTERM (`systemctl stop`) still stops right away. Ctrl-C does too, unless
something runs: then `serve` lists what would be lost, and a second Ctrl-C
stops it.

### Running it as a service

[`contrib/systemd/skywaved.service`](contrib/systemd/skywaved.service) is a
systemd user unit that runs `~/.local/bin/skywaved`; its header says how to
install it. It runs as you, so the agent finds your `claude` login.
It sets no environment of its own: it gets the systemd user manager's, so
put your `PATH` in `~/.config/environment.d/*.conf`, e.g.
`PATH=$HOME/.local/bin:$PATH`, or set `agent.command` to the absolute
path of `claude`. Override anything else with
`systemctl --user edit skywaved`: a deploy replaces the unit but never that
drop-in.
[`scripts/deploy/deploy.sh`](scripts/deploy/README.md) builds, installs and
(re)starts it on a server reached over ssh, or on this machine with
`--local`; `scripts/deploy/deploy-release.sh` does the same with a
GitHub release instead of a build. By hand, put the binary in place
with `install -m 755 target/release/skywaved ~/.local/bin/`, creating that
directory with `mkdir -p` first if needed, and follow the unit's header.
Before `systemctl --user stop`, which loses running work, run
`skywaved stop --after-work`.

**Health.** `skywaved status` asks the running `serve` over its local
socket and prints its protocol version, a stop that is waiting, a low disk
and what runs. It exits non-zero when no `serve` answers or it is stopping.
Without a client certificate, the network port answers nothing but pairing.

**Logs.** Under systemd, leave `log_file` unset and read
`journalctl --user -u skywaved`. With a `log_file`, `serve` reopens it on
SIGHUP (`systemctl --user reload skywaved`), so logrotate can move it:

```
/home/me/.local/state/skywaved.log {
    weekly
    rotate 8
    compress
    delaycompress
    missingok
    postrotate
        systemctl --user -M me@ reload skywaved
    endscript
}
```

Or use `copytruncate` without the reload. Every line the agent writes to
stderr, and every stdout line that is not JSON, is logged at warn, so
rotation, not the daemon, bounds the log.

**Backup.** Don't copy `skywave.db` while `serve` runs: under WAL the file
alone is not the database. The exact way is to stop, copy, start:

```sh
skywaved stop --after-work
cp -a ~/.local/share/skywave /backup/skywave-$(date +%F)
systemctl --user start skywaved
```

To back up while it runs, copy the database with SQLite's online backup
first, then the rest (not `serve.lock` or `control.sock`):

```sh
cd ~/.local/share/skywave
sqlite3 skywave.db ".backup '/backup/skywave/skywave.db'"
cp -a blobs ca server server_id /backup/skywave/
```

That order keeps every blob the copied log names. Only a workdir file view
replaced during the copy can be missing; refreshing it fixes that. The
backup holds the CA, so keep it as private as the data dir. To restore,
stop `serve` and put the copy in place of the data dir. A device that saw
events newer than the backup detects the lost history and stops syncing
until its local copy is reset (architecture.md, "A log that went
backwards").

**Startup check.** `serve` runs SQLite's `quick_check` over the database
before it serves anything, and refuses to start on a damaged file. Then
restore a backup.

### Pair a phone

1. **Install the app.** Install the APK from a
   [release](https://github.com/lumpsoid/skywave/releases), or build the
   Flutter head for Android as in
   [`gui/README.md`](gui/README.md#android-verified) and install it with the
   phone connected over USB (USB debugging on):

   ```sh
   cd gui && flutter run -d <device>
   # or: flutter build apk --debug && adb install -r build/app/outputs/flutter-apk/app-debug.apk
   ```

   Gradle needs JDK 21–25 for Android builds. If Flutter picks another JDK,
   point it at one with `flutter config --jdk-dir=/path/to/jdk` (Android
   Studio's bundled `jbr` works).

2. **Make the server reachable.** The phone must reach `listen` and find the
   address it dials in the server certificate. Listen on all interfaces and
   put the server's LAN address (or a name the phone resolves) first in
   `server_names`; `skywaved pair` advertises that first entry:

   ```toml
   listen = "0.0.0.0:7443"
   server_names = ["192.168.1.20"]
   ```

   Restart `skywaved serve` after changing `server_names`: it reissues the
   server certificate for the new names and keeps the CA, so devices paired
   already keep working. Open TCP port 7443 in the server's firewall.

3. **Pair.** Run `skywaved pair` on the server. In the app, tap **Scan QR
   code** and point the camera at the QR code it printed, or type the
   address, code and fingerprint, then tap **Pair**. A wrong fingerprint is
   refused before the code is sent, so the code stays usable.
   `skywaved devices list` now shows the phone. Opening
   `skywave://pair` links is not supported yet.

4. **Answer an approval.** Tap **New session**, enter a folder under one of
   your `roots` and tap **Create** (to continue a Claude Code session started outside Skywave, paste its id in the optional field first); the session opens at once and takes a message while the server creates it: send one.
   When the agent asks, the session shows an **Approval needed** panel with
   what it wants to do: tap **Approve** or **Deny**, or **Always allow**.
   Answers given offline are queued and go out when the phone is back
   online.

5. **Get alerts.** Allow notifications when asked. The app posts a
   notification for new approvals while it is open, one per session, and
   removes it once that session's approvals are answered, from any
   device. To get them with the app in the background too, turn on
   **Settings → Stay connected**: it keeps the link open behind an ongoing
   notification. Otherwise the app suspends its connection in the
   background, and alerts wait until you return to it.

6. **Revoke.** `skywaved devices revoke <id>` on the server. Within about a
   minute (when its open request ends) the app shows **This device was
   revoked**; the sessions on the phone stay readable.

`scripts/android-acceptance/` holds the rig used to check all of this on an
emulator over a bad link: a stub agent, the link harness as a standalone
proxy, and adb helpers. `run.sh` without arguments prints how to use it.

---

## Under the hood

| Crate | Role |
|-------|------|
| `skywaved` | Server daemon: agent supervisor, shell runner, event log, blob store, CA, mTLS HTTPS API, admin CLI |
| `skywave-replica` | All client logic: local replica, outbox, the rules of sync, view state |
| `skywave-sync` | Sync engine: reconnects, pulls the log, sends the outbox, moves blobs |
| `skywave-replica-https` | The device's connection to the server: mutual TLS, pairing, compression |
| `skywave-tui` | Terminal head built on ratatui; renders the replica's view state and nothing else |
| `skywave-proto` | Versioned, agent-agnostic wire types |
| `skywave-present` | Head-side presentation the TUI and the GUI share: timeline sections, wording, draft, read-mark and alert policies |
| `skywave-pages` | The GUI's page controllers: what each page shows and what its intents do |
| `skywave-safety` | The safety check: proves a shell command read-only and inside a workdir, so the server can approve it unasked |
| `skywave-version` | The version and commit every binary and the app show |
| `gui/` | Flutter GUI head (desktop and Android) over rinf; its Rust bridge `hub` is in `gui/native/hub` |
| `skywave-testkit` | Link harness: a proxy that injects latency, jitter, bandwidth caps and drops |
| `skywave-claude-compat` | Run after a Claude Code CLI upgrade: checks the new CLI against what the adapter relies on |

A few design choices that make it hold up:

- **The server log is the source of truth.** Devices pull with a long-poll
  from their cursor and apply each batch in one transaction.
- **Commands are idempotent.** Client-generated ids mean a resend after
  reconnect is always safe.
- **The agent is behind an adapter.** Nothing outside one module in
  `skywaved` names Claude Code, so adding other agents doesn't touch the
  protocol or the clients.
- **It's tested on a bad link.** The sync tests run the real core against the
  real daemon through the link harness and check for lost commands,
  duplicated events, cursor convergence and two devices converging on the
  same state.

More detail in [`docs/architecture.md`](docs/architecture.md) and
[`docs/decisions.md`](docs/decisions.md).

### GUI build

A Flutter GUI head lives in [`gui/`](gui): a desktop and mobile app that
pairs as its own device and renders what the core and `skywave-present`
decide, with system notifications for approvals. Linux and Android are
built and run; macOS, iOS and Windows are scaffolded but not yet built; web
is not supported. Build steps per platform, including `rinf gen` after a
fresh checkout, are in [`gui/README.md`](gui/README.md).

## Contributing

Bug reports and proposals are welcome. For anything beyond a small fix,
please open an issue to discuss it before the pull request. Setup, the gates
and the commit style are in [`CONTRIBUTING.md`](CONTRIBUTING.md); what
changed per release is in [`CHANGELOG.md`](CHANGELOG.md).

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE),
at your option. Unless you state otherwise, any contribution you submit is
licensed the same way, without additional terms or conditions.

The app bundles [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono)
under the SIL Open Font License 1.1
([`gui/fonts/jetbrains_mono/OFL.txt`](gui/fonts/jetbrains_mono/OFL.txt)),
and a patched copy of [rinf](https://github.com/cunarist/rinf) under the MIT
license ([`gui/third_party/rinf/LICENSE`](gui/third_party/rinf/LICENSE)).
