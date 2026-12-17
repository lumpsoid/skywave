# Design principles

Portable rules for designing interfaces people can use without thinking about
the interface. Platform- and toolkit-agnostic. The companion to
@CODE-PRINCIPLES.md: that file is about the code a reader has to hold in mind,
this one is about the screen a user has to hold in mind.

Built from the 1987 Apple *Human Interface Guidelines*, then tested against
Jef Raskin's *The Humane Interface* (2000). The HIG's first chapter states
the premises; the rest of the book applies them to windows, menus, dialogs,
selection and colour. Those applications are where most of the checks below
come from, with the 1987 widgets removed and the reasoning kept. The HIG says
what a good interface feels like. Raskin explains why, using known limits
of human attention and memory, and turns most of those explanations into
measurements. Where the two
disagree, this file takes a side and says which one.

Each rule is one sentence. Under it:

- *Why*: the human limit or need behind it.
- *Check*: how you notice it being broken on a real screen. A check is
  something you count, time or list. If you can't run it, the rule is still
  a slogan.
- *Trades against*: the rule it can conflict with, and which one wins.

**The rules are ranked. When two conflict, the lower number wins** unless the
rule says otherwise. If a rule ever conflicts with a property below, the
property wins and the rule is wrong. Say so instead of following it anyway.

---

## What we optimize for

- **Work is safe.** Nothing the user made is lost to a mistake, a crash or a
  misread screen. Raskin's first law: *a computer shall not harm your work or,
  through inaction, allow your work to come to harm.*
- **Attention stays on the task.** A person attends to one thing at a time.
  The interface is good when, after a little use, it stops being that thing.
- **Habits are safe to form.** Anything done repeatedly becomes automatic,
  whether the designer likes it or not. Every habit the interface teaches must
  stay correct every time it fires.
- **Least work.** Raskin's second law: *a computer shall not waste your time
  or require you to do more work than is strictly necessary.* This one can be
  measured (rule 9).

Three facts about people that the rules rely on:

- **One locus of attention.** You can consciously attend to one thing.
  Everything else is either automatic or unnoticed. That includes indicators
  sitting right next to the cursor.
- **Habituation is involuntary.** No amount of training stops a repeated
  sequence from becoming automatic. A sequence shorter than 1–2 seconds can't
  be stopped once started.
- **Short-term memory is small and fast-fading.** A handful of items, gone in
  10–20 seconds, sooner if anything new arrives. A message seen 5 seconds ago
  is not remembered word for word.

---

## The rules

### 1. Every action can be undone

**Any change the user makes can be reversed, even after other actions in
between. Undo protects; asking "are you sure?" does not.**

- *Why:* errors are certain. A confirmation that always gets the same answer
  becomes part of the habit ("delete, Enter") within days and stops
  protecting anything. It also fails exactly when it matters, because a
  person absorbed in a task doesn't read warnings. Undo works after the
  mistake, when the user has noticed it.
- *Check:*
  - List every action that destroys or changes user content (delete,
    overwrite, move, send, close without saving). For each one: can it be
    undone after three unrelated actions? Any "no" is a violation.
  - Count confirmation dialogs. Each one whose usual answer is the same
    button is a violation. Replace it with undo.
  - Deleted things go somewhere the user can see and search, not into an
    invisible buffer that the next cut overwrites.
  - The user never has to save. Work is preserved automatically, including
    in-between states.
  - Undo names what it will undo ("Undo Typing", "Undo Delete 3 Items"),
    and when undone, the change is scrolled into view so the user sees it
    happen (both from the HIG).
  - Every operation that takes longer than about a second can be cancelled
    while it runs (the HIG's "always provide a way out").
  - Cancel, Escape and Back never lose what the user entered (HIG: Escape
    "should never cause the user to lose valuable information"). Cancelling
    is itself never confirmed. The HIG asks for a confirmation box "to be
    sure Escape wasn't pressed accidentally"; keep the partial work instead,
    so an accidental cancel costs nothing.
  - A selection that took more than one gesture to build survives a stray
    click: undo or a "previous selection" command brings it back.
- *Trades against:* implementation cost, and actions the world won't let you
  reverse (a sent message, a payment). For those, delay the commit and make
  the action undoable during the delay ("Sent. Undo" for a few seconds)
  before you reach for a dialog. If a real confirmation is unavoidable, it
  states the specific consequence in the user's words and appears rarely
  enough to be read. *HIG vs Raskin:* the HIG lets risky actions proceed
  after a warning and confirmation, and its undo is one level deep. Its own
  spec for the "Save changes before closing?" box concedes the problem:
  "a great deal of work can be lost if a user mistakenly clicks No", and
  its answer is to make the box identical everywhere. That protects through
  habit, which is Raskin's argument. Raskin wins: multi-level undo first.

### 2. The same gesture always does the same thing

**A key, click or control has one meaning everywhere it is available. No
modes.**

- *Why:* a mode is any state the user isn't attending to that changes what a
  gesture does. Habits fire without checking the mode. Indicators (a cursor
  shape, a lit Caps Lock, a label) don't help, because they aren't the user's
  locus of attention. Experts are not protected; their habits are the
  strongest.
- *Check:*
  - For each frequent gesture, list the states in which its result differs.
    Each one the user isn't looking at when they act is a mode error waiting
    to happen.
  - Tools that stay selected after use (a tracer, an eraser, a "pick" mode).
    The tool reverts after one use, or is held.
  - Keys whose meaning shifts with context. Return is the usual one: new
    line in text, default button in a dialog, next row in a table, same as
    Tab somewhere else. List every meaning Return has in the app; each one
    beyond "new line" or "commit this field" needs a reason.
  - Every modifier has one meaning across the app. Shift always extends a
    range, Ctrl/Cmd-click always toggles one item, on text, lists and
    canvases alike. (The HIG lets Shift-click toggle on graphics but extend
    in text.) Chords are at most Shift plus one other modifier.
  - How long a press lasts never changes what it does, except to repeat it
    (HIG: "pressing by itself should have no more effect than clicking").
    A long-press menu is a timing mode.
  - Toggle buttons whose label flips (Lock ↔ Unlock) are read as state and
    misread. Use a checkbox or radio buttons labelled with adjectives
    (*Locked*), which show the state and the alternative.
  - Dialogs that block the rest of the app are modes. The user must be able
    to look something up before answering.
  - Every preference that changes what a command does is a mode the user set
    and forgot. Count them, and justify each one.
- *Allowed:* **quasimodes**, states the user holds physically (Shift, a held
  key, press-drag-release). Muscle tension doesn't fade from awareness, so
  these cause no mode errors. Keep to about four to seven, and use them for
  control, not for entering content. A held gesture (press, drag, release)
  shows all the way through what releasing will do, commits only on
  release, and can be abandoned by releasing outside the target. Opening a
  value picker and releasing without moving changes nothing. Also allowed:
  state that *is* the locus of attention, such as the selection a command
  acts on.
- *Trades against:* fewer controls and a smaller screen. A device with more
  visible controls, each with one meaning, beats one with few buttons and
  deep menus. No modes wins. *HIG vs Raskin:* the HIG states the same rule
  ("a given action on the user's part should always have the same result")
  and already accepts held "spring-loaded" modes, which are Raskin's
  quasimodes. But it also allows tool modes that imitate real tools (the
  MacPaint palette), modes that change only attributes (bold while typing)
  and alert modes. Its test for a palette tool is that "changing from one
  mode to another is almost instantaneous and ... the user can always see
  at a glance which mode is in effect". Its remedy is a visible indicator
  near the object, such as the pointer changing shape. Raskin's Vellum
  example shows exactly that remedy failing for years, because the
  indicator isn't where attention is.
  Raskin wins: tools revert after use, or are held. One HIG check survives
  unchanged: **no mode ever prevents saving or quitting.**

### 3. Don't take the user's attention; let them set the pace

**The interface never interrupts the task, never makes the user wait without
reason, and never hurries them.**

- *Why:* attention is single. Pulling it to the interface drops the task,
  and returning to the task costs seconds. People absorbed in work miss
  messages, so a message that must be read is a message that will sometimes
  be missed.
- *Check:*
  - For every message: does it need an answer that carries information?
    If its only button is OK, it carries no information. Remove it, or show
    it in a way that needs no dismissing and that typing straight through
    makes go away.
  - For every error message: could the design make the condition impossible
    (disable it at the source, accept the input and flag it, produce
    *undefined* instead of stopping)? Raskin's test: an error message is
    usually an error in the design.
  - Information the user needs (a code, a path, a count) stays on screen
    until it is no longer needed. It is never shown once and dismissed.
  - The app reopens where the user left off, not at a home screen.
  - Nothing steals focus or moves the cursor or insertion point.
  - Guidance (wizards, onboarding, required steps) doesn't lock the rest of
    the app. The HIG's version: the program is "prepared for the user to do
    anything at any time", so "there's no reason not to let the user set
    printing options before there's anything to print". List the steps that
    are forced into an order; each needs a reason in the data, not in the
    code.
  - Message text is in the user's words, names the exact item at fault and
    says what to do. The HIG's test before writing one: "Can the
    application handle this without an error?" Each message is one
    full sentence with named placeholders, never glued together from
    fragments, so a translator can reorder it.
  - Input validation never uses an alert. The HIG suggests one when a user
    types letters into a number field; instead, in order of preference:
    make the bad input impossible, accept it (read l and O as 1 and 0), or
    mark it in place without blocking.
- *Trades against:* rule 6 (feedback). Feedback appears where the user is
  looking and asks for nothing. Attention wins. *HIG vs Raskin:* agree. The
  HIG's "user control: the user, not the computer, initiates and controls all
  actions" is this rule. Raskin adds that the alert itself is the failure.

### 4. Things stay where they are

**Controls, content and layout move only when the user moves them.**

- *Why:* habits are spatial. A reach that worked yesterday has to work
  today. The HIG calls this perceived stability; Raskin's habituation
  explains why it matters.
- *Check:*
  - Anything that reorders by itself: adaptive or most-recently-used menus,
    "smart" toolbars, ranked suggestions in a slot the user reaches for out
    of habit. If a shortcut copy is shown, the original stays in its usual
    place too.
  - Layout shift during load. Time it: content that moves after first paint
    breaks this rule.
  - Buttons whose label or function changes with context.
  - Unavailable actions are dimmed in place, not removed. A menu whose items
    are all unavailable still opens, so the user can see what exists.
  - Returning to a view restores it exactly: scroll position, selection,
    the contents of a panel or dialog the user closed. Test it: leave,
    come back, and compare.
  - The same kind of box appears in the same place with its buttons in the
    same order every time.
  - Tab order follows visual order, with no exceptions (the HIG allows
    them "if there's a good reason").
  - Scrolling and paging move the view only, never the insertion point or
    the selection.
  - No beginner and expert versions, no automatic promotion between them.
    Each feature is learned once, by everyone, the same way.
- *Trades against:* personalization and adaptive speed-ups. Stability wins.
  Each preference must state the problem it solves, and having to add one
  usually means the default is wrong. *HIG vs Raskin:* the HIG's aesthetic
  integrity wants users to control how their workspace looks. Raskin wins:
  preferences are modes, and appearance only is the most a preference may
  change. **Decision on user-defined keys and macros** (the HIG reserves
  Control and F1–F15 for them): a user may bind keys the app leaves
  unassigned, which adds meaning without changing any. Rebinding a key
  the app already uses is not offered.

### 5. Show what can be done, and act on the thing itself

**Every available action is visible on screen, so the user recognizes
instead of recalling, and it acts directly on the object, not on a stand-in.**

- *Why:* recall is slow and fails. Recognition is fast. If a feature has to
  be memorized, found by luck or looked up in help, it doesn't exist for most
  users. (HIG: see-and-point, direct manipulation, WYSIWYG.)
- *Check:*
  - List features reachable only by a hidden gesture: double-click,
    long-press, hover-only, unlabelled swipe, right-click with no visible
    equivalent. Each needs a visible way in.
  - Ask of every element: how does the user know it can be acted on?
    It needs an answer that comes from looking.
  - The screen shows the result, not a description of what will happen
    (live preview, not "settings apply on save").
  - Looking costs nothing. Opening a menu, hovering, selecting and
    browsing commit nothing and change no content. An action that needs
    more input before it runs says so in its label (the HIG's ellipsis).
  - Nothing the user needs depends on memory, colour vision or hearing
    alone (HIG: designing for disabled people). Every sound has a visible
    counterpart.
  - Proxies: dragging an icon to a trash can when you could select the
    thing and press Delete.
- *Trades against:* visual simplicity (rule 8). Show the actions for the task
  at hand. Manage clutter with hierarchy, not by hiding things. Visibility
  wins. *HIG vs Raskin:* agree on visibility. They disagree on icons: the
  HIG says "wherever an explanation or label is needed, consider using an
  icon". Raskin wins, because an icon's meaning is invisible (rule 8).

### 6. Answer every input at once, and honestly

**Every input gets a visible acknowledgement within a quarter of a second.
Anything longer shows real progress.**

- *Why:* after about 250 ms with no response, people start to doubt and
  retry, and the retries do damage. No system finishes every operation that
  fast, but every system can acknowledge the input that fast.
- *Check:*
  - Time from input to the first visible change, on the slowest supported
    device. Over 250 ms is a violation.
  - Progress indicators move linearly with time. If you don't know how long
    something takes, say so instead of showing a bar that lies.
  - Typing never lags behind the keys.
  - Keys and clicks given while the app is busy are kept and applied in
    order, never silently dropped. Drop them only where replaying would
    do damage.
  - Holding a command shortcut runs the command once, not on auto-repeat.
  - Startup and resume: measure them. Delays the user just accepts are still
    delays.
- *Trades against:* rule 3. Feedback goes where the user is looking, not in a
  status bar, and never asks for an acknowledgement. *HIG vs Raskin:* agree.
  Raskin adds the number.

### 7. One way to do each thing

**Each command has one method. Choice of method is not a feature.**

- *Why:* choosing between methods takes attention away from the task, and a
  habit forms only on a path that is always the same. Raskin calls this
  monotony, the counterpart of modelessness: one gesture per result, one
  result per gesture.
- *Check:*
  - Count methods per command. A second method needs a reason the first
    can't serve.
  - Duplicate mechanisms for the same job, such as three text editors with
    three sets of rules for a name field, a search box and a document. Text
    editing behaves the same everywhere text can be typed. A small field
    may offer less, but never something different (HIG: "upward-compatible
    with the full text-editing capabilities"). The minimum for every field:
    select all, replace a selection by typing, Backspace, double-click
    selects a word, an arrow key collapses a selection to its edge, and
    undo, cut, copy and paste.
  - Word, line and paragraph are defined once and shared by clicks, arrow
    keys and delete (HIG: the same "definition of word" for double-click
    and for moving by word). Each extra click widens the last selection;
    clicks past the last level do nothing.
  - "Expert" shortcuts that exist because the main path is slow. Fix the
    main path.
  - Methods kept for backward compatibility alone.
- *Trades against:* speed for frequent actions. **Decision:** a keyboard
  shortcut is allowed when it is printed on or next to the visible control it
  triggers, so it is the same command reached faster and is learned by
  seeing it. Rule 5 wins: the visible way always exists.
  **Decision:** selection gets one pointer method and one keyboard method
  per unit (character, word, line, item). Both produce the same selection,
  and either can extend what the other made. Double-click and
  triple-click are kept as platform convention (rule 8), but, as the HIG
  says, double-clicking "must never be the only way to perform a given
  action". *HIG vs Raskin:*
  the HIG asks for "one coherent way" but accepts shortcuts. Raskin calls
  menus plus shortcuts "two wrongs". This file takes the middle position
  above.

### 8. Things look alike only if they are alike

**Appearance is the only clue a screen gives. Same look means same
behaviour, and visual weight follows importance.**

- *Why:* a screen has no texture or weight, so the eye reads function from
  form. The HIG's aesthetic integrity and Raskin's "objects that look the
  same are the same" make the same point. A screen that is attractive but
  inconsistent teaches the wrong things.
- *Check:*
  - Pairs that look alike but behave differently (a label styled like a
    link, a button that looks like a heading).
  - Controls that set a value look different from controls that run a
    command. A dropdown holds values only, never actions (HIG: pop-up
    menus "should not be used for commands"). Pairs that do the same thing
    but look different.
  - Blur the screen or squint at it. The most important thing should be the
    first thing you see, then the second (HIG: clarity).
  - Icons: label them with words unless testing shows the icon alone works.
    Icons work at most a dozen at a time, distinct from each other, and
    larger than the text label would be. If it needs a tooltip, it needed a
    word. Icon plus word is fine; the HIG reports that pair is remembered
    better than either alone.
  - Colour (mostly from the HIG's colour section):
    - Design it in greyscale first. If the screen doesn't work without
      colour, colour is carrying something it shouldn't. Roughly 8% of men
      can't tell red from green.
    - Colour belongs to content, not chrome. Controls, frames and dialogs
      work without it.
    - Colour used as a code: one coding scheme at a time, no more than about
      four colours when the coloured items are scattered, seven when they are
      close together.
    - Colour draws the eye. A destructive action painted red gets looked at,
      and so clicked by mistake, more often. Don't make it the most
      prominent thing on screen.
    - Light blue is the least legible colour for text and thin lines. Use it
      for things meant to recede, such as grid lines.
    - Small areas can't be told apart by colour. A colour change on a small
      object must be large, or carried by shape too.
  - Contrast and size: an element that is too small or too faint to notice
    is not visible (rule 5).
  - Text must have room to grow (HIG appendix B: "Translation will make
    most strings longer"). Lengthen every string by about 40% and set the
    system text size to its largest. Then nothing may be cut off, overlap
    or drop into an overflow menu. If it does, use fewer items, not icons.
  - Switch the locale. Every date, time, number, currency, unit and sorted
    list follows it, both when shown and when typed in.
  - A picture of a real-world object (phone, mailbox) means something only
    where that object looks like that. Check it in each target market or
    use a word.
- *Trades against:* brand or novelty, and platform convention. The platform's
  standard control wins over a custom one (HIG: consistency beats
  idiosyncratic cleverness), unless the standard breaks rule 2 or 1.
  *HIG vs Raskin:* agree on consistency. Raskin wins on icons and on the
  metaphor (see below).

### 9. Least work, measured

**The user supplies no more input than the task needs. Measure it instead of
arguing about it.**

- *Why:* every keystroke, reach and decision costs time and attention.
  Raskin's tools turn "feels clunky" into a number you can check.
- *Check:*
  - **Keystroke-level model** for the three most frequent tasks. Add up
    K (key) 0.2 s, P (point) 1.1 s, H (move hand between keyboard and
    pointer) 0.4 s, M (mental preparation) 1.35 s, plus R, the system's
    response time. Use it to compare two designs; it ranks them reliably even
    though the absolute numbers vary.
  - **Information efficiency:** the minimum information the task needs,
    divided by what the design asks for. A dialog with only OK scores 0.
    A required Enter after a value that could end itself (e.g. "302F")
    lowers it.
  - **Fitts:** time ≈ 50 + 150·log₂(D/S + 1) ms. Frequent targets are large
    and close. Screen edges and corners are effectively infinite targets.
    Small icon buttons are slow buttons.
  - **Hick:** one menu of eight beats two nested menus of four. Flatten,
    but only as long as the whole menu stays visible without scrolling at
    the smallest window size. An item you have to scroll to reach is hidden
    (rule 5). At most one level of submenu, and only for lists of similar
    values such as fonts, never to tuck commands away (HIG: "only one
    level of hierarchical menu is used").
  - Run the count on at least one non-US keyboard layout too. A shortcut
    that needs Shift or two hands on AZERTY costs more there.
  - Controls that are always set the same way: remove them. "If a control
    must always (or never) be operated, don't provide it."
- *Trades against:* rules 5 and 7 (more visible, fewer methods can cost a
  keystroke). The higher-ranked rule wins, but the cost gets measured and
  written down, not guessed.

---

## What was kept, changed and dropped

How each HIG principle came through the test against Raskin:

| HIG 1987 | Here | Raskin's effect |
|---|---|---|
| Metaphors from the real world | **dropped** as a principle | "Intuitive" means "familiar", and familiar means learned. Use a metaphor where it measurably shortens learning. Never keep one that costs efficiency, and never operate on a picture of the thing instead of the thing. The HIG half-agrees: its appendix B warns that telephones and mailboxes don't look the same everywhere. |
| Direct manipulation | rule 5 | sharpened: no proxies (trash-can icon vs. Delete on the selection) |
| See-and-point | rule 5 | agrees: visibility, recognition over recall |
| Consistency | rules 7, 8 | sharpened into monotony; backward compatibility rejected as a reason |
| WYSIWYG | rule 5 | agrees: show results, not promises |
| User control | rule 3 | agrees on pace and initiative; rejects "warn, then let them proceed" as protection |
| Feedback and dialog | rules 6, 3 | agrees on feedback, with a number (250 ms); against dialog as interruption |
| Forgiveness | rule 1 | sharpened: undo instead of warnings; the HIG's own "alerts should be infrequent" taken to its end |
| Perceived stability | rule 4 | agrees, and extends it to adaptive menus and preferences |
| Aesthetic integrity | rule 8 | splits it: keeps "different things look different", drops "users control the look" |
| Modelessness (ch. 1, programming strategy) | rule 2 | same goal; Raskin rejects the HIG's permitted tool modes and its indicator remedy |
| Event loop, reversible actions, plain language | rules 3, 1 | agree |
| Colour (ch. 2) | rule 8 | agrees; Raskin's colour limits match the HIG's 4–7 |
| User testing (ch. 1) | closing section | agrees; Raskin adds measuring before testing |
| — (absent) | rule 9 | added: quantification |

---

## When the rules don't answer it

1. Ask what the user's locus of attention is at that moment, and design so
   the interface isn't it.
2. Ask what habit the design will train after a hundred uses, and whether
   that habit is ever wrong.
3. If two designs remain, measure them (rule 9), then test with people.
   The numbers rank designs; they don't replace watching someone use them.
   The HIG's method still holds: test early, on paper if there's no code
   yet; use a few people who know the task but not your product ("naive
   experts"); record time, errors and what they say aloud while working;
   fix, then test again.
