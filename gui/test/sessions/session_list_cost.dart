import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

/// The workdirs of the hub's session list probe
/// (`gui/native/hub/src/worker/session_list_cost.rs`), whose sessions it
/// spreads over them.
const _workdirs = 20;

/// Row [n] of the hub's probe: a session in `/srv/project<n % 20>` titled by
/// its first prompt, idle, with [unread] agent messages unread. Its id is a
/// UUID's length, as Rust's is.
SessionRowView _row(int n, {int unread = 1}) => SessionRowView(
  sessionId: '00000000-0000-4000-8000-${n.toString().padLeft(12, '0')}',
  title: 'Look at the failing sync test and fix the cause, not the test.',
  renameInitial: '',
  workdir: '/srv/project${n % _workdirs}',
  workdirName: 'project${n % _workdirs}',
  state: AgentState.idle,
  marksState: false,
  unread: unread,
  hasDraft: false,
  lastActivityLabel: 'just now',
  archived: false,
  delete: const DeleteOfferViewNone(),
  removable: false,
  worktreeRemoved: false,
);

/// The active list of the hub's probe at [sessions] sessions, by project:
/// the first row with [unread] agent messages unread, the last with [last].
SessionsShownList _list(int sessions, int unread, {int last = 1}) {
  final rows = [
    _row(0, unread: unread),
    for (var n = 1; n < sessions - 1; n++) _row(n),
    _row(sessions - 1, unread: last),
  ];
  final groups = <String, List<int>>{};
  for (final (at, row) in rows.indexed) {
    (groups[row.workdir!] ??= []).add(at);
  }
  return SessionsShownList(
    list: ListKindView.active,
    canGoBack: false,
    plain: false,
    rows: rows,
    groups: [
      for (final MapEntry(:key, :value) in groups.entries)
        SessionGroupView(key: key, name: key.split('/').last, rows: value),
    ],
    creating: const [],
    canCreate: true,
    marksArchived: false,
    nextSessionId: '00000000-0000-4000-8000-ffffffffffff',
  );
}

/// What each step of [measureListDecodeAndDraw] sends the page.
enum ListSends {
  /// The list with the first row's unread count one higher, as the hub
  /// sends it per agent message in that session.
  changed,

  /// An equal list, decoded afresh: a new object with the same content,
  /// taken by the page as it takes any list (`setState`).
  same,

  /// An equal list, compared with the last one (`==`, the bindings' deep
  /// equality) and dropped as equal, as a page that skips equal screens
  /// would.
  sameChecked,
}

/// The timeline blocks the framework names for its phases; every other
/// block is one per widget or render object, while a `debugProfile*` flag
/// is on.
const _phases = {
  'BUILD',
  'LAYOUT (root)',
  'LAYOUT',
  'PAINT (root)',
  'PAINT',
  'COMPOSITING',
  'FINALIZE TREE',
  'UPDATING COMPOSITING BITS (root)',
  'UPDATING COMPOSITING BITS',
};

/// One step's times, in µs: decoding the bytes, comparing them with the
/// last list (`==`), the page's listener up to its `setState`, the frame's
/// build, layout and paint phases (the framework's timeline blocks; a
/// lazily built row is built inside layout, so counted in both), and the
/// frame's whole UI-thread work.
typedef _Step = ({
  int decode,
  int equal,
  int take,
  int build,
  int layout,
  int paint,
  int frame,
});

/// Pumps the session list over the hub probe's list at [sessions] sessions,
/// then sends it 20 lists for each of [ListSends], one per frame. With
/// [covered], a page is pushed over the list first, as the session page is
/// while its agent works, and the list stays mounted under it.
///
/// Times each step ([_Step]) and prints a summary per kind of list, with the
/// elements the frame rebuilt and the render objects it painted, counted in
/// steps of their own with `debugProfileBuildsEnabled` and
/// `debugProfilePaintsEnabled` on (which slow the frame, so those steps are
/// not timed). Also times `==` on a list that differs only in its last row,
/// the slowest a changed list compares. Nothing is asserted about the times:
/// they depend on the machine.
Future<void> measureListDecodeAndDraw(
  WidgetTester tester,
  int sessions, {
  bool covered = false,
}) async {
  tester.view
    ..physicalSize = const Size(400, 800)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final shown = StreamController<SessionsShown>.broadcast(sync: true);
  final epoch = ValueNotifier(0);
  addTearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });
  final navigator = GlobalKey<NavigatorState>();
  await tester.pumpWidget(
    MaterialApp(
      navigatorKey: navigator,
      home: SessionListPage(
        link: silentLink(),
        channel: SessionsChannel(
          shown: shown.stream,
          send: (_) {},
          epoch: epoch,
        ),
        onBackInside: (_, {required active}) {},
        onOpenSession: (_) {},
        onSearch: () {},
        onSettings: () {},
        onWorktrees: () {},
      ),
    ),
  );
  var unread = 1;
  var last = _list(sessions, unread);
  shown.add(last);
  await tester.pumpAndSettle();
  if (covered) {
    unawaited(
      navigator.currentState!.push(
        MaterialPageRoute<void>(
          builder: (_) => const Scaffold(body: Text('the session page')),
        ),
      ),
    );
    await tester.pumpAndSettle();
  }
  FlutterTimeline.debugCollectionEnabled = true;
  addTearDown(() => FlutterTimeline.debugCollectionEnabled = false);

  /// Sends one list of [sends] and pumps its frame: its times, and the
  /// timeline blocks the frame left.
  Future<(_Step, int)> step(ListSends sends) async {
    if (sends == ListSends.changed) unread++;
    final bytes = _list(sessions, unread).bincodeSerialize();
    final decodeWatch = Stopwatch()..start();
    final list = SessionsShown.bincodeDeserialize(bytes) as SessionsShownList;
    decodeWatch.stop();
    final equalWatch = Stopwatch();
    var send = true;
    if (sends == ListSends.sameChecked) {
      equalWatch.start();
      send = list != last;
      equalWatch.stop();
      expect(send, isFalse, reason: 'an equal list compares equal');
    }
    FlutterTimeline.debugReset();
    final takeWatch = Stopwatch()..start();
    if (send) {
      shown.add(list);
      last = list;
    }
    takeWatch.stop();
    // The frame's own work: from its first callback to its last, both run on
    // the UI thread, so waiting for the vsync is left out.
    final frameWatch = Stopwatch();
    SchedulerBinding.instance
      ..scheduleFrameCallback((_) => frameWatch.start())
      ..addPostFrameCallback((_) => frameWatch.stop());
    await tester.pump();
    final timings = FlutterTimeline.debugCollect();
    int phase(String name) => timings.getAggregated(name).duration.round();
    return (
      (
        decode: decodeWatch.elapsedMicroseconds,
        equal: equalWatch.elapsedMicroseconds,
        take: takeWatch.elapsedMicroseconds,
        build: phase('BUILD'),
        layout: phase('LAYOUT (root)'),
        paint: phase('PAINT (root)'),
        frame: frameWatch.elapsedMicroseconds,
      ),
      timings.timedBlocks.where((b) => !_phases.contains(b.name)).length,
    );
  }

  /// The widgets or render objects one frame of [sends] names in the
  /// timeline while [flag] is set, beyond the blocks it names without.
  Future<int> counted(ListSends sends, void Function(bool on) flag) async {
    final (_, without) = await step(sends);
    flag(true);
    try {
      final (_, with_) = await step(sends);
      return with_ - without;
    } finally {
      flag(false);
    }
  }

  final where = covered ? 'covered' : 'on top';
  var bytes = 0;
  for (final sends in ListSends.values) {
    final steps = <_Step>[];
    for (var i = 0; i < 20; i++) {
      final (times, _) = await step(sends);
      steps.add(times);
    }
    bytes = last.bincodeSerialize().length;
    final built = await counted(sends, (on) => debugProfileBuildsEnabled = on);
    final painted = await counted(
      sends,
      (on) => debugProfilePaintsEnabled = on,
    );
    // The first 2 are warm-up, dropped before the summary.
    String summary(int Function(_Step) of) {
      final timed = steps.sublist(2).map(of).toList()..sort();
      final mean = timed.reduce((a, b) => a + b) ~/ timed.length;
      final p50 = timed[(timed.length * 0.5).ceil() - 1];
      final p90 = timed[(timed.length * 0.9).ceil() - 1];
      return 'p50=$p50 p90=$p90 mean=$mean max=${timed.last}';
    }

    debugPrint(
      'session list: sessions=$sessions $where ${sends.name} bytes=${bytes}B '
      'steps=18 (2 warm-up dropped), µs: decode ${summary((s) => s.decode)}; '
      'equal ${summary((s) => s.equal)}; take ${summary((s) => s.take)}; '
      'build ${summary((s) => s.build)}; layout ${summary((s) => s.layout)}; '
      'paint ${summary((s) => s.paint)}; frame ${summary((s) => s.frame)}; '
      'elements rebuilt $built, render objects painted $painted',
    );
  }

  // `==` on a list that differs only in its last row reads every row before
  // it, as an equal one does; one that differs in its first row stops there.
  final atEnd = <int>[];
  final atStart = <int>[];
  for (var i = 0; i < 20; i++) {
    final end = SessionsShown.bincodeDeserialize(
      _list(sessions, unread, last: 2).bincodeSerialize(),
    ) as SessionsShownList;
    final start = SessionsShown.bincodeDeserialize(
      _list(sessions, unread + 1).bincodeSerialize(),
    ) as SessionsShownList;
    final endWatch = Stopwatch()..start();
    final endDiffers = end != last;
    endWatch.stop();
    final startWatch = Stopwatch()..start();
    final startDiffers = start != last;
    startWatch.stop();
    expect(endDiffers && startDiffers, isTrue, reason: 'both lists differ');
    atEnd.add(endWatch.elapsedMicroseconds);
    atStart.add(startWatch.elapsedMicroseconds);
  }
  int p50(List<int> micros) =>
      (micros.sublist(2)..sort())[(micros.length - 2) ~/ 2];
  debugPrint(
    'session list: sessions=$sessions $where == on a list that differs: '
    'in its last row p50=${p50(atEnd)}µs, in its first row '
    'p50=${p50(atStart)}µs',
  );
}
