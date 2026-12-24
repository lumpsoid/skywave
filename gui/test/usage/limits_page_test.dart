import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/usage/limits_page.dart';

import '../fakes.dart';

const limits = UsageLimitsShownLimits(
  limits: LimitsView(
    statusLabel: 'Refreshing…',
    readLabel: 'Read 12 min ago',
    rows: [
      LimitRowView(
        label: 'Session',
        percentLabel: '75%',
        fillPercent: 75,
        warning: true,
        resetsLabel: 'resets in 2 h 13 min',
      ),
      LimitRowView(label: 'Weekly · Fable', warning: false),
    ],
  ),
);

void main() {
  late StreamController<UsageLimitsShown> shown;
  late ValueNotifier<int> epoch;
  late List<UsageLimitsIntent> sent;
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
      home: LimitsPage(
        channel: UsageLimitsChannel(
          shown: shown.stream,
          send: sent.add,
          epoch: epoch,
        ),
        link: silentLink(),
        onBack: () => opened.add('back'),
      ),
    ),
  );

  /// Shows the page with [next] on it, and drops the `Open` it sends.
  Future<void> pump(WidgetTester tester, UsageLimitsShown next) async {
    await place(tester);
    sent.clear();
    shown.add(next);
    await tester.pump();
  }

  testWidgets('it opens with the epoch, again when that changes, and closes '
      'its visit', (tester) async {
    await place(tester);
    final open = sent.single as UsageLimitsIntentOpen;
    expect(open.epoch, 3);

    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [
      open,
      UsageLimitsIntentOpen(epoch: 4, visit: open.visit),
      UsageLimitsIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('shows each limit with its bar, and refresh and back', (
    tester,
  ) async {
    await pump(tester, limits);
    for (final text in [
      'Refreshing…',
      'Read 12 min ago',
      'Session',
      '75%',
      'resets in 2 h 13 min',
      'Weekly · Fable',
      'use not reported',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    final bar = tester.widget<LinearProgressIndicator>(
      find.byType(LinearProgressIndicator),
    );
    expect(bar.value, 0.75);

    await tester.tap(find.byTooltip('Refresh'));
    expect(sent, const [UsageLimitsIntentRefresh()]);
    await tester.tap(find.byType(BackButton));
    expect(opened, ['back']);
  });

  testWidgets('with nothing to list the page says why', (tester) async {
    await pump(
      tester,
      const UsageLimitsShownLimits(
        limits: LimitsView(rows: [], emptyLabel: 'No usage limits read yet.'),
      ),
    );
    expect(find.text('No usage limits read yet.'), findsOneWidget);
    expect(find.byType(LinearProgressIndicator), findsNothing);
  });

  testWidgets('a failure shows over the limits until the next refresh', (
    tester,
  ) async {
    await pump(tester, limits);
    shown.add(const UsageLimitsShownFailed(message: 'No clock.'));
    await tester.pump();
    expect(find.text('No clock.'), findsOneWidget);
    expect(find.text('Session'), findsOneWidget);

    await tester.tap(find.byTooltip('Refresh'));
    await tester.pump();
    expect(find.text('No clock.'), findsNothing);
  });
}
