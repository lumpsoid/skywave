import 'dart:typed_data';

import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';
import 'rows.dart';

/// Rust's side of the session page in the timeline tests: the rows it sends,
/// changed a row at a time, each change sent to the page at once. Changes made
/// before a frame are laid out together in it.
class RowsSent {
  RowsSent(this.session);

  final FakeSession session;

  /// The rows as last sent, oldest first.
  List<TimelineRow> get rows => session.rows;

  /// Where the row keyed [key] is, or -1.
  int indexOf(String key) => rows.indexWhere((row) => row.key == key);

  /// Sends the rows with [item] at [index], in place of a row with its key.
  void upsert(TimelineRow item, int index) => session.show(
    rows: [...rows.where((row) => row.key != item.key)]..insert(index, item),
  );

  /// Sends the rows without the one keyed [key].
  void remove(String key) =>
      session.show(rows: [...rows.where((row) => row.key != key)]);

  /// Sends [rows] in place of every row.
  void replace(List<TimelineRow> rows) => session.show(rows: rows);
}

Finder listScrollable() => find
    .descendant(of: find.byType(ListView), matching: find.byType(Scrollable))
    .first;

double scrolled(WidgetTester tester) =>
    tester.state<ScrollableState>(listScrollable()).position.pixels;

/// The row keyed `s:<n>`, showing `row <n>`, with [count] lines of detail
/// under it: tall with many, short with one. Its first text is the same
/// whatever its size, so `row <n>` measures where the row is.
TimelineRow detailed(int n, {int count = 40}) => anyRow(
  's:$n',
  RowKind.agentMessage,
  'row $n',
  sections: [
    lines([for (var i = 0; i < count; i++) 'line $i']),
  ],
);

/// Pumps the session page over [rows] at rest, not scrolled.
Future<RowsSent> pumpRows(WidgetTester tester, List<TimelineRow> rows) async {
  // The timeline as tall as a 600 px window left it before the tab row,
  // which these tests were measured with: the row's height is added back.
  tester.view
    ..physicalSize = const Size(400, 600 + viewTabsHeight)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  return RowsSent(await pumpSession(tester, sessionId: 's1', timeline: rows));
}

/// The agent message of the hub's session probe
/// (`gui/native/hub/examples/session_cost.rs`), as Rust renders its markdown.
const _probeMessage =
    'I read the module and the tests.\n\n'
    '- `store.rs` holds the queries\n- `rules.rs` decides\n\n'
    '```rust\nfn due(now: i64) -> bool {\n    now > 0\n}\n```\n\n'
    'Next I run the tests and fix what fails.';

MarkdownSpan _span(String text, {bool code = false}) => MarkdownSpan(
  text: text,
  bold: false,
  italic: false,
  code: code,
  strike: false,
);

MarkdownBlock _item(String name, String rest) => MarkdownBlock(
  kind: MarkdownKindParagraph(spans: [_span(name, code: true), _span(rest)]),
  depth: 1,
  quote: 0,
  marker: '•',
);

final _probeMarkdown = [
  MarkdownBlock(
    kind: MarkdownKindParagraph(
      spans: [_span('I read the module and the tests.')],
    ),
    depth: 0,
    quote: 0,
  ),
  _item('store.rs', ' holds the queries'),
  _item('rules.rs', ' decides'),
  const MarkdownBlock(
    kind: MarkdownKindCode(
      lang: 'rust',
      text: 'fn due(now: i64) -> bool {\n    now > 0\n}',
    ),
    depth: 0,
    quote: 0,
  ),
  MarkdownBlock(
    kind: MarkdownKindParagraph(
      spans: [_span('Next I run the tests and fix what fails.')],
    ),
    depth: 0,
    quote: 0,
  ),
];

/// The rows Rust sends for [events] events of the hub's session probe: a turn
/// every eight events, which the timeline shows as a folded row of its three
/// tool calls and two agent messages in markdown. 10,000 events are 3,750 rows
/// and about 1.7 MiB, as that probe measured.
List<TimelineRow> probeRows(int events) => [
  for (var i = 0; i < events * 3 ~/ 8; i++)
    i % 3 == 0
        ? anyRow(
            's:$i',
            RowKind.steps,
            [for (var c = 1; c < 6; c += 2) 'ran cargo test -p crate${i + c}']
                .join(', '),
            copy: false,
            expandable: true,
            stepsLabel: '3 steps',
          )
        : anyRow(
            's:$i',
            RowKind.agentMessage,
            _probeMessage,
            author: 'agent',
            markdown: _probeMarkdown,
            readable: true,
          ),
];

/// What [ProbeScreens.next] sends.
enum ProbeSends {
  /// The rows' patch, then the page, as the hub does.
  both,

  /// The rows' patch alone.
  rows,

  /// The same page again, alone.
  samePage,

  /// The page with its header's title changed, alone.
  changedPage,
}

/// The session page over the rows of the hub's session probe, sent a new
/// screen per event as the hub sends it.
class ProbeScreens {
  ProbeScreens._(this._sent, this._rows);

  /// Pumps the rows of [events] events of the hub's session probe.
  static Future<ProbeScreens> pump(WidgetTester tester, int events) async {
    final rows = probeRows(events);
    return ProbeScreens._(await pumpRows(tester, rows), rows);
  }

  final RowsSent _sent;
  final List<TimelineRow> _rows;

  /// The changes of the newest row sent so far.
  int step = 0;

  /// The changes of the page's title sent so far.
  int _titles = 0;

  int get count => _rows.length;

  /// Changes the newest row and sends what the hub sends for it: the rows'
  /// patch, then the rest of the page (D72), and pumps the frame that draws
  /// them. Times decoding the bytes, taking both (the listeners, up to their
  /// `setState`), and the frame's own work. [sends] picks one of the two
  /// signals alone, to tell their frames apart.
  Future<({int patchBytes, int pageBytes, int decode, int take, int draw})>
  next(WidgetTester tester, {ProbeSends sends = ProbeSends.both}) async {
    final withRows = switch (sends) {
      ProbeSends.both || ProbeSends.rows => true,
      ProbeSends.samePage || ProbeSends.changedPage => false,
    };
    final withPage = sends != ProbeSends.rows;
    if (withRows) {
      final n = count - 1;
      _sent.session.rows = [..._rows.take(n), row('s:$n', 'row $n · $step')];
      step++;
    }
    if (sends == ProbeSends.changedPage) {
      _sent.session.frame = frameWith(title: 'work · ${_titles++}');
    }
    final patch = withRows
        ? _sent.session.rowsUpdate()!.bincodeSerialize()
        : Uint8List(0);
    final page = withPage
        ? _sent.session.page().bincodeSerialize()
        : Uint8List(0);
    final decodeWatch = Stopwatch()..start();
    final rowsShown = withRows ? TimelineShown.bincodeDeserialize(patch) : null;
    final pageShown = withPage ? SessionShown.bincodeDeserialize(page) : null;
    decodeWatch.stop();
    final takeWatch = Stopwatch()..start();
    if (rowsShown != null) _sent.session.sendRows(rowsShown);
    if (pageShown != null) _sent.session.send(pageShown);
    takeWatch.stop();
    // The frame's own work: from its first callback to its last, both run on
    // the UI thread, so waiting for the vsync is left out.
    final drawWatch = Stopwatch();
    SchedulerBinding.instance
      ..scheduleFrameCallback((_) => drawWatch.start())
      ..addPostFrameCallback((_) => drawWatch.stop());
    await tester.pump();
    return (
      patchBytes: patch.length,
      pageBytes: page.length,
      decode: decodeWatch.elapsedMicroseconds,
      take: takeWatch.elapsedMicroseconds,
      draw: drawWatch.elapsedMicroseconds,
    );
  }
}

/// Pumps the rows of [events] events of the hub's session probe, then changes
/// the newest row 20 times, as the hub does once per event, and sends what the
/// hub sends for each: the rows' patch, then the rest of the page (D72). Times
/// each: decoding the bytes Rust sent, taking both (the listeners, up to their
/// `setState`), and the frame that draws them (build, layout and paint on the
/// UI thread). Prints the size of one patch and one page and a summary of the
/// three times. Nothing is asserted about the times: they depend on the
/// machine.
Future<void> measureDecodeAndDraw(WidgetTester tester, int events) async {
  final screens = await ProbeScreens.pump(tester, events);
  final count = screens.count;
  final decode = <int>[];
  final take = <int>[];
  final draw = <int>[];
  var patchBytes = 0;
  var pageBytes = 0;
  for (var step = 0; step < 20; step++) {
    final times = await screens.next(tester);
    patchBytes = times.patchBytes;
    pageBytes = times.pageBytes;
    decode.add(times.decode);
    take.add(times.take);
    draw.add(times.draw);
  }
  expect(
    find.text('row ${count - 1} · ${screens.step - 1}'),
    findsOneWidget,
    reason: 'the last screen was drawn',
  );

  // The first 2 are warm-up, dropped before the summary.
  String summary(List<int> micros) {
    final timed = micros.sublist(2)..sort();
    final mean = timed.reduce((a, b) => a + b) ~/ timed.length;
    final p50 = timed[(timed.length * 0.5).ceil() - 1];
    final p90 = timed[(timed.length * 0.9).ceil() - 1];
    return 'mean=$meanµs p50=$p50µs p90=$p90µs max=${timed.last}µs';
  }

  debugPrint(
    'decode and draw: events=$events rows=$count patch=${patchBytes}B '
    'page=${pageBytes}B screens=18 '
    '(2 warm-up dropped) decode ${summary(decode)}; take ${summary(take)}; '
    'draw ${summary(draw)}',
  );
}

/// [count] rows in the scrollbar test's mix: every third one tall, with 4 to
/// 10 lines of detail, the rest one line.
List<TimelineRow> scrollRows(int count) => [
  for (var i = 0; i < count; i++)
    i % 3 == 0 ? detailed(i, count: 4 + i % 7) : row('s:$i', 'row $i'),
];

/// Pumps [count] rows in the scrollbar test's mix, then scrolls them from the
/// newest end toward the oldest: 150 steps of [step] px, one frame each. Prints a
/// summary of the frame times, each two ways: the pump's wall time, which on a
/// device waits for the vsync, and the frame's own work on the UI thread. Then
/// times one call of the list's extent estimate. Nothing is asserted about the
/// times: they depend on the machine.
Future<void> measureScroll(
  WidgetTester tester,
  int count, {
  double step = 400,
}) async {
  await pumpRows(tester, scrollRows(count));
  final position = tester.state<ScrollableState>(listScrollable()).position;
  final start = scrolled(tester);
  final micros = <int>[];
  final work = <int>[];
  for (var frame = 0; frame < 150; frame++) {
    final watch = Stopwatch()..start();
    final workWatch = Stopwatch();
    SchedulerBinding.instance
      ..scheduleFrameCallback((_) => workWatch.start())
      ..addPostFrameCallback((_) => workWatch.stop());
    position.jumpTo(position.pixels + step);
    await tester.pump();
    watch.stop();
    micros.add(watch.elapsedMicroseconds);
    work.add(workWatch.elapsedMicroseconds);
  }
  expect(scrolled(tester), greaterThan(start), reason: 'the scroll moved');

  // The first 5 frames are warm-up, dropped before the percentiles.
  String summary(List<int> all) {
    final timed = all.sublist(5)..sort();
    int nearestRank(double p) => timed[(timed.length * p).ceil() - 1];
    final mean = timed.reduce((a, b) => a + b) ~/ timed.length;
    return 'mean=$meanµs p50=${nearestRank(0.5)}µs p90=${nearestRank(0.9)}µs '
        'max=${timed.last}µs';
  }

  debugPrint(
    'estimate cost: rows=$count step=${step.round()}px frames=${micros.length - 5} '
    '(5 warm-up dropped) pump ${summary(micros)}; work ${summary(work)}',
  );

  // The list's own delegate, whose estimate runs on every sliver layout, timed
  // alone: the frame times above cannot resolve it. The call is a viewport at
  // the newest end: rows 0 to 9 built, 1000 px of them, the rest estimated.
  // The ListView's childrenDelegate is the one its sliver lays out with. A
  // finder for the SliverList found nothing in the 500-row run, so it is not
  // used.
  final delegate = tester
      .widget<ListView>(find.byType(ListView))
      .childrenDelegate;
  double? estimate;
  for (var i = 0; i < 20; i++) {
    estimate = delegate.estimateMaxScrollOffset(0, 9, 0, 1000);
  }
  final callWatch = Stopwatch()..start();
  for (var i = 0; i < 1000; i++) {
    estimate = delegate.estimateMaxScrollOffset(0, 9, 0, 1000);
  }
  callWatch.stop();
  // Both passes ran, and the calls were not optimized away.
  expect(estimate, greaterThan(1000), reason: 'the estimate covered the rows');
  final perCall = callWatch.elapsedMicroseconds / 1000;
  debugPrint(
    'estimate call: rows=$count calls=1000 '
    'mean=${perCall.toStringAsFixed(1)}µs per call',
  );
}
