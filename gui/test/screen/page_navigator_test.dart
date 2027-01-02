import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/screen/screen_navigator.dart';
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/settings/settings_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

/// Back with something open over a page, on the page's own navigator.
void main() {
  late RouteStack routes;
  late List<String> platformAsked;

  /// The app on its session list.
  Future<void> open(WidgetTester tester) async {
    platformAsked = [];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      platformAsked.add(call.method);
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(routes: routes, channels: silentChannels()),
      ),
    );
    routes.start(StartPageView.sessionList);
    await tester.pumpAndSettle();
  }

  Future<void> openSettings(WidgetTester tester) async {
    routes.open(const SettingsRoute(), from: const SessionListRoute());
    await tester.pumpAndSettle();
  }

  void sheet(BuildContext page) => unawaited(
    showModalBottomSheet<void>(
      context: page,
      builder: (_) => const Text('over the page'),
    ),
  );
  void menu(BuildContext page) => unawaited(
    showMenu<void>(
      context: page,
      position: RelativeRect.fill,
      items: const [PopupMenuItem(child: Text('over the page'))],
    ),
  );
  final over = find.text('over the page');

  Future<void> show(
    WidgetTester tester,
    void Function(BuildContext page) opener, {
    required Type on,
  }) async {
    opener(tester.element(find.byType(on)));
    await tester.pumpAndSettle();
    expect(over, findsOneWidget);
  }

  Matcher leftApp() => contains('SystemNavigator.pop');

  for (final (name, opener) in [('sheet', sheet), ('menu', menu)]) {
    testWidgets('system back closes a $name over the bottom page, and only '
        'then leaves the app', (tester) async {
      await open(tester);
      await show(tester, opener, on: SessionListPage);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(over, findsNothing);
      expect(platformAsked, isNot(leftApp()));

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(platformAsked, leftApp());
    });

    testWidgets('system back closes a $name over a page, and only then the '
        'page', (tester) async {
      await open(tester);
      await openSettings(tester);
      await show(tester, opener, on: SettingsPage);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(over, findsNothing);
      expect(find.byType(SettingsPage), findsOneWidget);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(SettingsPage), findsNothing);
      expect(platformAsked, isNot(leftApp()));
    });
  }

  testWidgets('Escape closes a sheet, and not the page under it', (
    tester,
  ) async {
    await open(tester);
    await openSettings(tester);
    await show(tester, sheet, on: SettingsPage);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(over, findsNothing);
    expect(find.byType(SettingsPage), findsOneWidget);
  });

  testWidgets('a sheet gone with its page leaves back to the page under it', (
    tester,
  ) async {
    await open(tester);
    await openSettings(tester);
    await show(tester, sheet, on: SettingsPage);

    routes.drop(const SettingsRoute());
    await tester.pumpAndSettle();
    expect(over, findsNothing);
    expect(find.byType(SessionListPage), findsOneWidget);

    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(platformAsked, leftApp());
  });
}
