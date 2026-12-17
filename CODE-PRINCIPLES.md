# Code principles

Portable rules for writing simple, readable code. Language- and
framework-agnostic. Drop this next to a project's own instructions and let the
project file carry only what is actually project-specific: stack, layout,
architectural commitments, tooling gates. A repo built on a specific
architecture adds that architecture's file (`ARCH-*.md`), which binds these
rules to concrete roles.

Each rule is one line, then how to think about it, then how to apply it.

---

## What we optimize for

Four properties. **Every rule below is derived from them. If a rule ever
conflicts with a property, the property wins and the rule is wrong** — say so
rather than following the rule off a cliff.

- **Testable** — logic can be exercised with plain values. If testing a rule
  needs a mock, an asynchronous wait, or a framework, the rule is in the wrong
  place. "Possible to test" is not enough; it must be cheap to test.
- **Readable** — you can follow a call path by reading, without a graph tool.
- **Simple** — a reader holds three or four things in mind at once. Code is
  simple when the task at hand never needs more than that.
- **Stable** — a one-line business change touches one file.

These four are in tension with each other, and that is the job. Most bad code
comes from maximizing one of them alone.

Two words used throughout:

- **Interface** — everything a reader must know to use a piece of code: its
  inputs, outputs, guarantees, side effects, and required call order. Every
  piece has one, abstract type or not.
- **Boundary** — an abstract type standing in for something a test cannot run.
  Boundaries are rare and deliberate (see rule 3); most pieces are concrete.

---

## Shaping modules

### 1. Small pieces, one story

**Split by what a piece knows, never by size or by steps of a procedure.**

- *Think:* a piece is one chunk in the reader's head only if it can be
  understood without opening its neighbors. Small pieces that must be read
  together are one concept smeared across files — worse than one big piece.
- *Apply:* before splitting, ask: can each part be understood alone, and can
  the caller be understood without opening the part? If either answer is no,
  keep them together.
- *Compose in one place.* The behavior built from small pieces is written out
  in one readable place — a sequence of named calls that reads as the story.
  Behavior that only emerges from pieces calling each other is invisible.

### 2. An interface must pay for itself

**What a piece hides should be large compared to what a reader must know to
use it.**

- *Think:* every interface is something the reader must hold; the payoff is
  everything they can then stop thinking about. A piece that hides little
  costs a hop and a name and returns nothing.
- *Apply:* no pass-through layers — a method that only forwards to another
  method with the same shape is a rename, not a piece. If a piece's interface
  is as complex as its body, inline it.

### 3. Abstraction lives at the border

**Add an abstract type only when the real thing cannot run in a test, or when
two real implementations ship.**

- *Think:* a boundary is where the outside world (network, disk, clock,
  platform, third-party SDK) enters. Inside a boundary everything is concrete.
- *Apply:* prefer a concrete class; add the abstraction when a test forces
  you to, not in anticipation. **If a dependency is already abstract, fake
  that** — wrapping it in a second interface is a rename, not a boundary.

### 4. Generality at the bottom, specificity at the top

**Shared modules speak their own language; feature code is specific to its
feature.**

- *Think:* a module used by several features serves all of them, so it is
  general. Feature code serves one feature, so it is specific. Mixing the two
  pulls feature knowledge into flags or shared code into features.
- *Apply:* extract a shared module when a second feature needs the thing, not
  before. Its interface names its own concepts and never a consumer's — a
  shared module that imports a feature type or branches on "who is calling" has
  leaked.

---

## Placing rules

### 5. Rules live with their data

**Put a rule at the smallest level that has enough data to decide.**

1. A rule about one value → a value type, validated at construction. Invalid
   values cannot exist downstream, so nothing re-validates.
2. A rule about one entity's own fields → an operation-named method on that
   entity (`order.submit()`, `account.withdraw(amount)`). No public setters.
3. A rule spanning entities, still pure → a named policy. Thresholds are named
   config, never inline literals.
4. A rule needing fetched data → the caller loads the facts, then calls down
   for the verdict. **Fetching never decides; deciding never fetches.**

- *Apply:* extract a rule out of its caller when it is reused, or when the
  caller cannot be tested with plain values. A rule used once, testable where
  it sits, stays there. Never put a business `if` in an I/O method, a
  repository, or a job runner.

### 6. Tell, don't ask

**Ask an object for a decision, not for its fields so you can decide for it.**

```
if (state.sparks - cost < 0) { … }                    // wrong
if (!state.balance.canAfford(SparkCost.match)) { … }  // right
```

## State

### 7. Make invalid states unrepresentable

**Model what can actually exist; let the type system rule out the rest.**

- *Think:* a cluster of flags and optionals that must stay in sync
  (`isLoading` + `error?` + `data?`) is a sum type waiting to happen. The same
  goes for time: a required order ("construct, then attach, then use") that
  lives only in people's memory is a bug waiting for a new contributor.
- *Apply:* one sum type per piece of state. A default-value or force-unwrap
  written to satisfy the compiler at a boundary is a design error — fix the
  type. Design order requirements out of the interface instead of
  documenting them.

### 8. State lives with the knowledge it serves

**Fetch state at the boundary, decision state where the decision is made,
cross-network guarantees on the server.**

- *Think:* state is fine; state without a single obvious owner is not.
- *Apply:*
  - Cache, request dedup, invalidation → the shared data module: one
    instance, hidden behind its interface, freshly constructed in every test.
  - "Is this already in progress?" is a rule → state of the piece that decides.
    Check and mark before the first suspension point, so a repeated trigger is
    refused by logic, not by a disabled input. A disabled input renders that
    state; it is not the guarantee.
  - Duplicates caused by retries → one idempotency key per intent, created
    where the intent is decided, resent unchanged by the boundary, enforced by
    the server.

### 9. One owner for cross-module ordering

**When several subsystems must run in a set order, one named, concrete class
owns that order and exposes intent-named flows.**

- *Think:* the "A before B" constraint lives in exactly one place, instead of
  being re-derived at every call site and drifting. This is tell-don't-ask
  applied to sequencing.
- *Apply:* call sites state intent (`configureReturningUser()`), not
  sequence. An ordering owner holds *order*, not business rules — the moment
  it grows a business `if`, it is becoming a god object.

---

## Structure

### 10. Layout follows the shape

- **Models live in their own directory, one file per model.** Never inlined
  into a consumer.
- **A shared/`core` directory is infrastructure and primitives.** If something
  under it has its own entry point, workflow, or feature state, it is a
  feature in the wrong place.
- **Cross-feature handoff carries an id, not data.** The destination loads
  what it needs — cheap when the shared data module caches. Passing loaded data
  couples two features' shapes together.

### 11. Consistency beats local cleverness

**Follow the architecture the project has committed to. Deviate only with a
stated reason.**

### 12. Known debt

**Don't propagate it, don't clean it up as a side effect.** Cleanup belongs in
a dedicated change, not in the margins of unrelated work. A project that
catalogues its debt should say where; the rule is the same either way.

---

## When the rules don't answer it

1. Find the closest existing example in the codebase and read it end to end.
   **The code is the specification** — a prose copy of a file layout goes
   stale the week after it is written.
2. Prefer the smallest thing that satisfies the four properties. When in
   doubt, fewer layers.
3. If the existing pattern conflicts with what you need, **say so and propose
   a resolution** — don't invent a new pattern quietly, and don't restructure
   an existing module without being asked.

---

## Working style

- Minimal, targeted changes over rewrites. Touch only what the task needs.
- Direct responses, no padding.
- Verify before reporting done: re-read what you changed, run the project's
  analyze/lint/test gate.
- Reaching for a suppression comment to silence a *style* lint usually means
  you misremembered a language feature. Check how the surrounding code already
  solves it before suppressing anything.
- **Facts about the code** — a fix's rationale, a design decision, a gotcha, a
  ticket link — go in the commit body, the PR description, or a doc, where
  they travel with the code. Cross-session memory is for working style and
  process, not code facts.
