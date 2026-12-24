import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/settings/server_addresses_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

ServerAddressesShownAddresses addresses({
  String current = 'srv:7443',
  List<String> others = const [],
  String? problem,
  int fieldRev = 0,
  String? forgotten,
}) => ServerAddressesShownAddresses(
  current: current,
  others: others,
  problem: problem,
  fieldRev: fieldRev,
  forgotten: forgotten,
);

void main() {
  late StreamController<ServerAddressesShown> shown;
  late ValueNotifier<int> epoch;
  late List<ServerAddressesIntent> sent;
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

  Future<void> place(WidgetTester tester, {AppBarLink? link}) =>
      tester.pumpWidget(
        MaterialApp(
          home: ServerAddressesPage(
            channel: ServerAddressesChannel(
              shown: shown.stream,
              send: sent.add,
              epoch: epoch,
            ),
            link: link ?? silentLink(),
            onBack: () => backs++,
          ),
        ),
      );

  Future<void> show(WidgetTester tester, ServerAddressesShown screen) async {
    shown.add(screen);
    await tester.pump();
  }

  /// Shows the page with [screen] on it, and drops the `Open` it sends.
  Future<void> pump(
    WidgetTester tester,
    ServerAddressesShownAddresses screen,
  ) async {
    await place(tester);
    sent.clear();
    await show(tester, screen);
  }

  final field = find.byKey(const Key('server-address-field'));
  final connect = find.byKey(const Key('connect-address'));
  String typed(WidgetTester tester) =>
      tester.widget<TextField>(field).controller!.text;

  testWidgets('it opens, opens again for a new hub, and closes', (
    tester,
  ) async {
    await place(tester);
    final visit = (sent.single as ServerAddressesIntentOpen).visit;
    epoch.value = 4;
    await tester.pumpWidget(const SizedBox());
    expect(sent, [
      ServerAddressesIntentOpen(epoch: 3, visit: visit),
      ServerAddressesIntentOpen(epoch: 4, visit: visit),
      ServerAddressesIntentClose(visit: visit),
    ]);
  });

  testWidgets('another address is a tap to switch to, or forgotten', (
    tester,
  ) async {
    await pump(tester, addresses(others: ['10.0.0.7:7443', 'vpn:7443']));
    expect(find.text('srv:7443'), findsOneWidget);
    expect(find.textContaining('kept here'), findsNothing);
    expect(find.text('Undo'), findsNothing);
    await tester.tap(find.text('vpn:7443'));
    await tester.tap(find.byKey(const Key('forget-address-10.0.0.7:7443')));
    await tester.tap(find.byType(BackButton));
    expect(sent, const [
      ServerAddressesIntentSwitch(address: 'vpn:7443'),
      ServerAddressesIntentForget(address: '10.0.0.7:7443'),
    ]);
    expect(backs, 1);
  });

  testWidgets('a forgotten address is named, with its undo', (tester) async {
    await pump(tester, addresses(forgotten: 'vpn:7443'));
    expect(find.text('Forgot vpn:7443'), findsOneWidget);
    await tester.tap(find.byKey(const Key('undo-forget')));
    expect(sent, const [ServerAddressesIntentUndoForget(address: 'vpn:7443')]);
  });

  testWidgets('the current address shows how the link stands', (tester) async {
    await pump(tester, addresses());
    expect(find.text('Not known yet'), findsOneWidget);
    expect(find.textContaining('kept here'), findsOneWidget);
    final online = link(LinkState.online, connectionLabel: 'Connected · 12 ms');
    await place(tester, link: silentLink(online));
    expect(find.text('Connected · 12 ms'), findsOneWidget);
  });

  testWidgets('a typed address leaves the field once Rust took it', (
    tester,
  ) async {
    await pump(tester, addresses(fieldRev: 5));
    await tester.enterText(field, ' vpn ');
    await tester.tap(connect);
    expect(sent, const [
      ServerAddressesIntentConnect(fieldRev: 5, address: ' vpn '),
    ]);

    // Refused: it says why, and the text stays to correct.
    await show(tester, addresses(fieldRev: 5, problem: 'Not an address.'));
    expect(find.text('Not an address.'), findsOneWidget);
    expect(typed(tester), ' vpn ');

    await show(tester, addresses(current: 'vpn:7443', fieldRev: 6));
    expect(find.text('Not an address.'), findsNothing);
    expect(typed(tester), isEmpty);
  });

  testWidgets('a hub that started again leaves what is typed', (tester) async {
    await pump(tester, addresses(fieldRev: 5));
    await tester.enterText(field, 'vp');
    epoch.value = 4;
    await show(tester, addresses());
    expect(typed(tester), 'vp');
  });

  testWidgets('a failure stays until the next intent', (tester) async {
    await pump(tester, addresses(others: ['vpn:7443']));
    await show(tester, const ServerAddressesShownFailed(message: 'Not saved.'));
    await show(tester, addresses(others: ['vpn:7443']));
    expect(find.text('Not saved.'), findsOneWidget);
    await tester.tap(find.text('vpn:7443'));
    await tester.pump();
    expect(find.text('Not saved.'), findsNothing);
  });
}
