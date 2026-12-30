# What Flutter redraws, and when a deep `==` pays

A page gets a new screen from Rust as a new Dart object, often equal to
the one it shows. It can take every screen (`setState`) and let the
framework find what changed, or compare the screen with the last one
(the bindings' deep `==`) and drop an equal one. This file says what the
framework skips by itself, what each choice costs, and how to measure it.
Every claim below comes from the framework's source or was measured on
the OnePlus 6 and the maintainer's machine (perf-08, `9e575b`).

Source references are to Flutter 3.47.9 (framework revision `c197ca5199`),
under `packages/flutter/lib/src/` of the SDK. Line numbers move between
releases; the function names don't.

## Short version

- **Flutter never skips building a widget that is a new object.** Widget
  `==` is identity, and a rebuilt parent hands its children new widgets,
  so every element in view builds again, changed or not. Building is the
  costly part: 11 to 24 ms a frame for the session list on the phone.
- **It does skip layout and paint where nothing changed**, through `==` on
  each render property. That saves little, because layout and paint were
  cheap: on the phone an equal list's layout is 0.2-0.4 ms (1.5 ms when
  changed) and it still paints 204 of 272 render objects.
- **The skip Flutter honours is identity**: the same widget object in the
  same place is not built at all, nor anything under it. `const` widgets
  and widgets kept per data object get this.
- **A page under another still builds.** A covered route is neither laid
  out nor painted, but its elements build on every `setState`: a
  covered session list paid the whole 11 to 24 ms, until it was sent
  nothing while covered (`Cover`, D73).
- **A deep `==` costs time in proportion to the content it reads before
  the first difference**: ~0.9 µs a row on the phone for an equal list,
  ~1 µs in all when the first row differs. That is 12 to 90 times cheaper
  than the build it saves, on the phone and on the machine alike.
- **The cheapest equal screen is the one Rust never sends**: decoding is
  paid on Dart's UI isolate before any `==` can run (7-8 ms for a
  1,000-row list on the phone).

## What a `setState` costs, step by step

### Build: identity or a full rebuild

`State.setState` marks the element dirty; the next frame's
`BuildOwner.buildScope` calls `Element.rebuild`, which calls `build()` and
reconciles the new child widgets with the old elements in
`Element.updateChild` (`widgets/framework.dart`, ~3995):

```dart
if (hasSameSuperclass && child.widget == newWidget) {
  // the same widget object: nothing under it is visited
  newChild = child;
} else if (hasSameSuperclass && Widget.canUpdate(child.widget, newWidget)) {
  child.update(newWidget);   // same type and key: update in place
  newChild = child;
} else {
  deactivateChild(child);    // otherwise: a new element
  newChild = inflateWidget(newWidget, newSlot);
}
```

`child.widget == newWidget` is identity: `Widget.operator ==` and
`hashCode` are `@nonVirtual` and call `Object`'s (~365). No widget can
compare its fields to say "I am equal". `canUpdate` (~382) only checks the
runtime type and key.

What `update` does next depends on the element:

- `StatelessElement.update` (~5905) and `StatefulElement.update` (~5999,
  after `didUpdateWidget`) call `rebuild(force: true)`: `build()` runs
  again, whatever the fields, and its children go through `updateChild`
  in turn. A changed row and an unchanged one cost the same.
- `ProxyElement.update` (~6156) notifies its dependents
  (`InheritedWidget.updateShouldNotify` decides who) and rebuilds.
- `RenderObjectElement.update` (~6819) calls the widget's
  `updateRenderObject`, which sets each property on the render object.
  This is where the framework first compares values.

So a `setState` high in a page rebuilds every element under it, down to
the leaves, unless a subtree is reached through the same widget object.

### Lazy lists rebuild every row they hold

`ListView.builder`, `SliverList.builder` and `SliverList.separated` build
a new `SliverChildBuilderDelegate` with the parent's `build()`.
`SliverMultiBoxAdaptorElement.update` (`widgets/sliver.dart`, ~953)
rebuilds when the delegate's `shouldRebuild` says so, and for a builder
delegate it always does (`widgets/scroll_delegate.dart`, ~579:
`=> true`). `performRebuild` (~969) then calls the builder for every child
it holds (the rows in view plus the cache extent) and reconciles each
through `updateChild`. Rows outside the viewport are never built, so a
lazy list's build cost depends on the rows in view, not on the list's
length. The list's length still costs decode and any `==`.

### Layout and paint: compared per property

Render object setters return early on an equal value and mark only on a
change:

- `RenderDecoratedBox.decoration` (`rendering/proxy_box.dart`, ~2411),
  `RenderPadding.padding` (`rendering/shifted_box.dart`, ~157):
  `if (value == _x) return;`, then `markNeedsPaint()` or a new layout.
- `RenderParagraph.text` (`rendering/paragraph.dart`, ~422) calls
  `InlineSpan.compareTo` (`painting/text_span.dart`, ~481), which walks the
  span tree and answers `identical`, `metadata`, `paint` or `layout`; only
  `paint` and `layout` mark the paragraph dirty. Equal text with equal
  style is a string compare per span.
- `RenderObject.layout` (`rendering/object.dart`, ~2864) returns at once
  when the object is not dirty and its constraints are equal.
- `PipelineOwner.flushPaint` repaints only the repaint boundaries that
  were marked.

This is the "Flutter checks that nothing changed and skips the pricy
part": it holds for layout and paint, after the build has already run.

### A covered page builds, but is not laid out or painted

`Overlay` puts the routes under an opaque one in `_Theater`'s first
`skipCount` children (`widgets/overlay.dart`, ~979): "doesn't layout and
render the first [skipCount] children". `_childrenInPaintOrder` starts
after them, so they are neither laid out nor painted. Their elements stay
mounted, though, and a `setState` there still rebuilds them in the next
frame's build phase, including a lazy list's rows (they rebuild in
`performRebuild`, a build-phase step, not in layout).

### What the bindings' `==` reads

rinf generates `operator ==` for every signal type
(`gui/lib/src/bindings/signals/*.dart`, from `rinf gen`): `identical`
first, then the runtime type, then each field in order with `&&`, and
`listEquals` (`foundation/collections.dart`, ~58) for a list, which checks
the length, then `identical`, then each element with its own `==`. It
stops at the first difference. Two decoded screens are never identical,
so an equal screen is read to the end.

## Measured

The probe is `gui/test/sessions/session_list_cost.dart`, run by
`gui/integration_test/session_list_cost_test.dart` (commands in its
doc comment): the session list at 50, 330 and 1,000 sessions, one list a
frame, 18 frames after 2 of warm-up, p50 in ms. The phases are the
framework's own timeline blocks (`BUILD`, `LAYOUT (root)`,
`PAINT (root)`, collected with `FlutterTimeline.debugCollect`); a lazily
built row builds inside layout, so a row built late counts in both. The
counts come from frames of their own with `debugProfileBuildsEnabled` or
`debugProfilePaintsEnabled` on, which add one timeline block per element
built or render object painted.

The tables are of the page as it was before perf-21 (`e405bb`), which took
every list and kept none of its widgets; what that changed is under them.

OnePlus 6, profile, semantics off, the list on top:

| sessions | list sent      | decode | `==` | build | layout | paint | frame | elements built | painted |
|---------:|----------------|-------:|-----:|------:|-------:|------:|------:|---------------:|--------:|
|       50 | changed        |   0.5  |   -  |  12.6 |   1.5  |  1.8  |  16.8 |          1,750 |     273 |
|       50 | equal, taken   |   0.7  |   -  |  19.7 |   0.4  |  1.9  |  23.0 |          1,750 |     205 |
|       50 | equal, `==`    |   1.0  | 0.16 |   0   |   0    |   0   |   0.6 |              0 |       0 |
|      330 | changed        |   2.2  |   -  |   6.0 |   0.4  |  0.8  |   7.7 |          1,866 |     272 |
|      330 | equal, taken   |   2.8  |   -  |  11.5 |   0.2  |  1.2  |  13.5 |          1,866 |     204 |
|      330 | equal, `==`    |   3.5  | 0.37 |   0   |   0    |   0   |   0.5 |              0 |       0 |
|    1,000 | changed        |   8.2  |   -  |  11.8 |   0.8  |  1.6  |  14.7 |          1,866 |     272 |
|    1,000 | equal, taken   |   7.5  |   -  |  11.2 |   0.2  |  1.2  |  13.2 |          1,866 |     204 |
|    1,000 | equal, `==`    |   7.7  | 0.92 |   0   |   0    |   0   |   0.4 |              0 |       0 |

That is run 1 of two. Run 2 gave the same counts and `==` times (0.16 /
0.37 / 0.91 ms) and builds of 11-19 ms on top: a frame's build varies
more between runs than between list lengths.

Covered by another page, the list builds the same 1,750-1,866 elements
(build 10-24 ms p50, frame 11-25 ms) and paints none.

`==` on a list that differs: in its first row ~1 µs at any length; in its
last row 0.05 / 0.30 / 0.61 ms, as it reads every row before.

Maintainer's machine, profile, the list on top:

| sessions | equal `==` | build, equal taken | frame, equal taken |
|---------:|-----------:|-------------------:|-------------------:|
|       50 |      0.008 |                1.6 |                2.3 |
|      330 |      0.036 |                1.3 |                2.0 |
|    1,000 |      0.134 |                1.5 |                2.2 |

The phone pays 7-20 times the machine's `==` and 8-13 times its build:
both grow, and the check stays 12 to 90 times cheaper than the build it
saves.

What the numbers show:

- The same 1,750-1,866 elements build whether the list changed or not:
  the framework did not skip one.
- An equal list lays out in a quarter to a third of the time and paints a
  quarter fewer objects: the property checks work, on parts that were
  cheap.
- The equal `==` grows with the list (~0.9 µs a row on the phone); the
  build does not (the rows in view). They would meet near 12,000 rows on
  the phone, where decoding alone would take ~90 ms.

Since perf-21 the page drops an equal list and keeps its frame, scope bar
and rows (`Kept`). OnePlus 6, a changed list, measured the same way, before
(one run) and after (two runs):

| sessions | elements built | build p50           | frame p50           | frame p90           |
|---------:|---------------:|--------------------:|--------------------:|--------------------:|
|       50 |   1,750 -> 314 |  16.6 -> 3.7 / 3.0  |  20.3 -> 8.7 / 7.0  | 32.5 -> 14.7 / 14.6 |
|      330 |   1,866 -> 300 |  11.9 -> 3.2 / 3.1  |  14.7 -> 7.0 / 7.0  | 30.1 -> 17.1 / 13.1 |
|    1,000 |   1,866 -> 300 |  10.6 -> 2.3 / 2.3  |  13.2 -> 5.2 / 5.3  | 26.4 -> 10.5 / 12.2 |

What still builds is the changed row and the lazy list's own wrappers
around each child it holds.

## What to do in this repo

1. **Keep equal screens on the Rust side.** A page controller compares
   the screen it built with the one it showed and sends nothing when they
   are equal (`SessionsPage::synced`, `SessionPage`'s row diffs). Rust's
   derived `PartialEq` is cheaper than Dart's `==`, and nothing is
   serialized or decoded.
2. **Compare in Dart when an equal screen can still arrive**, before
   `setState`: `if (page != _shown.value) setState(...)`
   (`session_page.dart`). On the phone an equal check costs ~1 µs a row
   and saves the whole build; an unequal one usually stops at the first
   field. Don't skip it on the theory that Flutter will notice nothing
   changed: it notices only after building.
3. **To make an unchanged part free, hand back the same widget object.**
   `const` where the widget is constant; otherwise keep the built widget
   with the data it was built from and return it while the data is the
   same. `Kept` (`gui/lib/ui/kept.dart`) does that for any part: give it
   the values the part reads as `inputs`. The session list has one around
   its frame, its scope bar and each row and header, the session page
   around its composer, the crop, storage and workdir pages around their
   lines and rows, chips and cards; `timeline_view.dart` keeps each row's
   widget by its row object. `updateChild` then skips the subtree.
4. **Don't let a covered page rebuild for nothing.** It is not painted,
   but each `setState` builds it in full. Have it tell Rust it is covered,
   so nothing is sent until it opens again (`SessionsIntent::Cover`,
   `SessionIntent::Cover`).
5. **Measure before and after**, with the phases and counts above: a
   change that cuts the elements built is real; one that only moves
   layout or paint moves the small part.

## Measuring a page

- Turn on `FlutterTimeline.debugCollectionEnabled` (profile or debug, not
  release), `FlutterTimeline.debugReset()` before the frame, and after it
  `FlutterTimeline.debugCollect().getAggregated('BUILD')` (and
  `'LAYOUT (root)'`, `'PAINT (root)'`). `duration` is in µs.
- To count what a frame built or painted, set `debugProfileBuildsEnabled`
  or `debugProfilePaintsEnabled` for one frame and count the blocks
  outside the phase names, minus the same frame's count with the flag off.
  The flags slow the frame: don't time those frames.
  `debugProfileLayoutsEnabled` is no count of layouts: `layout()` opens
  its block before it decides to skip.
- Time a frame's own work from its first frame callback to its post-frame
  callback, not the pump, which on a device waits for the vsync.
- Run on the device in profile with `semanticsEnabled: false`
  (`flutter drive --profile`); `flutter test` and debug builds are not
  measurements.
