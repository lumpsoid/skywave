import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/session/timeline_cost.dart';

/// Traces the frames that draw a new session screen, and those of a scroll,
/// on a device in profile mode, and prints where their UI-thread time goes:
/// `flutter drive --profile --no-dds -d <device> --driver=test_driver/integration_test.dart --target=integration_test/frame_trace_test.dart`
/// (the trace needs the VM service, which DDS holds).
///
/// Two passes per length. The first traces with no extra events and gives each
/// frame phase's time (BUILD, LAYOUT, PAINT, ...). The second adds an event
/// per widget built, render object laid out and painted, whose overhead makes
/// its times larger than the real ones: read it for counts and for the share
/// each type takes. Nothing is asserted about the times.
void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  for (final events in [16, 2000, 10000]) {
    // Semantics off, as in the app with no accessibility service running:
    // testWidgets turns it on, which adds its own pass to every frame.
    testWidgets(
      'the frames of a $events-event session page, traced',
      semanticsEnabled: false,
      (tester) async {
        final screens = await ProbeScreens.pump(tester, events);
        for (var i = 0; i < 4; i++) {
          await screens.next(tester);
        }
        const frames = 10;
        Future<Map<String, dynamic>> trace(ProbeSends sends) async {
          final timeline = await binding.traceTimeline(() async {
            for (var i = 0; i < frames; i++) {
              await screens.next(tester, sends: sends);
            }
          }, streams: const ['Dart', 'Embedder']);
          return timeline.toJson();
        }

        for (final sends in ProbeSends.values) {
          final title =
              'phases: events=$events rows=${screens.count} sends=${sends.name}';
          _report(title, await trace(sends), frames, by: _By.self);
        }

        debugProfileBuildsEnabled = true;
        debugProfileLayoutsEnabled = true;
        debugProfilePaintsEnabled = true;
        for (final sends in ProbeSends.values) {
          final title =
              'detail: events=$events rows=${screens.count} sends=${sends.name}';
          _report(title, await trace(sends), frames, by: _By.count);
        }
        debugProfileBuildsEnabled = false;
        debugProfileLayoutsEnabled = false;
        debugProfilePaintsEnabled = false;
      },
    );
  }

  testWidgets(
    'the frames of a scroll through 5000 rows, traced',
    semanticsEnabled: false,
    (tester) async {
      await pumpRows(tester, scrollRows(5000));
      final position = tester.state<ScrollableState>(listScrollable()).position;
      // As measureScroll scrolls: 400 px a frame, toward the oldest row.
      Future<void> scroll(int frames) async {
        for (var i = 0; i < frames; i++) {
          position.jumpTo(position.pixels + 400);
          await tester.pump();
        }
      }

      await scroll(5);
      const frames = 30;
      Future<Map<String, dynamic>> trace() async =>
          (await binding.traceTimeline(
            () => scroll(frames),
            streams: const ['Dart', 'Embedder'],
          )).toJson();

      _report('phases: scroll rows=5000', await trace(), frames, by: _By.self);
      debugProfileBuildsEnabled = true;
      debugProfileLayoutsEnabled = true;
      debugProfilePaintsEnabled = true;
      _report('detail: scroll rows=5000', await trace(), frames, by: _By.count);
      debugProfileBuildsEnabled = false;
      debugProfileLayoutsEnabled = false;
      debugProfilePaintsEnabled = false;
    },
  );
}

/// What [_report] ranks its events by.
enum _By { self, count }

/// One timed span on one thread.
class _Span {
  _Span(this.name, this.start);

  final String name;
  final int start;
  int child = 0;
}

/// Prints, per event name, how often it ran per frame, its total and its self
/// time (less the events nested in it) per frame: the top 40 by self time,
/// or every one by count ([by]).
///
/// [timeline] is the VM's timeline as JSON (`Timeline.toJson`).
void _report(
  String title,
  Map<String, dynamic> timeline,
  int frames, {
  required _By by,
}) {
  final events = [
    for (final event in timeline['traceEvents'] as List<dynamic>? ?? const [])
      event as Map<String, dynamic>,
  ];
  // Complete events become a begin and an end, so one stack walk handles both.
  final marks = <({int ts, bool begin, String name, Object? tid, int order})>[];
  var order = 0;
  for (final json in events) {
    final name = json['name'] as String? ?? '?';
    final ts = json['ts'] as int? ?? 0;
    final tid = json['tid'];
    switch (json['ph']) {
      case 'X':
        final dur = json['dur'] as int? ?? 0;
        marks
          ..add((ts: ts, begin: true, name: name, tid: tid, order: order++))
          ..add((
            ts: ts + dur,
            begin: false,
            name: name,
            tid: tid,
            order: order++,
          ));
      case 'B':
        marks.add((ts: ts, begin: true, name: name, tid: tid, order: order++));
      case 'E':
        marks.add((ts: ts, begin: false, name: name, tid: tid, order: order++));
    }
  }
  marks.sort((a, b) {
    final byTs = a.ts.compareTo(b.ts);
    if (byTs != 0) return byTs;
    // At one instant, ends before begins, so siblings don't nest.
    if (a.begin != b.begin) return a.begin ? 1 : -1;
    return a.order.compareTo(b.order);
  });
  final stacks = <Object?, List<_Span>>{};
  final count = <String, int>{};
  final total = <String, int>{};
  final self = <String, int>{};
  for (final mark in marks) {
    final stack = stacks.putIfAbsent(mark.tid, () => []);
    if (mark.begin) {
      stack.add(_Span(mark.name, mark.ts));
      continue;
    }
    if (stack.isEmpty) continue;
    final span = stack.removeLast();
    final dur = mark.ts - span.start;
    count.update(span.name, (n) => n + 1, ifAbsent: () => 1);
    total.update(span.name, (n) => n + dur, ifAbsent: () => dur);
    self.update(
      span.name,
      (n) => n + dur - span.child,
      ifAbsent: () => dur - span.child,
    );
    if (stack.isNotEmpty) stack.last.child += dur;
  }
  final names = self.keys.toList()
    ..sort(
      (a, b) => switch (by) {
        _By.self => self[b]!.compareTo(self[a]!),
        _By.count => count[b]!.compareTo(count[a]!),
      },
    );
  final lines = StringBuffer('frame trace $title frames=$frames\n');
  for (final name in names.take(by == _By.self ? 40 : names.length)) {
    lines.writeln(
      '  ${(count[name]! / frames).toStringAsFixed(1).padLeft(7)}x '
      'total=${(total[name]! / frames / 1000).toStringAsFixed(2).padLeft(7)}ms '
      'self=${(self[name]! / frames / 1000).toStringAsFixed(2).padLeft(7)}ms '
      '$name',
    );
  }
  debugPrint(lines.toString());
}
