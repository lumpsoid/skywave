# Architecture: concepts → stories → front ends — Rust workspace

For Rust programs built as a Cargo workspace: one or more front ends (a CLI,
a server, a TUI, a bridge to a Flutter UI) over a set of domain concepts.
It binds @CODE-PRINCIPLES.md to concrete roles and to Rust itself, so it has
no separate stack file. Where the two seem to disagree, the principles win
and this file is wrong.

Default to std. A crate earns its place the way an abstraction does: it does
something std can't, and a test or a real requirement forces it.

---

## The roles

Each role hides one kind of knowledge. Add nothing between them without a
stated reason: no service layer, no repository-per-table, no pass-through.

| Role | Lives in | Knows | Never knows |
|---|---|---|---|
| **Concept** | `crates/<concept>` | one concept in its own words: models, value types, rules, its data and how it is stored, the boundary it needs | front ends, the async runtime, the real network |
| **Rules** | modules inside a concept | one decision each, pure and sync | I/O, time, randomness (all three come in as values) |
| **Adapter** | `crates/<concept>-<tech>` | one external system a test cannot run (an HTTP API, a subprocess, a platform SDK) | rules, what anyone does with the result |
| **App** | `crates/app` | stories that span concepts, long-lived processes, the composition of every app-scope piece | transport, wording, CLI args, HTTP, messages |
| **Front end** | `crates/<cli/server/bridge/tui>` | one transport: parsing input, rendering outcomes, exit and status codes, wording | business rules |

A single-crate tool keeps the same roles as modules (`model/`, `rules.rs`,
`store.rs`, `main.rs`). Split into a workspace when a second front end or a
second concept arrives.

---

## Rules

### R1. The crate graph is the architecture

**Dependencies point one way: front end → app → concept. Adapters are named
only by the composition root.**

- *Think:* Cargo refuses a cycle and an undeclared import, so a direction
  written into `Cargo.toml` costs nothing to keep. Every other layering rule
  needs a reviewer.
- *Apply:*
  - A concept depends on no front end, no `app`, no adapter, and no async
    runtime.
  - A concept may name another concept's ids and models (an article belongs to
    a feed). It never calls another concept's operations: a story spanning
    two concepts lives in `app`.
  - Two concepts that need one transaction are one concept.
  - A `core`-style primitives crate appears only when two concepts need the
    same primitive, and holds nothing with domain meaning.

### R2. A crate is a deep module; `lib.rs` is its interface

**Everything a consumer may use is re-exported from `lib.rs`. Everything else
is private.**

- *Think:* the reader of a crate reads `lib.rs` and the doc comments it
  re-exports, and stops. The module tree behind it can change freely.
- *Apply:*
  - `lib.rs` holds `mod` lines and `pub use` lines, nothing else. Modules are
    private; items inside are `pub` only when re-exported, otherwise
    `pub(crate)` or private. The `unreachable_pub` lint enforces it.
  - Entity fields are private; changes go through operation-named methods
    (principle 5). Plain data that only carries values (outcomes, reports,
    fetched DTOs) has public fields.
  - Never split a crate for size. Split it when a consumer needs part of it
    without the rest, or when part of it drags heavy dependencies the
    concept's tests never run (the adapter case, R3).

### R3. Concrete unless a test cannot run it

**SQLite and the filesystem run in tests, so they stay concrete. The network
does not, so it gets a trait.**

- *Think:* principle 3 in Rust terms. An in-memory database and a temp
  directory are the real thing, cheaper than a fake and with nothing to
  drift.
- *Apply:*
  - Storage: the concept owns its tables, migrations, and queries in a
    private `store` module over `rusqlite`. Tests open `":memory:"`.
  - Files: real paths; tests use a `tempfile::TempDir`.
  - Network, subprocesses, platform APIs: a trait in the concept that needs
    it (the consumer owns the trait), the real implementation in an adapter
    crate, a hand-written fake in the concept (see Tests).
  - Time and randomness are never traits. Rules take `now: SystemTime` or a
    generated key as an argument; the front end reads the clock once, where
    the intent starts.
  - One implementation of a trait in production → static dispatch:
    `Feeds<S: FeedSource>`. `dyn` only when two implementations are chosen
    at runtime.

### R4. Rules are pure and sync

**A rule takes values and returns a verdict. It never touches the store, the
source, the clock, or an `.await`.**

- *Think:* a pure sync function is the cheapest thing in Rust to test: a
  plain `#[test]`, no runtime, no setup.
- *Apply:* fetching never decides, deciding never fetches (principle 5): a
  `store` or adapter method has no business `if`; a rule has no I/O. The
  operation that needs a verdict loads the facts, then calls the rule.
  Thresholds are named constants or a policy struct, never literals inside a
  query or a loop.

### R5. Every operation has the same shape

**Guard, load, decide, act, return an outcome. Named after the intent.**

- *Think:* the Rust counterpart of the controller operation (V3 in the view
  architecture). Once a reader knows the shape, every new operation costs
  almost nothing to read.
- *Apply:*
  - A story about one concept is a method on that concept's deep type
    (`feeds.subscribe(url, now)`). A story spanning concepts is a function or
    process in `app` that takes the concepts it touches as arguments, so its
    signature lists its dependencies.
  - It returns an outcome value and never panics for an expected failure
    (R6).
  - Each public operation has a one-line doc comment stating its guarantee,
    so a reader can trust it without opening it.

### R6. Failures are values in the concept's words

**The code that calls an external library (an adapter, or a concept's
store) turns its errors into the concept's failure type. External error
types never cross a concept's interface.**

- *Think:* a `rusqlite::Error` or `reqwest::Error` in a signature couples
  every caller to a library and tells them nothing they can act on.
- *Apply:*
  - That code logs the cause with `tracing` and returns a variant the
    caller can act on (`Offline`, `NotFound`, `NotAFeed`, `Storage`).
  - Failure types are `thiserror` enums, one per concept by default, one per
    operation once operations fail differently. They never name a front end.
  - Two outcomes, success or failure → `Result<T, Failure>`. An outcome that
    isn't an error, or more than two that matter → an enum named after the
    operation (`SubscribeOutcome`).
  - No `unwrap` or `expect` outside tests. A true invariant uses `expect`
    under `#[expect(clippy::expect_used, reason = "<why it holds>")]`, so the
    reason is written where it is relied on. A poisoned lock is recovered
    with `lock().unwrap_or_else(PoisonError::into_inner)`.

### R7. Front ends translate, never decide

**A front end parses input into value types, calls one operation, and
renders its outcome.**

- *Think:* the Rust counterpart of "the view selects, never decides" (V1).
  A rule in a front end is copied by the next front end.
- *Apply:*
  - Input is parsed into value types at the edge, through `FromStr` (clap
    calls it for typed arguments). An invalid value never reaches an
    operation, so nothing below re-validates.
  - Wording belongs to the front end: CLI text and exit codes, HTTP status
    codes, or, across the Flutter bridge, an enum that the Dart side turns
    into localized text.
  - A front end with screens (iced, a TUI) is still a front end to this
    file, and inside its crate follows @ARCH-VIEW-CONTROLLER.md and that
    file's stack binding (`ARCH-VIEW-CONTROLLER.iced.md` for iced).
  - Each front end's `main` is the composition root: it builds `app`'s
    `Dependencies` once, installs the `tracing` subscriber, and starts the
    runtime. Libraries never create a runtime or a subscriber.

### R8. State has one owner, and a lock never spans an `.await`

**Mutable state belongs to one type. Shared across tasks, it sits behind
`Arc` with the lock inside, held only between two awaits.**

- *Think:* principle 8 in Rust terms. The borrow checker enforces the single
  owner; the only way back to shared-mutable confusion is a lock held too
  long or a check separated from its mark by an `.await`.
- *Apply:*
  - Default to `&mut self`. When a second task needs the value, give the
    owner `&self` methods with a `Mutex` inside and share it as `Arc<T>`.
    Never hold a `std::sync::Mutex` guard across `.await` (clippy
    `await_holding_lock`).
  - "Already in progress" is checked and marked in one synchronous step
    before the first `.await` or `spawn`, so a repeated trigger is refused by
    logic.
  - A long-lived process (a sync, an import, a background refresh) lives in
    `app`, owns its spawned tasks, exposes `start(...)` and
    `watch() -> watch::Receiver<State>`, and is the only thing that spawns.
    Concepts never spawn. A process whose tasks must stop with the app keeps
    their handles and aborts them in `Drop`.
  - Long blocking work (a large import, hashing files) runs in
    `spawn_blocking` inside the operation that owns it, so callers never see
    it. A short SQLite query doesn't need it.

---

## Layout

A feed reader: subscribe to feeds over HTTP, store entries in SQLite, refresh
due feeds in the background, with a CLI and a Flutter UI.

```
Cargo.toml                     workspace: members, dependency versions, lints
clippy.toml                    unwrap/expect allowed in tests
crates/
  feeds/                       concept
    Cargo.toml                 rusqlite, thiserror, tracing; feature `fakes`
    src/
      lib.rs                   the interface: `mod` and `pub use` lines only
      model/                   one file per model
        feed.rs  feed_id.rs  feed_url.rs  entry.rs  fetched_feed.rs
      rules.rs                 RefreshPolicy and other pure rules
      source.rs                boundary: trait FeedSource, FetchFailure
      failure.rs               FeedsFailure
      outcomes.rs              SubscribeOutcome, RefreshReport
      store.rs                 private: tables, migrations, queries
      feeds.rs                 Feeds: the deep type, every operation on feeds
      fakes.rs                 FakeFeedSource, cfg(any(test, feature = "fakes"))
  feeds-http/                  adapter: the real FeedSource (reqwest, parsing)
  app/
    src/
      lib.rs
      refresher.rs             long-lived process: background refresh
      dependencies.rs          Dependencies: every app-scope piece, built once
  cli/                         front end: clap → operation → text, exit code
  bridge/                      front end: messages to and from Flutter
```

- A front end never depends on another front end. A feature shared by two
  front ends is an operation on a concept or a story in `app`.
- Tests sit in a `#[cfg(test)] mod tests` at the bottom of the file they
  test. A `tests/` directory is only for a front end's wiring.

---

## Types

- **Ids:** a newtype per id, `#[derive(Debug, Clone, Copy, PartialEq, Eq,
  Hash)] pub struct FeedId(pub i64);`. An id has no rule, so its field may be
  public; it still can't be passed where another id is expected.
- **Value types with a rule:** a private field, constructed only through
  `FromStr`. Anything that converts in (`TryFrom<String>`, serde) delegates to
  it.

  ```rust
  /// An http(s) URL a feed can be fetched from. Every `FeedUrl` is valid.
  #[derive(Debug, Clone, PartialEq, Eq, Hash)]
  pub struct FeedUrl(String);

  #[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
  pub enum FeedUrlError {
      #[error("not an http or https URL")]
      NotHttp,
  }

  impl FromStr for FeedUrl {
      type Err = FeedUrlError;

      fn from_str(raw: &str) -> Result<Self, Self::Err> {
          let raw = raw.trim();
          if raw.starts_with("https://") || raw.starts_with("http://") {
              Ok(Self(raw.to_owned()))
          } else {
              Err(FeedUrlError::NotHttp)
          }
      }
  }

  impl FeedUrl {
      pub fn as_str(&self) -> &str {
          &self.0
      }
  }

  impl fmt::Display for FeedUrl {
      fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
          f.write_str(&self.0)
      }
  }
  ```

  When a value type is serialized, `#[serde(try_from = "String", into =
  "String")]` routes deserializing through the same check.
- **State:** one enum with data per piece of state. Never a `bool` plus
  `Option`s that must agree.
- **Call order:** a constructor returns a ready value; there is no `init()`
  after `new()`. A real multi-step order is a typestate (each step consumes
  the value and returns the next type).
- **Outcomes** are `#[must_use]`, so a caller can't drop one unhandled.
- **Matching:** no `_ =>` arm on the workspace's own enums. A new variant
  then fails to compile at every match that must handle it, including every
  front end's wording.
- **Derives:** `Debug` on every type. `Clone, PartialEq, Eq` on values, ids,
  outcomes, and failures, so tests compare with `assert_eq!`. `Copy` on ids
  and fieldless enums. Entities derive only what the code uses.
- **Serde** only where a format crosses a boundary: a file the concept owns,
  or the bridge. Wire DTOs of an external API live in its adapter.

---

## A concept

The boundary, owned by the concept:

```rust
// crates/feeds/src/source.rs
/// Where feeds come from. A boundary: the real one needs the network.
pub trait FeedSource: Send + Sync {
    /// Fetches and parses the feed at `url`.
    fn fetch(&self, url: &FeedUrl)
        -> impl Future<Output = Result<FetchedFeed, FetchFailure>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FetchFailure {
    #[error("offline")]
    Offline,
    #[error("not found")]
    NotFound,
    #[error("not a feed")]
    NotAFeed,
}
```

The trait spells out `-> impl Future + Send` so callers can spawn the
operation; implementations still write `async fn`. No `async-trait` crate.

A rule:

```rust
// crates/feeds/src/rules.rs
/// When a feed is due for a refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshPolicy {
    pub min_interval: Duration,
}

impl RefreshPolicy {
    pub const DEFAULT: Self = Self { min_interval: Duration::from_secs(30 * 60) };

    /// True when `feed` was never fetched, or was fetched at least
    /// `min_interval` before `now`. A fetch time in the future is not due.
    pub fn is_due(&self, feed: &Feed, now: SystemTime) -> bool {
        match feed.last_fetched() {
            None => true,
            Some(at) => now.duration_since(at).is_ok_and(|age| age >= self.min_interval),
        }
    }
}
```

The deep type, where every operation on feeds lives:

```rust
// crates/feeds/src/feeds.rs
pub struct Feeds<S> {
    source: S,
    store: Store,
    policy: RefreshPolicy,
}

impl<S: FeedSource> Feeds<S> {
    /// Opens the feeds stored at `db`, creating its tables on first use.
    pub fn open(db: &Path, source: S, policy: RefreshPolicy) -> Result<Self, FeedsFailure> {
        Ok(Self { source, store: Store::open(db)?, policy })
    }

    /// Every subscribed feed, from the store. Never fetches.
    pub fn all(&self) -> Result<Vec<Feed>, FeedsFailure> {
        self.store.all_feeds()
    }

    /// Subscribes to `url`: fetches it once and stores the feed and its
    /// entries. Subscribing twice returns the existing feed. Never panics.
    pub async fn subscribe(&self, url: &FeedUrl, now: SystemTime) -> SubscribeOutcome { ... }

    /// Fetches every feed the policy says is due and stores its new entries.
    /// A feed that fails is reported in the result; the rest still refresh.
    pub async fn refresh_due(&self, now: SystemTime) -> Result<RefreshReport, FeedsFailure> {
        let feeds = self.store.all_feeds()?;                                  // load
        let due = feeds.iter().filter(|feed| self.policy.is_due(feed, now));  // decide

        let mut report = RefreshReport::default();
        for feed in due {                                                     // act
            match self.source.fetch(feed.url()).await {
                Ok(fetched) => {
                    report.new_entries += self.store.add_entries(feed.id(), &fetched.entries, now)?;
                }
                Err(failure) => report.failed.push((feed.id(), failure)),
            }
        }
        Ok(report)                                                            // return
    }
}
```

- `Store` holds its `Connection` behind a `Mutex`, so `Feeds` is `Sync` and
  can be shared as `Arc<Feeds<_>>`. Every store method locks, runs its
  queries, and unlocks; none is `async`, so no lock spans an `.await`.
- `subscribe` returns an enum because `AlreadySubscribed` is not a failure:

  ```rust
  #[must_use]
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub enum SubscribeOutcome {
      Subscribed(FeedId),
      AlreadySubscribed(FeedId),
      Failed(FeedsFailure),
  }
  ```

The adapter, the only crate that knows `reqwest`:

```rust
// crates/feeds-http/src/lib.rs
impl FeedSource for HttpFeedSource {
    async fn fetch(&self, url: &FeedUrl) -> Result<FetchedFeed, FetchFailure> {
        let response = self.client.get(url.as_str()).send().await.map_err(|error| {
            tracing::warn!(%url, %error, "fetch failed");
            FetchFailure::Offline
        })?;
        // status → NotFound, body → parse → NotAFeed, each cause logged the same way
        ...
    }
}
```

---

## A long-lived process

```rust
// crates/app/src/refresher.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshState {
    Idle,
    Running,
    Finished(RefreshReport),
    Failed(FeedsFailure),
}

#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOutcome {
    Started,
    AlreadyRunning,
}

/// Refreshes due feeds in the background, one run at a time.
pub struct Refresher<S> {
    feeds: Arc<Feeds<S>>,
    state: Arc<watch::Sender<RefreshState>>,
}

impl<S: FeedSource + 'static> Refresher<S> {
    pub fn new(feeds: Arc<Feeds<S>>) -> Self {
        Self { feeds, state: Arc::new(watch::channel(RefreshState::Idle).0) }
    }

    /// Starts a refresh unless one is running. Returns at once; the result
    /// arrives through `watch`.
    pub fn start(&self, now: SystemTime) -> StartOutcome {
        let started = self.state.send_if_modified(|state| {   // check and mark in one step
            if *state == RefreshState::Running {
                return false;
            }
            *state = RefreshState::Running;
            true
        });
        if !started {
            return StartOutcome::AlreadyRunning;
        }

        let feeds = Arc::clone(&self.feeds);
        let state = Arc::clone(&self.state);
        tokio::spawn(async move {
            let next = match feeds.refresh_due(now).await {
                Ok(report) => RefreshState::Finished(report),
                Err(failure) => RefreshState::Failed(failure),
            };
            state.send_replace(next);
        });
        StartOutcome::Started
    }

    /// The current state, then every change.
    pub fn watch(&self) -> watch::Receiver<RefreshState> {
        self.state.subscribe()
    }
}
```

---

## Composition root and front ends

```rust
// crates/app/src/dependencies.rs
/// Every app-scope piece, built once by a front end's `main`.
pub struct Dependencies {
    pub feeds: Arc<Feeds<HttpFeedSource>>,
    pub refresher: Arc<Refresher<HttpFeedSource>>,
}

impl Dependencies {
    pub fn open(db: &Path) -> Result<Self, FeedsFailure> {
        let feeds = Arc::new(Feeds::open(db, HttpFeedSource::new(), RefreshPolicy::DEFAULT)?);
        Ok(Self { refresher: Arc::new(Refresher::new(Arc::clone(&feeds))), feeds })
    }
}
```

Fields are public: `Dependencies` is a bag a front end reads from, not a
type with behavior. Tests never build it; they build the concepts over fakes.

```rust
// crates/cli/src/main.rs
#[derive(clap::Parser)]
struct Cli {
    #[arg(long, default_value = "feeds.db")]
    db: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Subscribe to a feed.
    Subscribe { url: FeedUrl },   // parsed through FromStr: invalid input stops here
    /// Fetch every feed that is due.
    Refresh,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt::init();
    let cli = Cli::parse();
    let deps = match Dependencies::open(&cli.db) {
        Ok(deps) => deps,
        Err(failure) => {
            eprintln!("cannot open {}: {}", cli.db.display(), failure_text(failure));
            return ExitCode::FAILURE;
        }
    };
    let now = SystemTime::now();

    match cli.command {
        Command::Subscribe { url } => match deps.feeds.subscribe(&url, now).await {
            SubscribeOutcome::Subscribed(_) => println!("subscribed to {url}"),
            SubscribeOutcome::AlreadySubscribed(_) => println!("already subscribed to {url}"),
            SubscribeOutcome::Failed(failure) => {
                eprintln!("{}", failure_text(failure));
                return ExitCode::FAILURE;
            }
        },
        Command::Refresh => { ... }
    }
    ExitCode::SUCCESS
}

fn failure_text(failure: FeedsFailure) -> &'static str {
    match failure {
        FeedsFailure::Offline => "no network connection",
        FeedsFailure::NotFound => "no feed at that address",
        FeedsFailure::NotAFeed => "that address is not a feed",
        FeedsFailure::Storage => "the local database could not be read or written",
    }
}
```

`main` returns `ExitCode` and matches its own failures; no `anyhow`.

### The Flutter bridge

The bridge crate is a front end like the CLI. Per message from Dart: parse
its fields into value types (an invalid one is answered with a failure
message, never a panic), call one operation, send the outcome back as a
message enum. It forwards every `Refresher::watch` change as a state message.

On the Dart side the bridge is a boundary in the sense of
`ARCH-VIEW-CONTROLLER.flutter.md`: an `abstract interface class` with a
hand-written fake, and the outcome enums are the message identifiers the view
localizes. Neither side's rules cross the bridge; only values do.

---

## Tests

- **Rules and value types:** plain `#[test]` functions, no fakes, no runtime.
- **Concept operations:** the real concept over `":memory:"` SQLite and the
  fake source. This is the main test layer.

  ```rust
  #[tokio::test]
  async fn a_failing_feed_does_not_stop_the_others() {
      let source = FakeFeedSource::default()
          .with(&good_url(), Ok(feed_with_entries(2)))
          .with(&dead_url(), Err(FetchFailure::Offline));
      let feeds = Feeds::open(Path::new(":memory:"), source, RefreshPolicy::DEFAULT).unwrap();
      for url in [good_url(), dead_url()] {
          assert!(matches!(feeds.subscribe(&url, long_ago()).await, SubscribeOutcome::Subscribed(_)));
      }

      let report = feeds.refresh_due(now()).await.unwrap();

      assert_eq!(report.new_entries, 2);
      assert_eq!(report.failed.len(), 1);
  }
  ```

- **Fakes:** hand-written, one per boundary trait, in the concept's
  `src/fakes.rs` behind `#[cfg(any(test, feature = "fakes"))]`. In-memory
  answers and call counters. Another crate's tests enable them with a
  dev-dependency: `feeds = { workspace = true, features = ["fakes"] }`. No
  mocking crate.
- **Processes:** a `current_thread` test runtime runs nothing spawned until
  the test awaits, so an "already running" guard is tested without timing:

  ```rust
  #[tokio::test]
  async fn a_second_start_while_running_is_refused() {
      let refresher = Refresher::new(Arc::new(feeds_with_one_due_feed().await));

      assert_eq!(refresher.start(now()), StartOutcome::Started);
      assert_eq!(refresher.start(now()), StartOutcome::AlreadyRunning);
  }
  ```

- **Front ends:** only wiring a rule can't cover: an argument reaching the
  right operation, an outcome becoming the right exit or status code (axum:
  `tower::ServiceExt::oneshot` on the router). Never a rule.

---

## Workspace settings and gate

```toml
# Cargo.toml
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
edition = "2024"

[workspace.dependencies]
feeds = { path = "crates/feeds" }
# every external version is set here once; crates write `{ workspace = true }`

[workspace.lints.rust]
unsafe_code = "forbid"
unreachable_pub = "warn"

[workspace.lints.clippy]
unwrap_used = "warn"
expect_used = "warn"
dbg_macro = "warn"
todo = "warn"
```

```toml
# clippy.toml
allow-unwrap-in-tests = true
allow-expect-in-tests = true
```

Every crate opts in with `[lints] workspace = true`. The gate is
`agent-check` (fmt, clippy with `-D warnings`, nextest, doctests), so every
lint above fails the gate.

Crates the architecture expects, each where its role allows it:
`thiserror` and `tracing` anywhere; `rusqlite` in concepts; `tokio` in `app`
and front ends (concepts only as a dev-dependency for `#[tokio::test]`);
`reqwest` and parsers in adapters; `clap`, `axum`, `tracing-subscriber` in
front ends; `tempfile` in dev-dependencies. Anything else names its reason in
the project file.

---

## What the project still names

- Its **reference concept** and **reference front end**: one of each, written
  to this file end to end. Read them before writing a new one.
- Crates beyond the list above, each with the reason it earned its place.
- Unsafe code, if any: which crate, and why `forbid` is relaxed there.
