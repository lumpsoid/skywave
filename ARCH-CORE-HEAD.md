# Architecture: core → hub → head — Rust core, Flutter head over rinf

For GUI apps whose every decision lives in a Rust core, with Flutter as a
thin head that renders and performs platform effects, bridged with
[rinf](https://rinf.cunarist.org) signals. It binds @CODE-PRINCIPLES.md to
concrete roles and to this stack, so it has no separate stack file. Where
the two seem to disagree, the principles win and this file is wrong.

Default to std and the Flutter SDK. A crate or package earns its place the
way an abstraction does: it does something they can't, and a test or a real
requirement forces it.

**Which architecture file.** Use this one when the head should hold no
rules: every screen's state and every "can the user do this now" is decided
in Rust, and Dart only shows the answer. When Dart needs controllers of its
own (logic that must run without the core, a Dart-only feature), use
@ARCH-VIEW-CONTROLLER.md with its Flutter binding instead, and treat the
bridge as a boundary there (@ARCH-RUST-WORKSPACE.md, "The Flutter bridge").
Don't mix the two in one app.

---

## The roles

Each role hides one kind of knowledge. Add nothing between them without a
stated reason: no use-case layer, no Dart-side controller, no app-wide
state object on either side.

| Role | Lives in | Knows | Never knows |
|---|---|---|---|
| **Rules** (the engine, value types, entity methods) | `core/src/engine`, `core/src/model` | one decision each, pure and sync; time, randomness and ids come in as values | storage, HTTP, pages, the head |
| **Shared concept** | `core/src/<concept>/` | one concept several pages use, in its own words: its data, its rules, its store, its error | which pages use it |
| **Page controller** | `core/src/pages/<page>/` | one page's state, the story of each user intent on it, what of it persists, and the screen it answers with | the bridge, Dart, other pages |
| **Boundary** | the core module that needs it | the outside world a test cannot run (HTTP, a platform API) | what anyone does with the result |
| **Hub** | `gui/native/hub` | the signal contract, the one worker thread that owns every module, mapping signals to core calls and back, which pages a request changes, the composition root | business rules, wording |
| **Head** | `gui/lib` | layout, Flutter, labels for value enums, navigation between tabs, platform effects (open a URL, clipboard, file picker) | any rule: what can be done, what to show, in what order |

---

## Rules

### C1. The core decides, the head renders

**A decision about what to do, store, or show lives in the core. The head
shows the latest screen the core sent and sends what the user did.**

- *Think:* the head is the one part no `cargo test` reaches, and a rule
  there is copied by every page that needs it. If the core sends the answer,
  the head has nothing to get wrong.
- *Apply:*
  - "Can the user do this now?" is in the screen. A dimmed button gets a
    field from the core (`start_blocked: Option<String>`, the reason when
    blocked), never a check in Dart on counts or lists.
  - The head selects which fields to show and lays them out. It never
    filters, sorts, limits, or counts by a rule. "As many as fit" is the
    head's; "the ten due soonest" is the core's.
  - A value enum (a mode, a status, a grade) crosses as an enum, and the
    head maps it to its label in one place (`labels.dart`). The label is
    presentation.
  - A sentence about a problem is the core's: the `Display` of its error,
    one full sentence that names the item and says what to do. It never
    names a value enum's label; it says "that mode", so the two can't drift.
  - A platform effect is the head's. The core puts the value in the screen
    (a URL, text to copy); the head acts on it. A file picker's result goes
    back to the core as an intent carrying the path. An effect that must
    happen with no page open has its own signal (C2).

### C2. One page, one controller, one channel pair

**Each page has a controller in the core and its own pair of signals: a
`<Page>Intent` in, a `<Page>Shown` out.**

- *Think:* a page that hears only its own channel can't be confused by
  another page's answer or failure, and a reader follows one page from tap
  to screen through three files.
- *Apply:*
  - The controller is `pages/<page>/mod.rs`, with a private `store.rs` for
    what only this page persists. Its state is private and is one enum
    (principle 7).
  - Every operation answers with the whole `<Page>Screen`, never a diff or
    an event. The head replaces what it shows; nothing is merged in Dart.
  - Every page has `Open` and `Close`. The head subscribes, then sends
    `Open`, and sends `Close` when it is disposed. `open` loads; `close`
    drops what the page showed and keeps what it saved.
  - Signal names are page-prefixed (`StudyIntent`, `StudyShown`): rinf puts
    every signal type in one namespace.
  - Controllers never call each other. Two pages that need the same thing
    share a concept (C3); one page that changes what another shows is a
    link (C8).
  - A big page starts as one controller with one channel pair. Split it only
    once its state is big, its parts update unrelatedly, and a clean cut
    shows. Diffs come after that, as a measured optimization, and the
    project names each one.
  - An output that belongs to no page (a system notification, which fires
    with none open) is decided by a shared concept and sent on that
    concept's own signal, `<Concept>Shown`, with no intent beside it. The
    head performs it and keeps nothing. The project names each one.

### C3. Shared concepts: one owner each, lent per call

**State two or more pages use is a top-level core module. A page never
holds one; each operation borrows the ones it needs for that call.**

- *Think:* principle 4 and 8. A concept owned by one page and read by
  another through it couples their lifetimes; a catch-all `Session` hides
  which page touches what.
- *Apply:*
  - A concept is `<concept>/mod.rs` (the deep type and its operations),
    `<concept>/store.rs` (its queries, private), and its own error type.
    Its interface speaks its own words and never names a page.
  - A page operation takes a `<Page>Modules<'a>` struct: `&'a` for what it
    reads, `&'a mut` for what it writes. The struct is the list of the
    operation's dependencies, and the borrow checker enforces it.
  - Extract a concept when a second page needs it, not before. A rule only
    one page uses stays in that page, even when it is about a shared
    concept; it moves into the concept, renamed in its terms, when a second
    page needs it.

### C4. Every operation: guard, load, decide, act, answer

**A page operation checks the intent against the screen, loads facts,
calls a rule, writes, and answers with the screen. Named after the intent.**

- *Think:* the shape makes every operation cheap to read, and the guard
  makes a repeated or late tap harmless without any flag in the head.
- *Apply:*
  - An intent names what it answers: the card on screen, the count of jobs
    the screen had seen start. A tap that no longer matches the screen (a
    double tap, an answer to a card already replaced) changes nothing and
    answers with the screen as it is. Not an error, so the head keeps its
    buttons enabled and keeps no "in flight" flag.
  - Text the core can also rewrite carries a revision. An edit names the
    revision its field was filled at, and an edit on an older one changes
    nothing, so a late keystroke can't overwrite a refill.
  - Fetching never decides, deciding never fetches (principle 5): a store
    function has no business `if`; the engine has no I/O.
  - A change is made on a copy, saved, then taken into memory. A refused
    write leaves memory showing what the disk holds.
  - A step that writes two modules does it in one transaction, offered by
    the module that owns the main write (`reviews.record_and(entry, |tx|
    store::clear(tx))`).
  - Each public operation has a one-line doc comment stating its guarantee,
    including what a stale tap does.

### C5. A pure core, I/O at the edge

**The engine is pure functions over plain values. HTTP is behind a trait.
Storage is concrete.**

- *Think:* principle 3 in this stack. SQLite in memory is the real thing
  and runs in a test; the network does not.
- *Apply:*
  - Time is `now: i64` (Unix seconds), randomness is `&mut impl Dice`, ids
    are values: all parameters. The hub reads the clock once per request,
    and a clock that can't be read fails that request only.
  - HTTP sits behind a blocking `HttpClient` trait owned by the core module
    that needs it. The real client sits beside it and no test calls it;
    tests pass canned or gated clients.
  - One SQLite connection, `store::Db` (`Arc<Mutex<Connection>>`), cloned
    into every store. A store locks it for one query or one transaction,
    never longer. Tests open `Db::open_in_memory()`.
  - Table and column names are `const`s in one schema module, never bare
    literals in SQL. Migrations are an append-only list of functions;
    `PRAGMA user_version` records the step reached, and a database from a
    newer version is refused, not misread.
  - Rules, concepts and pages have no async runtime and spawn nothing. The
    one exception is a sync engine, a process that lives as long as the
    app: its own module may run a runtime and its own HTTP transport behind
    a trait. The hub's composition root starts and stops it, and nothing
    else in the core names the runtime.

### C6. The hub maps, never decides

**The hub turns a signal into one core call and the answer into a signal.
It holds no rule.**

- *Think:* the hub is the CLI of this app (the front end of
  @ARCH-RUST-WORKSPACE.md R7). A rule in it is invisible to the core's
  tests and to the next head.
- *Apply:*
  - `signals/<page>.rs` is the Dart contract for one page; shared pieces
    (`CardView`, value enums) sit in `signals/mod.rs`.
  - `worker/<page>.rs` maps: lossless conversions in (`u32` → `CardId`, a
    signal enum → the core enum, by `From` with an exhaustive `match`),
    the page call, then `<Page>Screen` → `<Page>Shown`, and an error →
    `Failed { message: error.to_string() }`.
  - Text the user typed goes to the core as text. The page parses it with
    its value type and keeps a refused one in the screen with its problem;
    the hub converts only what can't fail.
  - The hub's `lib.rs` is the composition root. On `Boot { dir }` it opens
    the database, builds every shared concept and every page once over the
    one connection, starts the worker, and answers `Booted { start_tab }`
    (the start tab is a core rule) or `BootFailed { message }`.

### C7. One worker thread owns every module

**Each Dart channel is forwarded into one queue. One thread owns every
concept and page and answers one request at a time.**

- *Think:* principle 8. With one owner there is nothing to lock across a
  call, writes are ordered, and `&mut` is enough: no `Arc<Mutex<_>>` around
  a module, no async in the core.
- *Apply:*
  - A `forward` task per Dart channel wraps each message in `Request` and
    sends it to the worker. The worker owns `Shared` (every concept) and
    `Pages` (every controller) and answers each request with `Vec<Out>`.
  - The rinf runtime is the hub's: a `current_thread` tokio `main` that
    only receives and forwards. The worker is a plain `std::thread`.
  - One exception to the single owner: a replica that a sync engine (C5)
    also writes. It is a concept behind its own lock (`&self` methods, the
    `Mutex` inside, shared as `Arc`), because the engine's steps read back
    what they just wrote and must not wait on a page. The lock is held for
    one operation, never across an `.await`. After each change the engine
    sends the worker `Request::Synced { version }`, and the worker re-sends
    the open pages it moves (C8). The engine writes no other concept.
  - Channels are ordered only within themselves. Two intents whose order
    matters go on one channel, or the later one is guarded so that either
    order is harmless (C4).
  - When the hub can fail and restart while Dart lives on, each failure has
    an epoch. Every page still on screen sends `Open` again with the epoch
    Dart last saw, and each `forward` task drops its channel's intents until
    an `Open` of the current epoch.
  - When Dart goes away, the worker is told (`Request::Stop`), cancels
    what runs, saves what it must, and ends once no sender is left.

### C8. Cross-page links are listed once

**When a request on one page changes what another page shows, the link is
in `worker/follow.rs` and nowhere else.**

- *Think:* principle 9. Pages read shared concepts, so a write on one page
  moves another page's screen. Letting each page notify the others smears
  that order across every controller.
- *Apply:*
  - `followers(&Request) -> Followers` names the pages a request changes,
    with a doc comment saying why for each. Its `match` has no `_` arm on
    the intents, so a new intent fails to compile until it says what it
    moves.
  - After the request's own answer, the worker re-sends each follower's
    screen through `<page>::refresh`, which calls the page's `screen(...)`.
    A request that failed changed nothing, and the re-sent screens are the
    same.
  - A page that is closed answers nothing (`screen` returns `Option`), or
    the project keeps some or all pages open for the app's lifetime (tabs
    in an `IndexedStack`, a banner in the frame) and says which.

### C9. Long work runs off the worker and reports back as requests

**A long job gets an owned copy of what it needs, runs on its own thread,
and sends its progress and result to the worker as requests.**

- *Think:* a sync or import that holds the worker holds up every page. A
  job that writes modules from its own thread brings back the locks and
  merge rules C7 removed. (A sync engine that never ends is C7's exception,
  not a job; an answer it brings a page still reports back as a request.)
- *Apply:*
  - `begin_<job>` on the page checks the tap against the screen, records
    the job on the concept it will change (checked and marked in one step,
    principle 8), and returns a `<Job>Job`: owned, `Send`, holding a copy of
    the data.
  - The hub runs `job.run(...)` on a `std::thread` with a weak sender to
    the worker. The job reports `Request::<Job>Progress`, a
    `Request::<Job>Checkpoint` every N units, and `Request::<Job>Done`.
    The worker applies each one through the page, so it stays the only
    writer.
  - A job has an id (the count of jobs the page has started). Progress or a
    result for a job the concept no longer runs is dropped.
  - Cancel is a flag the job checks between units, and keeps what was
    fetched. An action that invalidates the job (clearing the data it
    replaces) abandons it instead, and its checkpoints and result are
    dropped.

### C10. A failure stays on its page

**A failure is the `Failed { message }` case of the page's `Shown`. The
page keeps its last screen and shows the message in place until the user's
next intent there.**

- *Think:* information the user needs is never shown once and dismissed,
  and nothing steals focus (DESIGN-PRINCIPLES rule 3). A snackbar on a
  global channel also lets one page's failure land on another.
- *Apply:*
  - Never a snackbar or a dialog for a failure. The message sits on the
    page, near what failed.
  - Prefer making the failure impossible: a condition known before the tap
    is in the screen (dimmed control and its reason, C1). A refused field
    is marked under the field by the screen, not reported as `Failed`.
  - A screen re-sent by a follow (C8) does not clear the message; the
    user's next intent on the page does.

### C11. The head keeps no app-wide state

**Every page widget takes a `PageChannel<Shown, Intent>` and holds only
its last screen. Every channel is one field of `PageChannels`.**

- *Think:* state the head keeps is state the core can't see or test. With
  one channel per page and one last screen per widget, there is nothing to
  keep in sync.
- *Apply:*
  - `main` initializes Rust, builds `PageChannels` once from the rinf
    streams, and hands each page its own. No service locator, no global
    holder, no `InheritedWidget` for state.
  - A page widget may also hold presentation state no rule reads: text
    being typed, scroll, expansion, a debounce timer.
  - Navigation is the head's. A page that sends the user elsewhere takes a
    callback from its parent (`onShowDeck`); when the destination must show
    a given item, the head sends that page's intent with the id.

---

## Layout

A flashcards app: shared concepts for the deck, the review log and the
preferences; a study page that shows due cards one at a time; an import
page that fetches a deck over HTTP as a long job; a stats page.

```
Cargo.toml                       workspace: crates/* and gui/native/hub, versions, lints
crates/
  cards-core/
    src/
      lib.rs                     `pub mod` per concept, `pages`, `engine`, `model`, `store`
      model/                     one file per model or value type
        card.rs  card_id.rs  grade.rs  deck_url.rs  study_session.rs
      engine/                    pure rules: due, next_card, schedule; Dice
        dice.rs  due.rs  schedule.rs
      store/                     the one connection, schema consts, migrations
        mod.rs  schema.rs
      deck/                      shared concept
        mod.rs                   Deck: the deep type; DeckError; start_blocked()
        store.rs                 private queries
      reviews/  preferences/     shared concepts, same shape
      import/                    the long job's pipeline and its boundary
        http.rs                  trait HttpClient + the real client
        parse.rs  plan.rs        pure
      pages/
        mod.rs
        study/                   reference page
          mod.rs                 StudyPage, StudyScreen, StudyModules, StudyPageError
          store.rs               the unfinished session
        import/  stats/  settings/
        home.rs                  start_tab(&Deck)
gui/
  native/hub/                    crate `hub`: the bridge, no rules
    src/
      lib.rs                     composition root: Boot → modules → worker → forward
      signals/
        mod.rs                   Boot, Booted, BootFailed, shared pieces (CardView, Grade)
        study.rs                 StudyIntent, StudyShown
      worker.rs                  Request, Out, Shared, Pages, Worker::answer, Clock, real Dice
      worker/
        study.rs                 handle, refresh, and their tests
        import.rs                + JobRunner: runs import jobs on their own thread
        follow.rs                the one list of cross-page links
  lib/
    main.dart                    initializeRust, PageChannels, runApp
    page_channel.dart            PageChannel<Shown, Intent>
    home/page_channels.dart      every page's channel, one field each
    study/study_page.dart        renders StudyShown, sends StudyIntent
    labels.dart                  value enum → label
    ui/                          shared widgets: plain values in, callbacks out
    src/bindings/                generated by `rinf gen`, not committed
  test/                          mirrors lib/
    fakes.dart                   silent channels for pages a test doesn't drive
```

- The core is one crate until a second front end needs part of it. Split
  it then, by @ARCH-RUST-WORKSPACE.md R1 and R2; the rest of this file
  still holds.
- Tests sit in a `#[cfg(test)] mod tests` at the bottom of the file they
  test.

---

## Types

- **Ids:** `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub struct
  CardId(pub u32);`.
- **Value types with a rule:** a private field, built through `FromStr`
  (principle 5.1). Serde routes through it with `#[serde(try_from =
  "String", into = "String")]`.
- **Page state:** a private enum per page (`NoSession | Studying(..) |
  Finished(..)`). Never a `bool` plus `Option`s.
- **Screen:** a public enum or struct per page, `Debug, Clone, PartialEq`,
  so tests compare with `assert_eq!`. Box a variant that holds whole
  entities, or clippy's `large_enum_variant` fails the gate.
- **Errors:** a `thiserror` enum per concept and per page. The page error
  wraps the concepts' errors with `#[from]` and `#[error(transparent)]`. A
  variant the user can meet has a `Display` written as their sentence.
- **Signals:** `<Page>Intent` derives `Deserialize, DartSignal`;
  `<Page>Shown` derives `Serialize, RustSignal`; a type nested in either
  derives `SignalPiece`. Fields are transport types (`u32`, `String`,
  `Option<String>`, `Vec<_>`). A core enum crossing the bridge has a twin
  signal enum and `From` both ways, each an exhaustive `match`.
- **Matching:** no `_ =>` arm on the workspace's own enums, so a new
  variant fails to compile at every mapping and every follow.
- **No `unwrap` or `expect` outside tests.** A poisoned lock is recovered
  with `unwrap_or_else(PoisonError::into_inner)`.

---

## A page controller

```rust
// crates/cards-core/src/pages/study/mod.rs

/// What the study page shows. A screen that offers a new session carries
/// `start_blocked`: `Some` while none can start, and the head dims the start
/// button and shows why.
#[derive(Debug, Clone, PartialEq)]
pub enum StudyScreen {
    Idle { start_blocked: Option<StartBlocked> },
    Card(Box<StudyCard>),
    Finished { reviewed: u32, start_blocked: Option<StartBlocked> },
}

/// The shared modules a study operation reads and writes, lent for one call.
pub struct StudyModules<'a> {
    pub deck: &'a Deck,
    pub preferences: &'a Preferences,
    pub reviews: &'a mut Reviews,
}

#[derive(Debug)]
enum State {
    NoSession,
    Studying(StudySession),
    Finished { reviewed: u32 },
}

/// The study page and the store of its unfinished session.
#[derive(Debug)]
pub struct StudyPage {
    db: Db,
    state: State,
}

impl StudyPage {
    /// A closed page over `db`. Nothing is read until [`StudyPage::open`].
    pub fn new(db: Db) -> Self {
        Self { db, state: State::NoSession }
    }

    /// Opens the page on the saved session, if it is still valid at `now`.
    pub fn open(&mut self, deck: &Deck, now: i64) -> Result<StudyScreen, StudyPageError> { ... }

    /// Closes the page: what it showed is dropped; the saved session stays.
    pub fn close(&mut self) {
        self.state = State::NoSession;
    }

    /// Grades the card on screen and shows the next one. `card` names the
    /// card the user saw, so a late second tap changes nothing and answers
    /// with the screen as it is.
    pub fn grade(
        &mut self,
        card: CardId,
        grade: Grade,
        modules: &mut StudyModules<'_>,
        now: i64,
        dice: &mut impl Dice,
    ) -> Result<StudyScreen, StudyPageError> {
        let Some(mut session) = self.answerable(card) else {          // guard
            return self.screen(modules.deck);
        };
        let due = modules.deck.due(now);                                // load
        let next = next_card(&due, session.seen(), dice);               // decide
        modules.reviews.record(card, grade, now)?;                      // act
        session.advance(next);
        store::save(&self.db.lock(), &session, now)?;
        self.state = State::Studying(session);
        self.screen(modules.deck)                                       // answer
    }

    /// What the page shows now, for a caller whose change elsewhere moved it.
    pub fn screen(&mut self, deck: &Deck) -> Result<StudyScreen, StudyPageError> { ... }
}
```

---

## The hub

The contract for one page:

```rust
// gui/native/hub/src/signals/study.rs

/// A study-page intent from Dart, answered with a [`StudyShown`].
#[derive(Debug, Clone, Deserialize, DartSignal)]
pub enum StudyIntent {
    /// The page is on screen: answers with the saved session, if still valid.
    Open,
    /// The page is gone: what it showed is dropped.
    Close,
    Start,
    /// Grades the card on screen. `card` names it, so a late tap is harmless.
    Grade { card: u32, grade: GradePiece },
}

/// What the study page shows, or why an intent failed.
#[derive(Debug, Clone, PartialEq, Serialize, RustSignal)]
pub enum StudyShown {
    Idle { start_blocked: Option<String> },
    Card { card: Box<CardView>, left: u32 },
    Finished { reviewed: u32, start_blocked: Option<String> },
    /// The page keeps what it showed and shows `message` until the next intent.
    Failed { message: String },
}
```

The mapping:

```rust
// gui/native/hub/src/worker/study.rs

/// Answers one study intent with the page's screen, or its failure.
pub(crate) fn handle(
    shared: &mut Shared,
    page: &mut StudyPage,
    intent: StudyIntent,
    clock: Clock,
    dice: &mut impl Dice,
) -> Vec<Out> {
    let mut modules = StudyModules {
        deck: &shared.deck,
        preferences: &shared.preferences,
        reviews: &mut shared.reviews,
    };
    let screen = match intent {
        StudyIntent::Open => clock.run(|now| page.open(modules.deck, now)),
        StudyIntent::Close => {
            page.close();
            return Vec::new();
        }
        StudyIntent::Start => clock.run(|now| page.start(&modules, now, dice)),
        StudyIntent::Grade { card, grade } => {
            clock.run(|now| page.grade(CardId(card), grade.into(), &mut modules, now, dice))
        }
    };
    vec![answer(screen)]
}

/// The study screen as it stands, for a follow.
pub(crate) fn refresh(shared: &Shared, page: &mut StudyPage) -> Out {
    answer(page.screen(&shared.deck))
}

fn answer(screen: Result<StudyScreen, String>) -> Out {
    Out::Study(match screen {
        Ok(screen) => shown(&screen),
        Err(message) => StudyShown::Failed { message },
    })
}
```

The clock, read once per request:

```rust
// gui/native/hub/src/worker.rs

/// The wall clock, read only by a request that needs the time, so a clock
/// that can't be read fails that request and no other.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clock(pub(crate) fn() -> Result<i64, ClockError>);

impl Clock {
    /// Runs `op` at the time the clock reads. A clock that can't be read, or
    /// `op` failing, gives the message the page shows.
    pub(crate) fn run<T, E: fmt::Display>(
        self,
        op: impl FnOnce(i64) -> Result<T, E>,
    ) -> Result<T, String> {
        let now = (self.0)().map_err(|error| error.to_string())?;
        op(now).map_err(|error| error.to_string())
    }
}
```

The worker's one entry point:

```rust
impl Worker {
    /// Answers `request`: its page's answer, then the screens of the other
    /// pages it changed.
    pub(crate) fn answer(&mut self, request: Request) -> Vec<Out> {
        let followers = follow::followers(&request);   // read before the request moves
        let (shared, pages) = (&mut self.shared, &mut self.pages);
        let mut outs = match request {
            Request::Study(intent) => study::handle(shared, &mut pages.study, intent, self.clock, &mut self.dice),
            Request::Import(intent) => import::handle(shared, &mut pages.import, intent, self.clock, &self.jobs),
            Request::ImportProgress { id, progress } => import::progress(shared, &mut pages.import, id, progress),
            Request::ImportCheckpoint(checkpoint) => import::checkpoint(shared, &mut pages.import, checkpoint),
            Request::ImportDone(outcome) => import::finish(shared, &mut pages.import, outcome),
            // one arm per page and per job report
            Request::Stop => { shared.deck.cancel_running_import(); Vec::new() }
        };
        outs.extend(follow::refresh(followers, shared, pages));
        outs
    }
}
```

The cross-page links:

```rust
// gui/native/hub/src/worker/follow.rs

/// The pages a request changes besides its own. A grade adds a review, which
/// the stats page counts. An import's checkpoints and its end change the
/// deck, which can fill an empty one and light the study page's start.
pub(crate) fn followers(request: &Request) -> Followers {
    match request {
        Request::Study(StudyIntent::Grade { .. }) => Followers { stats: true, ..Followers::default() },
        Request::ImportCheckpoint(_) | Request::ImportDone(_) => Followers {
            study: true,
            stats: true,
            ..Followers::default()
        },
        Request::Study(StudyIntent::Open | StudyIntent::Close | StudyIntent::Start)
        | Request::Import(_)
        | Request::ImportProgress { .. }
        | Request::Stop => Followers::default(),
    }
}
```

The composition root, in short:

```rust
// gui/native/hub/src/lib.rs
write_interface!();

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let boot = Boot::get_dart_signal_receiver();
    let channels = Channels {                      // taken before Dart can send
        study: StudyIntent::get_dart_signal_receiver(),
        import: ImportIntent::get_dart_signal_receiver(),
    };
    tokio::spawn(run(boot, channels));
    dart_shutdown().await;
}

/// Opens the modules on the first `Boot`, starts the worker thread, then
/// forwards every channel into its queue.
async fn run(boot: SignalReceiver<DartSignalPack<Boot>>, channels: Channels) {
    let Some(pack) = boot.recv().await else { return };
    let (shared, pages) = match open_modules(&pack.message.dir) {
        Ok(opened) => opened,
        Err(message) => return BootFailed { message }.send_signal_to_dart(),
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let me = tx.downgrade();                       // the job threads' handle
    std::thread::spawn(move || worker::run(shared, pages, rx, me));  // sends Booted first
    let _stop = StopOnDrop(tx.clone());            // Request::Stop when Dart goes away
    tokio::spawn(forward(channels.study, tx.clone(), Request::Study));
    forward(channels.import, tx, Request::Import).await;
}
```

---

## A long job

```rust
// crates/cards-core/src/pages/import/mod.rs

/// An import the page has started: what it runs with, owned, so
/// [`ImportJob::run`] can go on another thread.
#[derive(Debug)]
pub struct ImportJob {
    id: u32,
    url: DeckUrl,
    cards: Vec<Card>,        // a copy of the deck, never the deck
    cancel: CancelFlag,
}

impl ImportPage {
    /// Starts an import unless one runs or `imports_started` is not the count
    /// the screen showed (a late tap). Records it on the deck and returns the
    /// job with the running screen.
    pub fn begin_import(
        &mut self,
        imports_started: u32,
        url: &str,
        deck: &mut Deck,
    ) -> Result<(ImportScreen, Option<ImportJob>), ImportPageError> { ... }

    /// Saves what a running import has fetched so far, unless the deck
    /// abandoned it.
    pub fn save_checkpoint(&mut self, checkpoint: ImportCheckpoint, deck: &mut Deck)
        -> Result<ImportScreen, ImportPageError> { ... }

    /// Saves a finished import into the deck, unless the deck abandoned it.
    pub fn finish_import(&mut self, outcome: ImportOutcome, deck: &mut Deck)
        -> Result<ImportScreen, ImportPageError> { ... }
}

impl ImportJob {
    /// Fetches and parses the deck, checking for a cancel between cards.
    /// Reports progress and a checkpoint every `CHECKPOINT_CARDS` cards.
    /// Never touches the store.
    pub fn run(self, http: &impl HttpClient, report: impl FnMut(ImportReport)) -> ImportOutcome { ... }
}
```

The hub's `JobRunner` (in `worker/import.rs`) holds the real client and the
worker's weak sender, spawns a `std::thread` per job, and turns each
`ImportReport` into `Request::ImportProgress` or `Request::ImportCheckpoint`
and the outcome into `Request::ImportDone`. A job that can't be spawned
comes back as a failed outcome, never a panic.

---

## The head

```dart
// gui/lib/page_channel.dart

/// One page's channel pair with Rust. Tests build one from a stream they
/// feed and a list that records what was sent.
class PageChannel<Shown, Intent> {
  const PageChannel({required this.shown, required this.send});

  final Stream<Shown> shown;
  final void Function(Intent intent) send;
}
```

```dart
// gui/lib/study/study_page.dart
typedef StudyChannel = PageChannel<StudyShown, StudyIntent>;

/// The Study tab: shows the latest screen Rust sent and sends what the user
/// did. A tap on a card already replaced is answered by Rust with the screen
/// as it is, so the buttons stay enabled.
class StudyPage extends StatefulWidget {
  const StudyPage({required this.channel, required this.onShowImport, super.key});

  final StudyChannel channel;
  final VoidCallback onShowImport;

  @override
  State<StudyPage> createState() => _StudyPageState();
}

class _StudyPageState extends State<StudyPage> {
  late final StreamSubscription<StudyShown> _subscription;

  /// The last screen Rust sent, never a failure; null before the answer to Open.
  StudyShown? _screen;

  /// Why the last intent failed, shown on the page until the next intent.
  String? _failure;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    widget.channel.send(const StudyIntentOpen());
  }

  @override
  void dispose() {
    widget.channel.send(const StudyIntentClose());
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _onShown(StudyShown shown) => setState(() {
        if (shown is StudyShownFailed) {
          _failure = shown.message;
        } else {
          _screen = shown;
        }
      });

  void _send(StudyIntent intent) {
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  @override
  Widget build(BuildContext context) => ListView(children: [
        if (_failure case final failure?) FailureNote(message: failure),
        ...switch (_screen) {
          final StudyShownCard card => _cardChildren(card),
          final StudyShownFinished done => _finishedChildren(done),
          final StudyShownIdle idle => _startChildren(idle.startBlocked),
          // rinf's Shown classes aren't sealed: this arm also covers null.
          _ => _startChildren(null),
        },
      ]);
}
```

- `main` calls `initializeRust(assignRustSignal)`, builds each channel as
  `StudyChannel(shown: StudyShown.rustSignalStream.map((pack) =>
  pack.message), send: (intent) => intent.sendSignalToRust())`, groups them
  in `PageChannels`, and shows a loading view until `Booted`.
- Widgets below the page take values and callbacks, never a channel.

---

## Tests

- **Engine and value types:** plain `#[test]`, scripted `Dice`, fixed
  `now`. No database.
- **Concepts and page controllers:** the real modules over
  `Db::open_in_memory()`, in a fixture that holds the database, every
  module the page is lent, and the page. Call an operation, assert on the
  returned screen and on what the store holds. This is the main test
  layer. A test-only `Db::refuse_writes()` proves a refused write leaves
  memory and disk as they were.
- **Hub mapping:** `worker/<page>.rs` tests call `handle` with an intent
  and assert on the `Vec<Out>`: each intent reaches its operation, a
  failure goes out as `Failed`, `Close` answers nothing. `worker.rs` tests
  drive `Worker::answer` for follows and jobs; a job's HTTP is a client
  that waits on a gate the test opens, so cancel and late reports are
  tested without timing.
- **Head:** a widget test per page over a fake channel (a
  `StreamController.broadcast(sync: true)` the test feeds, and a list of
  sent intents). It checks that each `Shown` case renders and each control
  sends its intent. Never the native library, never a rule.
- **Fakes:** hand-written, no mocking crate or package: canned and gated
  `HttpClient`s in the core's tests, silent channels in `test/fakes.dart`.

---

## Workspace settings and gate

```toml
# Cargo.toml
[workspace]
resolver = "3"
members = ["crates/*", "gui/native/hub"]

[workspace.package]
edition = "2024"

[workspace.dependencies]
cards-core = { path = "crates/cards-core" }
# every external version is set here once; crates write `{ workspace = true }`
```

The workspace lints and `clippy.toml` are those of @ARCH-RUST-WORKSPACE.md.
The gate:

```sh
agent-check                                   # fmt, clippy -D warnings, tests
(cd gui && rinf gen && agent-gated flutter analyze && agent-gated flutter test)
```

Run `rinf gen` after any change under `gui/native/hub/src/signals`; the
Dart bindings it writes to `gui/lib/src/bindings` are not committed.

Crates and packages the architecture expects, each where its role allows
it: `rusqlite` (bundled), `thiserror`, `serde` and `serde_json` in the core;
a blocking HTTP client (`ureq`) behind the core's trait; `rinf`, `tokio`
(`rt`, `sync`, `macros`) and `rand` (the real `Dice`) in the hub only;
`rinf` on the Dart side. Anything else names its reason in the project file.

---

## What the project still names

- Its **reference page**: one page written to this file end to end, core
  controller, signals, mapping, Dart page and their tests. Read it before
  writing a new one.
- Whether pages stay open for the app's lifetime (C8).
- The language of problem text: the core's `Display` in one language, or,
  for a localized app, a message enum per page that the head localizes.
- Crates and packages beyond the list above, each with the reason it
  earned its place.
