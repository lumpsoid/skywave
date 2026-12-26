import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/timeline_rows.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';
import 'rows.dart';

TimelineSearchView searchFor(String query) => TimelineSearchView(
  query: query,
  countLabel: '1 match',
  wrapped: false,
  hits: const [],
);

TimelineShownReset reset(
  int rev,
  List<TimelineRow> rows, {
  String sessionId = 's1',
  String? subagent,
  TimelineSearchView? search,
}) => TimelineShownReset(
  sessionId: sessionId,
  subagent: subagent,
  rev: rev,
  rows: rows,
  search: search,
);

TimelineShownPatch patch(
  int base,
  int rev,
  List<RowSplice> splices, {
  String sessionId = 's1',
  String? subagent,
  SearchChange search = const SearchChangeSame(),
}) => TimelineShownPatch(
  sessionId: sessionId,
  subagent: subagent,
  base: base,
  rev: rev,
  splices: splices,
  search: search,
);

List<String>? keysOf(TimelineRows held) => [
  for (final row in held.rows ?? const <TimelineRow>[]) row.key,
];

void main() {
  late StreamController<TimelineShown> rust;
  late int lost;
  late TimelineRows held;

  setUp(() {
    rust = StreamController<TimelineShown>.broadcast(sync: true);
    lost = 0;
    held = TimelineRows(
      shown: rust.stream,
      sessionId: 's1',
      subagent: null,
      onLost: () => lost++,
    );
  });

  tearDown(() {
    held.dispose();
    unawaited(rust.close());
  });

  test('a reset of its own view replaces what is held; another view\'s does '
      'not', () {
    expect(held.rows, isNull);
    rust
      ..add(reset(1, [row('a', 'a')], search: searchFor('a')))
      ..add(reset(1, [row('x', 'x')], subagent: 'call-1'))
      ..add(reset(1, [row('y', 'y')], sessionId: 's2'));
    expect(keysOf(held), ['a']);
    expect(held.search?.query, 'a');
  });

  test('a patch on the rev held applies its splices in order', () {
    rust.add(reset(1, [row('a', 'a'), row('b', 'b'), row('c', 'c')]));
    final before = held.rows;
    rust.add(
      patch(1, 2, [
        RowSplice(at: 1, removed: 1, inserted: [row('b', 'b2')]),
        RowSplice(at: 3, removed: 0, inserted: [row('d', 'd')]),
        const RowSplice(at: 0, removed: 1, inserted: []),
      ]),
    );
    expect(keysOf(held), ['b', 'c', 'd']);
    expect(held.row('b'), row('b', 'b2'));
    expect(before!.map((row) => row.key), ['a', 'b', 'c'], reason: 'kept');
    expect(lost, 0);
  });

  test('a patch opens, keeps and closes the search', () {
    rust
      ..add(reset(1, const []))
      ..add(
        patch(1, 2, const [], search: SearchChangeOpen(search: searchFor('q'))),
      );
    expect(held.search?.query, 'q');
    rust.add(
      patch(2, 3, [
        RowSplice(at: 0, removed: 0, inserted: [row('a', 'a')]),
      ]),
    );
    expect(held.search?.query, 'q');
    rust.add(patch(3, 4, const [], search: const SearchChangeClosed()));
    expect(held.search, isNull);
  });

  test('a patch on another rev asks once for a reset and takes no patch '
      'until it comes', () {
    rust
      ..add(reset(1, [row('a', 'a')]))
      ..add(
        patch(5, 6, [
          RowSplice(at: 1, removed: 0, inserted: [row('b', 'b')]),
        ]),
      )
      ..add(
        patch(6, 7, [
          RowSplice(at: 1, removed: 0, inserted: [row('c', 'c')]),
        ]),
      );
    expect(lost, 1);
    expect(keysOf(held), ['a']);
    rust.add(reset(8, [row('a', 'a'), row('b', 'b')]));
    expect(keysOf(held), ['a', 'b']);
  });

  test('a patch before the first reset is dropped, unasked', () {
    rust.add(
      patch(1, 2, [
        RowSplice(at: 0, removed: 0, inserted: [row('a', 'a')]),
      ]),
    );
    expect(held.rows, isNull);
    expect(lost, 0);
  });

  test('following another view drops the rows until its reset', () {
    rust.add(reset(1, [row('a', 'a')]));
    held.follow('s1', 'call-1');
    expect(held.rows, isNull);
    rust
      ..add(reset(2, [row('z', 'z')]))
      ..add(reset(3, [row('x', 'x')], subagent: 'call-1'));
    expect(keysOf(held), ['x']);
  });

  testWidgets('a page that lost a patch opens again and shows the reset', (
    tester,
  ) async {
    final session = await pumpSession(
      tester,
      sessionId: 's1',
      timeline: [row('s:1', 'first')],
    );
    final opens = session.sent.whereType<SessionIntentOpen>().length;

    session.sendRows(
      patch(99, 100, [
        RowSplice(at: 1, removed: 0, inserted: [row('s:2', 'lost')]),
      ]),
    );
    session.rows = [row('s:1', 'first'), row('s:2', 'second')];
    await tester.pumpAndSettle();

    expect(session.sent.whereType<SessionIntentOpen>().length, opens + 1);
    expect(find.text('lost'), findsNothing);
    expect(find.text('second'), findsOneWidget);
  });
}
