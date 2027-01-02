# Skywave

A remote client for coding agents that works over bad networks. `skywaved`
runs the agent on the server; heads (TUI, Flutter GUI) keep a full local
replica through `skywave-replica`. Read `README.md` for the product and the docs
below before designing anything.

<!-- agent-kit:rules begin. Written by /repo-rules from agent-kit/conventions/agent-rules.md; edit it there, not here. Put repo-specific exceptions under "## Repo overrides" outside this block. -->
## Agent rules

These rules apply to every agent working in this repo. A rule under
**Repo overrides** elsewhere in this file wins over this block.

### Code

Follow @CODE-PRINCIPLES.md.
This repo's architecture: `ARCH-RUST-WORKSPACE.md`.
Design its interface by `DESIGN-PRINCIPLES.md`.
Neither is loaded for you: see **Repo overrides** for when to read them.
Project-specific rules (stack, layout, gates, the reference feature) live in
this file, outside this block.

### Commits

[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):
`<type>(<scope>): <subject>`.

- **type**: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`,
  `chore`, `revert`.
- **scope**: the module or feature touched, lower-case. Leave it out when the
  change has no single home.
- **subject**: imperative, lower-case, no trailing period, 72 characters at
  most.
- **body**: why, not what. Rationale, design decisions and gotchas go here,
  where they travel with the code.
- **breaking**: `!` after the scope and a `BREAKING CHANGE: <what>` footer.
- One logical change per commit, with its gate green.

### Branches

- Never commit to `main` directly. Start each piece of work on a new
  branch cut from an up-to-date `main`, named `<type>/<slug>`
  (`feat/offline-sync`, `fix/empty-queue`).
- To land, rebase first, re-run the full gate on the rebased branch, then
  merge with a merge commit:

  ```sh
  git rebase main
  # full gate, green
  git switch main && git merge --no-ff <branch> && git branch -d <branch>
  ```

- No squash merges, no fast-forward merges. Never push or force-push unless
  asked.

### Scratch

Logs, drafts, commit-message files and throwaway scripts go in `.scratch/`
at the top of the worktree you are in: git ignores it, and a
worktree-isolated agent is refused any path outside its worktree. Never in
`/tmp`, never in another worktree's `.scratch/`. Old files are swept daily
and the whole directory goes with its worktree, so anything worth keeping
belongs in a commit, a task or this file.

### Tasks

Tasks live in `git task`: native git objects under `refs/tasks/index`,
outside the working tree, so they can't be committed by mistake and they
travel between machines. Never put a plan, task list or handoff in the repo.
`agent-store` is for scratch and same-sitting notes only: it is
machine-local and swept, so nothing that has to last goes there.

- A track of work is one **meta task** titled `<track>: meta`, tagged
  `<track>` and `meta`, plus one **task** per unit of work titled
  `<track>-<NN>-<slug>` (`sync-03-conflict-ui`) and tagged `<track>`.
- `git task list -a -t <track> --json` lists a track; `git task show <id>
  --json` reads one. Read the meta task first. It is an index: open a task
  only when its "Open it for:" line says it holds what you need.
- Status is git-task's own (`open`, `doing`, `done`), never a line in the
  body. `git task list -s doing -t <track>` is the active task.
- A body is one field, and the last write wins when two machines edit it
  between syncs. To change it, write the whole new body to a file in
  scratch, then `git task edit <id> -F <file>`. One writer per
  task at a time.
- **Starting a task:** `git task start <id>`.
- **Finishing a task:** tick its acceptance criteria and add a Log line with
  the commit shas, then `git task done <id>`. In the meta, give its entry a
  one-line result and "Open it for:", and copy leftovers into
  **Follow-ups** tagged `(<NN>)`.
- A decision that crosses tasks goes in the meta's **Cross-task decisions**.
  A decision local to one task stays in that task.
- Durable facts (rationale, gotchas, API shape) go in commit bodies or this
  file, not only in a task. A track is finished when its tasks and then its
  meta are `done`. Never `git task gc` unless the user asks.
- `git push` does not carry tasks; `git task sync` does, and it pushes.
  Like any push, run it only when asked. Show the user every
  `kept ... discarded` line it prints: that is the only record of a lost
  edit.

Meta task (`<track>: meta`):

```markdown
**Context:** <why this track exists, in a paragraph>

Index only. Each task holds its own detail (`git task show <id>`).
Only decisions that cross tasks are kept here.

## References
- <design plan, fixture, external repo, doc> - <path or task id>

## Cross-task decisions
- <decision> - <why> (<who decided, date> if the user did)

## Tasks
1. `<id>` `<track>-01-<slug>`: <one-line result once done>
   Open it for: <what only that task holds>

## Not planned yet
<work the track will need later; add a task when it starts>

## Follow-ups
Open items left by finished tasks. Each names its source task.
- (<NN>) <item>
```

Task (`<track>-<NN>-<slug>`):

```markdown
Meta: `<meta id>` · Commits: <shas>

## Why
<what made this task necessary: the finding, bug or decision behind it>

## Goal
<the outcome, not steps>

## Decided
- <decision local to this task> - <why>

## Open (decide first)
- <question to settle before coding; move it to Decided once answered>

## Acceptance criteria
- [ ] <a concrete check: a test, a command and its output, an observed behaviour>

## Non-goals
<what this task leaves to which other task>

## Log
- <date>: <sha> <subject>; <what was learned>
```
<!-- agent-kit:rules end -->

## Repo overrides

Three files are named without an `@`, so they are not loaded into every
session (about 90 KB). They bind all the same. Read the whole file with Read
before the first edit it covers, and before designing or reviewing such a change:

| Before you touch | Read |
|---|---|
| Rust in `crates/` or `gui/native/hub` | `ARCH-RUST-WORKSPACE.md` |
| `gui/`, `gui/native/hub` or `crates/skywave-pages` | `ARCH-CORE-HEAD.md` |
| what a user sees or does (a page, a TUI view, wording) | `DESIGN-PRINCIPLES.md` |

Pass the same rule on to a subagent whose work it covers. When `/repo-rules`
rewrites the block above, keep these names without the `@`.

## Architecture

- The Rust workspace follows `ARCH-RUST-WORKSPACE.md`.
- The GUI (`gui/` and its hub, `gui/native/hub`) follows `ARCH-CORE-HEAD.md`:
  the Rust side decides, Flutter renders and sends intents. The reference
  page is worktrees: `crates/skywave-pages/src/pages/worktrees/`,
  `signals/worktrees.rs` and `worker/worktrees.rs` in `gui/native/hub/src/`,
  `gui/lib/worktrees/worktrees_page.dart`, and their tests. Read it before
  writing a page. Every page runs on it (D72); write new GUI code to it,
  and don't restructure existing code as a side effect (principle 12).

## Layout

- `crates/skywave-proto`: the wire protocol. `PROTOCOL_VERSION` must match exactly.
- `crates/skywaved`: server: event log, supervisor, agent adapters
  (`src/agent/claude_code/`), pairing and the CA.
- `crates/skywave-replica`: the device's copy of the server's log and its
  outbox: storage and pure rules. No runtime; it spawns nothing.
- `crates/skywave-sync`: the sync engine (link, outbox sender, blob
  downloads) on its own tokio runtime. Holds no handle to the replica; the
  head starts and stops it.
- `crates/skywave-replica-https`: the HTTPS connection to the server (TLS,
  zstd, pairing requests), behind the replica's `Connector` and `Transport`.
  Only heads and tests name it.
- `crates/skywave-pages`: the GUI's page controllers (D72): each page's
  state, intents and screen. The hub maps signals to them.
- `crates/skywave-present`: presentation decisions shared by every head.
- `crates/skywave-safety`: the safety check (D59): proves a shell command
  read-only inside a workdir. No side effects (reads only file metadata);
  used by `skywaved`.
- `crates/skywave-version`: the build's version and commit (`0.1.0 (2391c1d)`)
  for `--version` and the GUI's settings page.
- `crates/skywave-tui`: terminal head. `crates/skywave-testkit`: test helpers.
- `crates/skywave-claude-compat`: run after a `claude` upgrade. It checks the
  real CLI against the adapter (`--quick`, then `--full`).
- `gui/`: Flutter head. `gui/native/hub` is the rinf bridge (crate name `hub`)
  and a member of the Cargo workspace.
- `docs/`: `architecture.md` (how the system works: protocol, server,
  pairing, core, testing), `decisions.md` (D-numbered and settled),
  `flutter-redraw.md` (what Flutter rebuilds per `setState`, when a Dart
  `==` on a screen pays, how to measure a frame; read it before changing
  how a page takes its screens),
  `agents/claude-code.md` (the stream-json protocol notes),
  `agents/omp.md` (research for an omp adapter; none exists yet).

## Gates

`scripts/check.sh` runs them all in CI's order (`--no-gui` for Rust only);
`scripts/version.sh check` must pass too. By hand:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd gui && flutter analyze && flutter test)   # only when gui/ changed
```

- The full gate runs on CI through `agent-ci`. `ci.yml` has no push trigger
  for work branches; agent-ci starts it after the push, because this clone
  has `git config agent-kit.ci-dispatch CI` (set it again in a new clone).

- Run `rinf gen` in `gui/` after changing `gui/native/hub/src/signals`. The
  Dart bindings it generates are not committed.
- Wire snapshots: `UPDATE_SNAPSHOTS=1 cargo test -p skywave-proto --test wire`
  rewrites them. Only do that for a deliberate wire change, and bump
  `PROTOCOL_VERSION` once per batch of wire changes.
- `skywave-claude-compat` calls `skywaved`'s adapter internals
  (`agent::claude_code::protocol`). A change to a `pub` item there must
  pass `cargo clippy --workspace`; `-p skywaved` alone misses the break.
- Lints are one table, `[workspace.lints]` in the root `Cargo.toml`, and
  every crate opts in with `[lints] workspace = true` (a crate can't add to
  or relax it there). `clippy.toml` lets unit tests unwrap, expect and
  panic; integration test roots and `skywave-testkit` allow those at the
  crate root. An `expect` outside tests sits under
  `#[expect(clippy::expect_used, reason = "<why it holds>")]`.
- `block_on` is banned outside tests (`disallowed-methods` in `clippy.toml`):
  its argument is made before the runtime is entered, where a tokio timer
  panics. Write `block_on(async { .. })`, under an `#[expect]` that says why
  it is safe. The lint is off in the table, as `#[tokio::test]` expands to
  `block_on`; a crate that depends on tokio turns it on at its root with
  `#![cfg_attr(not(test), warn(clippy::disallowed_methods))]`.
- Unsafe code: `unsafe_code` is `deny`, not the arch file's `forbid`, since
  an inheriting crate can't relax a `forbid`. `skywaved` allows it crate-wide
  (libc for process groups, the shell host, rlimits, free space, socket
  queues; each block states its SAFETY); the replica's data-dir lock
  (`flock`: std's lock is `Unsupported` on Android), `skywave-replica-https`'s
  TCP options, `skywave-claude-compat`'s group kill and the hub's logcat
  writer (liblog, Android only) expect it on the one item. CI builds no
  Android target, so check a change there with
  `cargo clippy -p hub --target aarch64-linux-android -- -D warnings`.
- Tests run on CI, never on this machine: not the full suite, not one
  crate (`cargo test -p`, `agent-check test`), not `flutter test`. While
  iterating, check locally at most that it compiles or analyzes
  (`cargo check -p <crate>`, `cargo clippy`, `agent-gated flutter analyze`).
  A task's proof is `agent-ci` on its work branch (`CI PASSED`), run once
  at the end.

## Build setup

- Each worktree keeps its own `target/`. Don't point several worktrees at
  one target dir: cargo then reuses another branch's test binaries as fresh.
- On the maintainer's build machine, the user-level cargo config sets
  `rustc-wrapper = "sccache"`, and `/tmp` is a 16 GB tmpfs that other agents
  share. Never put a `CARGO_TARGET_DIR` or a build there.
- Releases: `docs/maintaining.md` (version, tag, signing, CI).

## Tests

- Tests are deterministic. Use the fake agent (`crates/skywaved/tests/support/fake-claude.sh`)
  and the recorded fixtures in `crates/skywaved/tests/fixtures/claude-code/`.
- Only fixture recording (`tests/support/record-claude.sh`,
  `skywave-claude-compat --record`) and probes run the real `claude` CLI, in a scratch directory with trivial prompts. Write down
  the CLI version.

## Rules

- A protocol bump migrates stored data (D43). Since `MIGRATED_SINCE` (v23)
  every `PROTOCOL_VERSION` bump adds one step to `PROTOCOL_STEPS` in both
  `skywaved/src/db.rs` and `skywave-replica/src/store/migrations.rs`,
  rewriting the stored wire JSON from the previous version (a no-op that
  says so if nothing stored changed). Test each step on data the previous version
  wrote. The wire still needs an exact match: no compatibility layer for
  old clients.
- If code changes what `docs/architecture.md` (or another doc) says, update
  it in the same commit and say so in the report.
- Agent-agnostic naming outside `src/agent/claude_code/` (D3).
- Decide outcomes from definitive signals (command ids, log position), not
  timeouts or guesses.
- Out-of-scope work becomes a task: `git task add "<title>" -b "<why>" -t followup`.

## Commits

- The scope is the crate or area changed (`skywaved`, `skywave-replica`, `gui`,
  `claude-code`, ...): "fix(skywave-replica): retry the link after a protocol
  mismatch".
- No `Co-Authored-By` or other AI attribution trailer.
- Stage by explicit path. Never `git add -A` or `git add .`.
- Resolve conflicts in the commit itself, not in a merge commit: rebase
  the branch onto its target, fix each conflict as the rebase stops, then
  merge. A merge commit that carries its own conflict fixes hides code
  that no single commit explains.

## Working as an agent here

- **Edit files with Edit/Write.** In a worktree-isolated agent, any command
  the harness can't prove stays inside the worktree is refused as "too complex
  to verify". That covers `python3 - <<EOF` rewrites, `sed -i`, `perl -pi`,
  `for` loops, shell variables, `$(...)` and paths outside the worktree. It
  accounted for 216 refused calls. Read with Read, search with Grep, and run
  any multi-step script from a file inside the worktree.
- **Map Rust before reading it.** Your first call in a Rust module is
  `rust_index <dir>` (the `rust-index` skill), before any grep or Read. It
  lists every item and signature with line numbers in milliseconds. Don't
  grep for definitions (`fn foo`, `enum Bar`); find them in the index, then
  Read just those lines instead of paging with `sed -n` or offset reads.
- **Run one plain command per Bash call** from the worktree root. Don't `cd`
  into the main checkout.
- **Never wait with `sleep`.** Start long work with `run_in_background` (you
  get notified when it exits) or watch for a condition with Monitor.
- Recursive `rm` works only on literal paths under `/tmp/` or
  `.claude/worktrees/`. Ask the user about anything else.
- When an orchestrator lands a worktree, it removes the worktree and its
  branch right away. Each `target/` is 5–13 GB.
