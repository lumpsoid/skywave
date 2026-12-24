import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/settings/notifications_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

NotificationsShownSwitches switches({
  bool all = true,
  bool approvals = true,
  bool idle = true,
  bool shell = true,
}) => NotificationsShownSwitches(
  all: all,
  approvals: approvals,
  idle: idle,
  shell: shell,
  kindsEnabled: all,
);

void main() {
  late StreamController<NotificationsShown> shown;
  late ValueNotifier<int> epoch;
  late List<NotificationsIntent> sent;
  late int backs;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    backs = 0;
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Future<void> place(WidgetTester tester) => tester.pumpWidget(
    MaterialApp(
      home: NotificationsPage(
        channel: NotificationsChannel(
          shown: shown.stream,
          send: sent.add,
          epoch: epoch,
        ),
        onBack: () => backs++,
      ),
    ),
  );

  /// Shows the page with [next] on it, and drops the `Open` it sends.
  Future<void> pump(WidgetTester tester, NotificationsShown next) async {
    await place(tester);
    sent.clear();
    shown.add(next);
    await tester.pump();
  }

  SwitchListTile tile(WidgetTester tester, String key) =>
      tester.widget(find.byKey(Key(key)));

  testWidgets('it opens with the epoch, again when that changes, and closes '
      'its visit', (tester) async {
    await place(tester);
    final open = sent.single as NotificationsIntentOpen;
    expect(open.epoch, 3);
    expect(find.byType(SwitchListTile), findsNothing);

    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [
      open,
      NotificationsIntentOpen(epoch: 4, visit: open.visit),
      NotificationsIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('shows the four switches as Rust sent them', (tester) async {
    await pump(tester, switches(approvals: false, shell: false));
    expect(tile(tester, 'notify-all').value, isTrue);
    expect(tile(tester, 'notify-approvals').value, isFalse);
    expect(tile(tester, 'notify-idle').value, isTrue);
    expect(tile(tester, 'notify-shell').value, isFalse);
  });

  testWidgets('each tile turns its own switch', (tester) async {
    await pump(tester, switches(idle: false));
    for (final key in ['all', 'approvals', 'idle', 'shell']) {
      await tester.tap(find.byKey(Key('notify-$key')));
    }
    expect(sent, const [
      NotificationsIntentTurn(which: NotificationSwitchView.all, on: false),
      NotificationsIntentTurn(
        which: NotificationSwitchView.approvals,
        on: false,
      ),
      NotificationsIntentTurn(which: NotificationSwitchView.idle, on: true),
      NotificationsIntentTurn(which: NotificationSwitchView.shell, on: false),
    ]);
  });

  testWidgets('kinds that cannot be switched are disabled and keep their '
      'values', (tester) async {
    await pump(tester, switches(all: false, idle: false));
    for (final key in ['approvals', 'idle', 'shell']) {
      expect(tile(tester, 'notify-$key').onChanged, isNull);
    }
    expect(tile(tester, 'notify-approvals').value, isTrue);
    expect(tile(tester, 'notify-idle').value, isFalse);
    expect(tile(tester, 'notify-all').onChanged, isNotNull);
  });

  testWidgets('a failure shows over the switches until the next turn', (
    tester,
  ) async {
    await pump(tester, switches());
    shown.add(const NotificationsShownFailed(message: 'Not saved.'));
    await tester.pump();
    expect(find.text('Not saved.'), findsOneWidget);
    expect(tile(tester, 'notify-idle').value, isTrue);

    await tester.tap(find.byKey(const Key('notify-idle')));
    await tester.pump();
    expect(find.text('Not saved.'), findsNothing);
  });

  testWidgets('the back button calls onBack', (tester) async {
    await pump(tester, switches());
    await tester.tap(find.byType(BackButton));
    expect(backs, 1);
  });
}
