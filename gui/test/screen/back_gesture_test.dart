import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/screen/screen_navigator.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/settings/settings_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/workdir/workdir_page.dart';

import '../fakes.dart';

/// Android's back swipe (predictive back). Unlike the back button's
/// `handlePopRoute`, Flutter gives it to the route on top of the innermost
/// navigator, which pops its page without asking the app.
void main() {
  late RouteStack routes;
  late StreamController<SettingsShown> settings;
  late StreamController<WorkdirShown> workdir;
  late List<SessionsIntent> sessionsAsked;
  late List<WorkdirIntent> workdirAsked;

  setUp(() {
    routes = RouteStack();
    settings = StreamController.broadcast(sync: true);
    workdir = StreamController.broadcast(sync: true);
    sessionsAsked = [];
    workdirAsked = [];
  });
  tearDown(() {
    unawaited(settings.close());
    unawaited(workdir.close());
  });

  /// The app on its session list.
  Future<void> open(WidgetTester tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(
          routes: routes,
          channels: PageChannels(
            approvals: silentChannel(),
            crop: silentChannel(),
            link: silentChannel(),
            notifications: silentChannel(),
            pairing: silentChannel(),
            search: silentChannel(),
            serverAddresses: silentChannel(),
            session: silentChannel(),
            sessionInfo: silentChannel(),
            sessions: SessionsChannel(
              shown: const Stream.empty(),
              send: sessionsAsked.add,
              epoch: ValueNotifier(0),
            ),
            settings: SettingsChannel(
              shown: settings.stream,
              send: (_) {},
              epoch: ValueNotifier(0),
            ),
            storage: silentChannel(),
            timeline: const Stream.empty(),
            usage: silentChannel(),
            usageLimits: silentChannel(),
            workdir: WorkdirChannel(
              shown: workdir.stream,
              send: workdirAsked.add,
              epoch: ValueNotifier(0),
            ),
            workdirText: const Stream.empty(),
            worktrees: silentChannel(),
          ),
        ),
      ),
    );
    routes.start(StartPageView.sessionList);
    await tester.pumpAndSettle();
  }

  Future<void> openSettings(WidgetTester tester) async {
    await tester.tap(find.byTooltip('Settings'));
    await tester.pumpAndSettle();
    expect(find.byType(SettingsPage), findsOneWidget);
  }

  Future<void> send(
    WidgetTester tester,
    String method, [
    Map<String, Object?>? arguments,
  ]) async {
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      'flutter/backgesture',
      const StandardMethodCodec().encodeMethodCall(
        MethodCall(method, arguments),
      ),
      (_) {},
    );
    await tester.pump();
  }

  /// A swipe from the left edge, ended by [end].
  Future<void> swipe(
    WidgetTester tester, {
    String end = 'commitBackGesture',
  }) async {
    Map<String, Object?> at(double x, double progress) => {
      'touchOffset': [x, 300.0],
      'progress': progress,
      'swipeEdge': 0,
    };
    await send(tester, 'startBackGesture', at(5, 0));
    await send(tester, 'updateBackGestureProgress', at(100, 0.35));
    await send(tester, end);
    await tester.pumpAndSettle();
  }

  testWidgets('closes the page for good: it opens again, and does not come '
      'back under a session', (tester) async {
    await open(tester);
    await openSettings(tester);
    await swipe(tester);
    expect(find.byType(SettingsPage), findsNothing);
    expect(routes.routes, const [SessionListRoute()]);

    await openSettings(tester);
    await swipe(tester);

    routes.openSession('s1');
    await tester.pumpAndSettle();
    expect(find.byType(SessionPage), findsOneWidget);
    await swipe(tester);
    expect(find.byType(SessionListPage), findsOneWidget);
    expect(find.byType(SettingsPage, skipOffstage: false), findsNothing);
    expect(routes.routes, const [SessionListRoute()]);
  });

  testWidgets('tells the list under the page it is back on top', (
    tester,
  ) async {
    await open(tester);
    await openSettings(tester);
    expect(sessionsAsked.last, isA<SessionsIntentCover>());
    await swipe(tester);
    expect(sessionsAsked.last, isA<SessionsIntentOpen>());
  });

  testWidgets('let go early leaves the page open', (tester) async {
    await open(tester);
    await openSettings(tester);
    await swipe(tester, end: 'cancelBackGesture');
    expect(find.byType(SettingsPage), findsOneWidget);
    expect(routes.routes.last, const SettingsRoute());
  });

  testWidgets('closes a dialog, and not the page under it', (tester) async {
    await open(tester);
    await openSettings(tester);
    settings.add(settingsShown());
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(find.byKey(const Key('blob-policy')), 200);
    await tester.tap(find.byKey(const Key('blob-policy')));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsOneWidget);

    await swipe(tester);
    expect(find.byType(AlertDialog), findsNothing);
    expect(find.byType(SettingsPage), findsOneWidget);

    await swipe(tester);
    expect(find.byType(SettingsPage), findsNothing);
  });

  testWidgets('closes a sheet, and not the page under it', (tester) async {
    await open(tester);
    await openSettings(tester);
    unawaited(
      showModalBottomSheet<void>(
        context: tester.element(find.byType(SettingsPage)),
        builder: (_) => const Text('over the page'),
      ),
    );
    await tester.pumpAndSettle();

    await swipe(tester);
    expect(find.text('over the page'), findsNothing);
    expect(find.byType(SettingsPage), findsOneWidget);

    await swipe(tester);
    expect(find.byType(SettingsPage), findsNothing);
  });

  testWidgets('goes back inside the workdir page first', (tester) async {
    WorkdirShown at({required bool canGoBack}) => WorkdirShownWorkdir(
      workdir: WorkdirScreen(
        sessionId: 's1',
        title: 'fix the build',
        workdir: '/srv/work',
        pane: WorkdirPaneKind.changes,
        path: '',
        lastDir: '',
        header: '',
        fetchFailed: false,
        notes: const [],
        changes: const [],
        commits: const [],
        canGoUp: false,
        canGoBack: canGoBack,
        entries: const [],
        downloads: const [],
        pushes: const [],
      ),
    );
    await open(tester);
    routes
      ..openSession('s1')
      ..open(const WorkdirRoute('s1'), from: const SessionRoute('s1'));
    await tester.pumpAndSettle();
    workdir.add(at(canGoBack: true));
    await tester.pumpAndSettle();
    workdirAsked.clear();

    await swipe(tester);
    expect(find.byType(WorkdirPage), findsOneWidget);
    expect(workdirAsked, hasLength(1), reason: 'asked to go back inside');

    workdir.add(at(canGoBack: false));
    await tester.pumpAndSettle();
    await swipe(tester);
    expect(find.byType(WorkdirPage), findsNothing);
    expect(routes.routes.last, const SessionRoute('s1'));
  });
}
