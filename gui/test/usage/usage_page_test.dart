import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/usage/usage_page.dart';

import '../fakes.dart';

UsageRowView row(String label, String cost, {bool archived = false}) =>
    UsageRowView(
      label: label,
      archived: archived,
      costLabel: cost,
      tokensLabel: '3.1k in · 812 out',
      turnsLabel: '2 turns',
    );

/// Two sessions over the last 7 days.
final week = UsageShownUsage(
  span: UsageSpanView.week,
  grouping: UsageGroupingView.session,
  total: row('Total', r'$1.27 + 1 unpriced'),
  rows: [
    row('fix the build', r'$1.27'),
    row('old work', 'cost unknown', archived: true),
  ],
  note: 'sessions deleted from this device do not.',
);

void main() {
  late StreamController<UsageShown> shown;
  late ValueNotifier<int> epoch;
  late List<UsageIntent> sent;
  late List<String> opened;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    opened = [];
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Future<void> place(WidgetTester tester) => tester.pumpWidget(
    MaterialApp(
      home: UsagePage(
        channel: UsageChannel(
          shown: shown.stream,
          send: sent.add,
          epoch: epoch,
        ),
        link: silentLink(),
        onBack: () => opened.add('back'),
        onLimits: () => opened.add('limits'),
      ),
    ),
  );

  /// Shows the page with [next] on it, and drops the `Open` it sends.
  Future<void> pump(WidgetTester tester, UsageShown next) async {
    await place(tester);
    sent.clear();
    shown.add(next);
    await tester.pump();
  }

  testWidgets('it opens with the epoch, again when that changes, and closes '
      'its visit', (tester) async {
    await place(tester);
    final open = sent.single as UsageIntentOpen;
    expect(open.epoch, 3);

    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [
      open,
      UsageIntentOpen(epoch: 4, visit: open.visit),
      UsageIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('shows the totals, and which span and grouping they are of', (
    tester,
  ) async {
    await pump(tester, week);
    for (final text in [
      'Total',
      r'$1.27 + 1 unpriced',
      'fix the build',
      'cost unknown',
      'sessions deleted from this device do not.',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    expect(find.textContaining('archived', findRichText: true), findsOneWidget);
    final picked = [
      for (final chip in tester.widgetList<ChoiceChip>(find.byType(ChoiceChip)))
        if (chip.selected) (chip.label as Text).data,
    ];
    expect(picked, ['7 days', 'By session']);
  });

  testWidgets('each chip sends its own pick', (tester) async {
    await pump(tester, week);
    await tester.tap(find.byKey(const Key('usage-span-all')));
    await tester.tap(find.byKey(const Key('usage-grouping-model')));
    expect(sent, const [
      UsageIntentPickSpan(span: UsageSpanView.all),
      UsageIntentPickGrouping(grouping: UsageGroupingView.model),
    ]);
  });

  testWidgets('an empty span says so', (tester) async {
    await pump(
      tester,
      UsageShownUsage(
        span: UsageSpanView.today,
        grouping: UsageGroupingView.day,
        total: row('Total', r'$0'),
        rows: const [],
        emptyLabel: 'No turn reported usage in this span.',
        note: '',
      ),
    );
    expect(find.text('No turn reported usage in this span.'), findsOneWidget);
  });

  testWidgets('a failure shows over the totals until the next pick', (
    tester,
  ) async {
    await pump(tester, week);
    shown.add(const UsageShownFailed(message: 'No clock.'));
    await tester.pump();
    expect(find.text('No clock.'), findsOneWidget);
    expect(find.text('fix the build'), findsOneWidget);

    await tester.tap(find.byKey(const Key('usage-span-all')));
    await tester.pump();
    expect(find.text('No clock.'), findsNothing);
  });

  testWidgets('its buttons go back and to the limits', (tester) async {
    await pump(tester, week);
    await tester.tap(find.byTooltip('Usage limits'));
    await tester.tap(find.byType(BackButton));
    expect(opened, ['limits', 'back']);
  });
}
