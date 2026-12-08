# Skywave

A remote client for coding agents that works over bad networks. `skywaved`
runs the agent on the server; heads (TUI, Flutter GUI) keep a full local
replica through `skywave-core`. Read `README.md` for the product and the docs
below before designing anything.

## Layout

- `crates/skywave-proto`: the wire protocol. `PROTOCOL_VERSION` must match exactly.
- `crates/skywaved`: server: event log, supervisor, agent adapters
  (`src/agent/claude_code/`), pairing and the CA.
- `crates/skywave-core`: device side: replica, outbox, sync, link state.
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
- While iterating, run the narrowest test (`cargo test -p <crate> --test <file> <name>`).
  In multi-phase work, run only the tests you changed or added. Run the full
  gates once, at the end.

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
  `skywaved/src/db.rs` and `skywave-core/src/store.rs`, rewriting the
  stored wire JSON from the previous version (a no-op that says so if
  nothing stored changed). Test each step on data the previous version
  wrote. The wire still needs an exact match: no compatibility layer for
  old clients.
- If code changes what `docs/architecture.md` (or another doc) says, update
  it in the same commit and say so in the report.
- Agent-agnostic naming outside `src/agent/claude_code/` (D3).
- Decide outcomes from definitive signals (command ids, log position), not
  timeouts or guesses.
- Plans, handoffs and prompts for another agent never go in the repo. Use
  `/handoff` and `/pickup` (or `agent-plan`), which keep them outside the
  repo and archive them when done. The repo holds only what stays true.
- Out-of-scope work becomes a task: `git task add "<title>" -b "<why>" -t followup`.
  Tasks live in `refs/tasks/index` (see the git-task skill).

## Commits

- Conventional Commits: `type(scope): subject`, with the subject imperative
  and lower-case ("fix(skywave-core): retry the link after a protocol
  mismatch"). Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`. The
  scope is the crate or area changed (`skywaved`, `skywave-core`, `gui`,
  `claude-code`, ...). Put the why and any gotchas in the body.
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
- **Keep scratch files in `$WORKTREE/.scratch/`** (it is git-ignored), not
  `/tmp`.
- **Run one plain command per Bash call** from the worktree root. Don't `cd`
  into the main checkout.
- **Never wait with `sleep`.** Start long work with `run_in_background` (you
  get notified when it exits) or watch for a condition with Monitor.
- Recursive `rm` works only on literal paths under `/tmp/` or
  `.claude/worktrees/`. Ask the user about anything else.
- When an orchestrator lands a worktree, it removes the worktree and its
  branch right away. Each `target/` is 5–13 GB.
