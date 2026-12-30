import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/link/link_page.dart';
import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/boot/startup_page.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/pairing/pairing_page.dart';
import 'package:skywave_gui/screen/repair_page.dart';
import 'package:skywave_gui/screen/screen_navigator.dart';
import 'package:skywave_gui/search/search_page.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/session/info_page.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/settings/notifications_page.dart';
import 'package:skywave_gui/settings/server_addresses_page.dart';
import 'package:skywave_gui/settings/settings_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/storage/storage_page.dart';
import 'package:skywave_gui/usage/limits_page.dart';
import 'package:skywave_gui/usage/usage_page.dart';
import 'package:skywave_gui/worktrees/worktrees_page.dart';

import '../fakes.dart';
import '../session/rows.dart';

const _revoked = RepairNoticeView(
  title: 'This device was revoked.',
  body: 'The server no longer accepts this device.',
  canRetry: false,
);

/// The session list on [kind], with one session.
SessionsShownList listOf(ListKindView kind) => SessionsShownList(
  plain: false,
  list: kind,
  canGoBack: kind != ListKindView.active,
  rows: const [
    SessionRowView(
      sessionId: 's1',
      title: 'fix the login',
      renameInitial: '',
      state: AgentState.idle,
      marksState: false,
      unread: 0,
      hasDraft: false,
      lastActivityLabel: '5 min ago',
      archived: false,
      delete: DeleteOfferViewNone(),
      removable: false,
      worktreeRemoved: false,
    ),
  ],
  groups: const [
    SessionGroupView(key: '', name: 'no directory', rows: [0]),
  ],
  creating: const [],
  canCreate: kind == ListKindView.active,
  marksArchived: kind == ListKindView.all,
  nextSessionId: 'n1',
);

void main() {
  testWidgets('the navigator starts on the page the boot names', (
    tester,
  ) async {
    final sessions = StreamController<SessionsShown>.broadcast(sync: true);
    addTearDown(sessions.close);
    final routes = RouteStack();
    final session = FakeSession(rows: [row('s:1', 'hello')]);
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
            workdir: silentChannel(),
            workdirText: const Stream.empty(),
            session: session.channel,
            timeline: session.timeline,
            sessionInfo: silentChannel(),
            sessions: SessionsChannel(
              shown: sessions.stream,
              send: (_) {},
              epoch: ValueNotifier(0),
            ),
            search: silentChannel(),
            serverAddresses: silentChannel(),
            settings: silentChannel(),
            storage: silentChannel(),
            usage: silentChannel(),
            usageLimits: silentChannel(),
            worktrees: silentChannel(),
          ),
        ),
      ),
    );
    expect(find.byType(StartupPage), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsNothing);

    routes.start(StartPageView.pairing);
    await tester.pumpAndSettle();
    expect(find.byType(PairingPage), findsOneWidget);
    expect(find.byType(BackButton), findsNothing);

    routes.paired();
    await tester.pumpAndSettle();
    expect(find.byType(PairingPage), findsNothing);
    expect(find.byType(SessionListPage), findsOneWidget);
    sessions.add(
      const SessionsShownList(
        plain: false,
        list: ListKindView.active,
        canGoBack: false,
        rows: [],
        groups: [],
        creating: [],
        emptyLabel: 'No sessions yet. Start one.',
        canCreate: true,
        marksArchived: false,
        nextSessionId: 'n1',
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('No sessions yet. Start one.'), findsOneWidget);

    // A session opens over the list.
    routes.openSession('s1');
    await tester.pumpAndSettle();
    expect(find.byType(SessionPage), findsOneWidget);
    expect(find.text('hello'), findsOneWidget);
    // The session view tells its page that it shows the newest row.
    expect(session.following, [
      const SessionIntentFollowing(sessionId: 's1', following: true),
    ]);
  });

  testWidgets('the screen leaves the top inset to the banner while it shows', (
    tester,
  ) async {
    final links = StreamController<LinkShown>.broadcast(sync: true);
    addTearDown(links.close);
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: MediaQuery(
          data: const MediaQueryData(padding: EdgeInsets.only(top: 24)),
          child: ScreenNavigator(
            routes: routes,
            channels: PageChannels(
              approvals: silentChannel(),
              crop: silentChannel(),
              link: LinkChannel(
                shown: links.stream,
                send: (_) {},
                epoch: ValueNotifier(0),
              ),
              notifications: silentChannel(),
              pairing: silentChannel(),
              workdir: silentChannel(),
              workdirText: const Stream.empty(),
              session: silentChannel(),
              timeline: const Stream.empty(),
              sessionInfo: silentChannel(),
              sessions: silentChannel(),
              search: silentChannel(),
              serverAddresses: silentChannel(),
              settings: silentChannel(),
              storage: silentChannel(),
              usage: silentChannel(),
              usageLimits: silentChannel(),
              worktrees: silentChannel(),
            ),
          ),
        ),
      ),
    );
    routes.start(StartPageView.sessionList);
    double screenTop() =>
        MediaQuery.paddingOf(tester.element(find.byType(SessionListPage))).top;

    links.add(link(LinkState.online));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('link-banner')), findsNothing);
    expect(screenTop(), 24, reason: 'no banner: the screen takes the inset');

    links.add(
      link(LinkState.online, banner: linkBanner(loggedOut: 'not logged in')),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('link-banner')), findsOneWidget);
    expect(screenTop(), 0, reason: 'the banner took it');
  });

  testWidgets('system back closes the page on top, and on the bottom page '
      'leaves the app', (tester) async {
    final left = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        left.add(call.method);
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(routes: routes, channels: silentChannels()),
      ),
    );
    routes.start(StartPageView.sessionList);
    routes.openSession('s1');
    await tester.pumpAndSettle();

    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.byType(SessionPage), findsNothing);
    expect(find.byType(SessionListPage), findsOneWidget);
    expect(left, isNot(contains('SystemNavigator.pop')));

    await tester.binding.handlePopRoute();
    await tester.pump();
    expect(left, contains('SystemNavigator.pop'));
    expect(find.byType(SessionListPage), findsOneWidget);
  });

  testWidgets('the re-pair notice covers the screen', (tester) async {
    final links = StreamController<LinkShown>.broadcast(sync: true);
    addTearDown(links.close);
    final linkSent = <LinkIntent>[];
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(
          routes: routes,
          channels: PageChannels(
            approvals: silentChannel(),
            crop: silentChannel(),
            link: LinkChannel(
              shown: links.stream,
              send: linkSent.add,
              epoch: ValueNotifier(0),
            ),
            notifications: silentChannel(),
            pairing: silentChannel(),
            workdir: silentChannel(),
            workdirText: const Stream.empty(),
            session: silentChannel(),
            timeline: const Stream.empty(),
            sessionInfo: silentChannel(),
            sessions: silentChannel(),
            search: silentChannel(),
            serverAddresses: silentChannel(),
            settings: silentChannel(),
            storage: silentChannel(),
            usage: silentChannel(),
            usageLimits: silentChannel(),
            worktrees: silentChannel(),
          ),
        ),
      ),
    );
    routes.start(StartPageView.sessionList);
    links.add(link(LinkState.repairNeeded, repair: _revoked));
    await tester.pumpAndSettle();
    expect(find.byType(RepairPage), findsOneWidget);
    expect(find.text('This device was revoked.'), findsOneWidget);
    expect(find.byType(SessionListPage), findsNothing);
    await tester.tap(find.text('Browse local data'));
    expect(linkSent.last, LinkIntentDismissRepair(title: _revoked.title));

    links.add(link(LinkState.repairNeeded));
    await tester.pumpAndSettle();
    expect(find.byType(RepairPage), findsNothing);
    expect(find.byType(SessionListPage), findsOneWidget);
  });

  testWidgets('a subagent\'s view is a page over its session\'s, which '
      'keeps the text typed in its composer', (tester) async {
    final session = FakeSession();
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(
          routes: routes,
          channels: silentChannels(
            session: session.channel,
            timeline: session.timeline,
          ),
        ),
      ),
    );
    routes.start(StartPageView.sessionList);
    routes.openSession('s1');
    await tester.pumpAndSettle();
    final main = tester.state(find.byType(SessionPage));
    await tester.enterText(find.byType(TextField), 'half a thought');
    expect(session.edits.last.text, 'half a thought');

    // Rust's composer stays at the `rev` the session opened with, so only a
    // page that stayed still has the text.
    session.shown = shownSubagent(subagentHeader('call-1'));
    const first = SubagentRoute('s1', 'call-1');
    routes.open(first, from: routes.routes.last);
    await tester.pumpAndSettle();
    expect(find.text('Explore sync'), findsOneWidget);
    expect(session.sent.whereType<SessionIntentOpen>().last.subagent, 'call-1');
    final top = tester.state(find.byType(SessionPage));
    expect(top, isNot(same(main)), reason: 'a page of its own');
    expect(
      find.byType(SessionPage, skipOffstage: false),
      findsNWidgets(2),
      reason: 'the session page stays under it',
    );

    // A subagent inside it is another page, over it.
    session.shown = shownSubagent(subagentHeader('call-2'));
    const inner = SubagentRoute('s1', 'call-2');
    routes.open(inner, from: first);
    await tester.pumpAndSettle();
    expect(tester.state(find.byType(SessionPage)), isNot(same(top)));

    // Back out of each: the page under opens again on its own view.
    session.shown = shownSubagent(subagentHeader('call-1'));
    routes.back(inner);
    await tester.pumpAndSettle();
    expect(tester.state(find.byType(SessionPage)), same(top));
    expect(session.sent.whereType<SessionIntentOpen>().last.subagent, 'call-1');

    session.sent.clear();
    session.shown = tabsWith();
    routes.back(first);
    await tester.pumpAndSettle();
    expect(tester.state(find.byType(SessionPage)), same(main));
    expect(find.byType(SessionPage, skipOffstage: false), findsOneWidget);
    expect(find.text('half a thought'), findsOneWidget);
    // Shown again, the page under says nothing of following: Rust dropped
    // the subagents' and kept what this one said last.
    expect(session.following, isEmpty);
  });

  testWidgets('a session gone from this device closes its pages, a '
      'subagent\'s and its info page too', (tester) async {
    final session = FakeSession();
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(
          routes: routes,
          channels: silentChannels(
            session: session.channel,
            timeline: session.timeline,
          ),
        ),
      ),
    );
    routes.start(StartPageView.sessionList);
    routes.openSession('s1');
    await tester.pumpAndSettle();
    session.shown = shownSubagent(subagentHeader('call-1'));
    const subagent = SubagentRoute('s1', 'call-1');
    routes.open(subagent, from: routes.routes.last);
    await tester.pumpAndSettle();
    expect(find.byType(SessionPage, skipOffstage: false), findsNWidgets(2));

    session.gone('s2');
    await tester.pumpAndSettle();
    expect(
      find.byType(SessionPage, skipOffstage: false),
      findsNWidgets(2),
      reason: 'another session\'s',
    );

    session.gone();
    await tester.pumpAndSettle();
    expect(find.byType(SessionPage, skipOffstage: false), findsNothing);
    expect(routes.routes.whereType<SessionRoute>(), isEmpty);
    expect(routes.routes.whereType<SubagentRoute>(), isEmpty);
    expect(find.byType(SessionListPage), findsOneWidget);
  });

  testWidgets('a subagent\'s view opened and closed leaves its session\'s page '
      'with live settings', (tester) async {
    final session = FakeSession();
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(
          routes: routes,
          channels: silentChannels(
            session: session.channel,
            timeline: session.timeline,
          ),
        ),
      ),
    );
    AgentSettingsView running(String label) =>
        askAgent.copyWith(pillLabel: label);
    routes.start(StartPageView.sessionList);
    routes.openSession('s1');
    await tester.pumpAndSettle();
    expect(find.text('ask · Sonnet · medium'), findsOneWidget);

    session.shown = shownSubagent(subagentHeader('call-1'));
    const subagent = SubagentRoute('s1', 'call-1');
    routes.open(subagent, from: routes.routes.last);
    await tester.pumpAndSettle();
    session.show(agent: running('plan · Sonnet · medium'));
    await tester.pumpAndSettle();
    expect(find.text('plan · Sonnet · medium'), findsOneWidget);

    session.sent.clear();
    session.shown = tabsWith();
    routes.back(subagent);
    await tester.pumpAndSettle();
    final [open, close] = session.sent;
    expect(open, isA<SessionIntentOpen>());
    expect(
      (close as SessionIntentClose).visit,
      lessThan((open as SessionIntentOpen).visit),
      reason: 'the late Close is of the page that went, not of this opening',
    );
    expect(find.text('plan · Sonnet · medium'), findsOneWidget);
    session.show(agent: running('ask · Opus · high'));
    await tester.pumpAndSettle();
    expect(find.text('ask · Opus · high'), findsOneWidget);
  });

  testWidgets('Escape goes back one route where there is one', (tester) async {
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(routes: routes, channels: silentChannels()),
      ),
    );
    routes.start(StartPageView.sessionList);
    routes.open(const SettingsRoute(), from: const SessionListRoute());
    routes.open(const SearchRoute(), from: const SettingsRoute());
    await tester.pumpAndSettle();

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byType(SearchPage), findsNothing);
    expect(find.byType(SettingsPage), findsOneWidget);
  });

  testWidgets('a held Escape goes back once', (tester) async {
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(routes: routes, channels: silentChannels()),
      ),
    );
    routes.start(StartPageView.sessionList);
    routes.open(const SettingsRoute(), from: const SessionListRoute());
    routes.open(const SearchRoute(), from: const SettingsRoute());
    await tester.pumpAndSettle();

    await tester.sendKeyDownEvent(LogicalKeyboardKey.escape);
    await tester.sendKeyRepeatEvent(LogicalKeyboardKey.escape);
    await tester.sendKeyRepeatEvent(LogicalKeyboardKey.escape);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byType(SearchPage), findsNothing);
    expect(find.byType(SettingsPage), findsOneWidget);
  });

  testWidgets('Escape does nothing where back would leave the app', (
    tester,
  ) async {
    final routes = RouteStack();
    await tester.pumpWidget(
      MaterialApp(
        home: ScreenNavigator(routes: routes, channels: silentChannels()),
      ),
    );
    routes.start(StartPageView.sessionList);
    await tester.pumpAndSettle();

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byType(SessionListPage), findsOneWidget);
  });

  group('the approvals page', () {
    late RouteStack routes;
    late StreamController<ApprovalsShown> shown;
    late List<ApprovalsIntent> asked;

    /// The approvals page over the list, or over [session]'s page on it,
    /// opened from the bell there, with an approval of `s1` and one of `s2`
    /// on it.
    Future<void> open(WidgetTester tester, {String? session}) async {
      routes = RouteStack();
      final links = StreamController<LinkShown>.broadcast(sync: true);
      addTearDown(links.close);
      shown = StreamController.broadcast(sync: true);
      addTearDown(shown.close);
      asked = [];
      await tester.pumpWidget(
        MaterialApp(
          home: ScreenNavigator(
            routes: routes,
            channels: PageChannels(
              approvals: ApprovalsChannel(
                shown: shown.stream,
                send: asked.add,
                epoch: ValueNotifier(0),
              ),
              crop: silentChannel(),
              link: LinkChannel(
                shown: links.stream,
                send: (_) {},
                epoch: ValueNotifier(0),
              ),
              notifications: silentChannel(),
              pairing: silentChannel(),
              workdir: silentChannel(),
              workdirText: const Stream.empty(),
              session: silentChannel(),
              timeline: const Stream.empty(),
              sessionInfo: silentChannel(),
              sessions: silentChannel(),
              search: silentChannel(),
              serverAddresses: silentChannel(),
              settings: silentChannel(),
              storage: silentChannel(),
              usage: silentChannel(),
              usageLimits: silentChannel(),
              worktrees: silentChannel(),
            ),
          ),
        ),
      );
      routes.start(StartPageView.sessionList);
      if (session != null) routes.openSession(session);
      links.add(
        link(
          LinkState.online,
          elsewhere: const ApprovalsElsewhereView(
            count: 2,
            label: '2 approvals elsewhere',
            nextSessionId: 's2',
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('approvals-elsewhere')));
      await tester.pumpAndSettle();
      expect(find.byType(ApprovalsPage), findsOneWidget);
      expect(asked.single, isA<ApprovalsIntentOpen>());
      shown.add(
        const ApprovalsShownList(
          items: [
            WaitingApprovalView(
              sessionId: 's1',
              sessionTitle: 'work',
              approvalId: 'a1',
              ask: ApprovalAskInSession(note: 'a question'),
            ),
            WaitingApprovalView(
              sessionId: 's2',
              sessionTitle: 'docs',
              approvalId: 'a2',
              ask: ApprovalAskInSession(note: 'another question'),
            ),
          ],
        ),
      );
      await tester.pumpAndSettle();
    }

    testWidgets('opens from the bell over a session, which stays, and closes '
        'on Escape without Rust', (tester) async {
      await open(tester, session: 's1');
      expect(find.byType(SessionPage, skipOffstage: false), findsOneWidget);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.byType(ApprovalsPage), findsNothing);
      expect(find.byType(SessionPage), findsOneWidget);
      expect(asked.last, isA<ApprovalsIntentClose>());
    });

    testWidgets('gives way to the session under it, opened from it', (
      tester,
    ) async {
      await open(tester, session: 's1');
      final session = tester.state(
        find.byType(SessionPage, skipOffstage: false),
      );
      await tester.tap(find.byKey(const Key('approvals-open-a1')));
      await tester.pumpAndSettle();
      expect(find.byType(ApprovalsPage), findsNothing);
      expect(tester.state(find.byType(SessionPage)), same(session));
    });

    testWidgets('stays under another session opened from it, and back returns '
        'to it as it was', (tester) async {
      await open(tester);
      final page = tester.state(find.byType(ApprovalsPage));
      await tester.tap(find.byKey(const Key('approvals-open-a2')));
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsOneWidget);
      expect(find.byType(ApprovalsPage), findsNothing);
      expect(routes.routes.last, const SessionRoute('s2'));

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsNothing);
      expect(tester.state(find.byType(ApprovalsPage)), same(page));
      expect(find.text('docs'), findsOneWidget);
      expect(asked, hasLength(1), reason: 'it was never closed');
    });
  });

  group('the pairing page', () {
    late RouteStack routes;
    late StreamController<LinkShown> links;
    late StreamController<PairingShown> shown;
    late List<PairingIntent> asked;

    Future<void> pump(WidgetTester tester, StartPageView start) async {
      routes = RouteStack();
      links = StreamController.broadcast(sync: true);
      addTearDown(links.close);
      shown = StreamController.broadcast(sync: true);
      addTearDown(shown.close);
      asked = [];
      await tester.pumpWidget(
        MaterialApp(
          home: ScreenNavigator(
            routes: routes,
            channels: PageChannels(
              approvals: silentChannel(),
              crop: silentChannel(),
              link: LinkChannel(
                shown: links.stream,
                send: (_) {},
                epoch: ValueNotifier(0),
              ),
              notifications: silentChannel(),
              pairing: PairingChannel(
                shown: shown.stream,
                send: asked.add,
                epoch: ValueNotifier(0),
              ),
              workdir: silentChannel(),
              workdirText: const Stream.empty(),
              session: silentChannel(),
              timeline: const Stream.empty(),
              sessionInfo: silentChannel(),
              sessions: silentChannel(),
              search: silentChannel(),
              serverAddresses: silentChannel(),
              settings: silentChannel(),
              storage: silentChannel(),
              usage: silentChannel(),
              usageLimits: silentChannel(),
              worktrees: silentChannel(),
            ),
          ),
        ),
      );
      routes.start(start);
      await tester.pumpAndSettle();
    }

    /// The re-pair notice over the list, and Re-pair tapped on it.
    Future<void> openFromNotice(WidgetTester tester) async {
      await pump(tester, StartPageView.sessionList);
      links.add(link(LinkState.repairNeeded, repair: _revoked));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Re-pair'));
      await tester.pumpAndSettle();
      expect(find.byType(PairingPage), findsOneWidget);
      expect(find.byType(RepairPage), findsNothing);
      expect(asked.single, isA<PairingIntentOpen>());
    }

    testWidgets('opens from the notice, and back brings the notice again', (
      tester,
    ) async {
      await openFromNotice(tester);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(PairingPage), findsNothing);
      expect(find.byType(RepairPage), findsOneWidget);
      expect(asked.last, isA<PairingIntentClose>());
    });

    testWidgets('a device never paired starts on it, without back, and the '
        'list takes its place once paired', (tester) async {
      await pump(tester, StartPageView.pairing);
      expect(find.byType(PairingPage), findsOneWidget);
      expect(find.byType(BackButton), findsNothing);
      shown.add(const PairingShownPaired());
      await tester.pumpAndSettle();
      expect(find.byType(PairingPage), findsNothing);
      expect(find.byType(SessionListPage), findsOneWidget);
    });

    testWidgets('goes once the device paired', (tester) async {
      await openFromNotice(tester);
      links.add(link(LinkState.online));
      shown.add(const PairingShownPaired());
      await tester.pumpAndSettle();
      expect(find.byType(PairingPage), findsNothing);
      expect(find.byType(SessionListPage), findsOneWidget);
    });

    testWidgets('gives way to a session, which the notice covers', (
      tester,
    ) async {
      await openFromNotice(tester);
      // A notification tapped meanwhile.
      routes.openSession('s1');
      await tester.pumpAndSettle();
      expect(find.byType(RepairPage), findsOneWidget);
      // Opened again, there is still one of it.
      await tester.tap(find.text('Re-pair'));
      await tester.pumpAndSettle();
      expect(find.byType(PairingPage, skipOffstage: false), findsOneWidget);
    });
  });

  group('the session list', () {
    late RouteStack routes;
    late StreamController<SessionsShown> shown;
    late List<SessionsIntent> asked;

    /// The session list on its active tab, with the session `s1` on it.
    Future<void> open(WidgetTester tester) async {
      routes = RouteStack();
      shown = StreamController.broadcast(sync: true);
      addTearDown(shown.close);
      asked = [];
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
              workdir: silentChannel(),
              workdirText: const Stream.empty(),
              session: silentChannel(),
              timeline: const Stream.empty(),
              sessionInfo: silentChannel(),
              sessions: SessionsChannel(
                shown: shown.stream,
                send: asked.add,
                epoch: ValueNotifier(0),
              ),
              search: silentChannel(),
              serverAddresses: silentChannel(),
              settings: silentChannel(),
              storage: silentChannel(),
              usage: silentChannel(),
              usageLimits: silentChannel(),
              worktrees: silentChannel(),
            ),
          ),
        ),
      );
      routes.start(StartPageView.sessionList);
      await tester.pumpAndSettle();
      expect(asked.single, isA<SessionsIntentOpen>());
      asked.clear();
      shown.add(listOf(ListKindView.active));
      await tester.pumpAndSettle();
    }

    testWidgets('stays under a session, covered, and back returns to it as it '
        'was and asks for the list again', (tester) async {
      await open(tester);
      final page = tester.state(find.byType(SessionListPage));
      await tester.tap(find.text('fix the login'));
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsOneWidget);
      expect(find.byType(SessionListPage), findsNothing);
      expect(
        tester.state(find.byType(SessionListPage, skipOffstage: false)),
        same(page),
      );
      final visit = (asked.single as SessionsIntentCover).visit;
      asked.clear();

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsNothing);
      expect(tester.state(find.byType(SessionListPage)), same(page));
      expect(find.text('fix the login'), findsOneWidget);
      expect((asked.single as SessionsIntentOpen).visit, visit);
    });

    testWidgets('back on another tab asks Rust for the active one first', (
      tester,
    ) async {
      await open(tester);
      await tester.tap(find.text('Archived'));
      expect(asked, [const SessionsIntentShow(list: ListKindView.archived)]);
      shown.add(listOf(ListKindView.archived));
      await tester.pumpAndSettle();

      asked.clear();
      expect(await tester.binding.handlePopRoute(), isTrue);
      await tester.pumpAndSettle();
      expect(find.byType(SessionListPage), findsOneWidget);
      expect(asked, [const SessionsIntentBack()]);
      expect(routes.goesBackInside(const SessionListRoute()), isTrue);

      shown.add(listOf(ListKindView.active));
      await tester.pumpAndSettle();
      expect(routes.goesBackInside(const SessionListRoute()), isFalse);
    });
  });

  group('the settings page', () {
    late RouteStack routes;
    late StreamController<SettingsShown> shown;
    late StreamController<StorageShown> stored;
    late List<SettingsIntent> asked;
    late List<StorageIntent> askedStorage;

    /// The session list, with Settings opened from its app bar.
    Future<void> open(WidgetTester tester) async {
      // Tall enough that every tile is built.
      tester.view
        ..physicalSize = const Size(800, 2000)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      routes = RouteStack();
      shown = StreamController.broadcast(sync: true);
      addTearDown(shown.close);
      stored = StreamController.broadcast(sync: true);
      addTearDown(stored.close);
      asked = [];
      askedStorage = [];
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
              workdir: silentChannel(),
              workdirText: const Stream.empty(),
              session: silentChannel(),
              timeline: const Stream.empty(),
              sessionInfo: silentChannel(),
              sessions: silentChannel(),
              search: silentChannel(),
              serverAddresses: silentChannel(),
              settings: SettingsChannel(
                shown: shown.stream,
                send: asked.add,
                epoch: ValueNotifier(0),
              ),
              storage: StorageChannel(
                shown: stored.stream,
                send: askedStorage.add,
                epoch: ValueNotifier(0),
              ),
              usage: silentChannel(),
              usageLimits: silentChannel(),
              worktrees: silentChannel(),
            ),
          ),
        ),
      );
      routes.start(StartPageView.sessionList);
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('Settings'));
      await tester.pumpAndSettle();
      expect(find.byType(SettingsPage), findsOneWidget);
      expect(asked.single, isA<SettingsIntentOpen>());
      shown.add(settingsShown());
      await tester.pumpAndSettle();
    }

    Future<void> openNotifications(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('notifications')));
      await tester.pumpAndSettle();
      expect(find.byType(NotificationsPage), findsOneWidget);
      expect(
        find.byType(SettingsPage, skipOffstage: false),
        findsOneWidget,
        reason: 'settings stays under it',
      );
    }

    void expectBackOnSettings() {
      expect(find.byType(SettingsPage), findsOneWidget);
      expect(asked, hasLength(1), reason: 'it was never closed');
    }

    final closers = <String, Future<void> Function(WidgetTester)>{
      'system back': (tester) => tester.binding.handlePopRoute(),
      'its back button': (tester) => tester.tap(find.byType(BackButton)),
      'Escape': (tester) => tester.sendKeyEvent(LogicalKeyboardKey.escape),
    };
    for (final MapEntry(key: name, value: close) in closers.entries) {
      testWidgets('closes on $name, without Rust', (tester) async {
        await open(tester);
        await close(tester);
        await tester.pumpAndSettle();
        expect(find.byType(SettingsPage), findsNothing);
        expect(find.byType(SessionListPage), findsOneWidget);
        expect(asked.last, isA<SettingsIntentClose>());
      });

      testWidgets('shows again once $name closes the notifications page over '
          'it', (tester) async {
        await open(tester);
        await openNotifications(tester);
        await close(tester);
        await tester.pumpAndSettle();
        expect(find.byType(NotificationsPage), findsNothing);
        expectBackOnSettings();
      });
    }

    testWidgets('sent again keeps the notifications page over it; opened '
        'again, it shows itself', (tester) async {
      await open(tester);
      await openNotifications(tester);
      // As after a switch changes, and as the list is after a sync.
      shown.add(settingsShown(notificationsLabel: 'Some off'));
      routes.start(StartPageView.sessionList);
      await tester.pumpAndSettle();
      expect(find.byType(NotificationsPage), findsOneWidget);

      for (final page in [NotificationsPage, SettingsPage]) {
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
        expect(find.byType(page), findsNothing);
      }
      await tester.tap(find.byTooltip('Settings'));
      await tester.pumpAndSettle();
      expect(find.byType(NotificationsPage), findsNothing);
      expect(find.byType(SettingsPage), findsOneWidget);
    });

    testWidgets('opens the pairing page over it, asking nothing, and Escape '
        'closes that', (tester) async {
      await open(tester);
      await tester.tap(find.byKey(const Key('re-pair')));
      await tester.pumpAndSettle();
      expect(find.byType(PairingPage), findsOneWidget);

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(find.byType(PairingPage), findsNothing);
      expectBackOnSettings();
    });

    testWidgets('stays under the server addresses opened from it, without '
        'Rust', (tester) async {
      await open(tester);
      shown.add(
        settingsShown(server: 'srv:7443', serverAddresses: '1 other address'),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('server-addresses')));
      await tester.pumpAndSettle();
      expect(find.byType(ServerAddressesPage), findsOneWidget);
      expect(find.byType(SettingsPage), findsNothing);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(ServerAddressesPage), findsNothing);
      expectBackOnSettings();
    });

    testWidgets('stays under usage opened from it, and usage under its '
        'limits, without Rust', (tester) async {
      await open(tester);
      await tester.ensureVisible(find.byKey(const Key('usage')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('usage')));
      await tester.pumpAndSettle();
      expect(find.byType(UsagePage), findsOneWidget);
      expect(find.byType(SettingsPage), findsNothing);
      await tester.tap(find.byTooltip('Usage limits'));
      await tester.pumpAndSettle();
      expect(find.byType(LimitsPage), findsOneWidget);
      expect(find.byType(UsagePage), findsNothing);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(LimitsPage), findsNothing);
      expect(find.byType(UsagePage), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(UsagePage), findsNothing);
      expectBackOnSettings();
    });

    /// Storage opened from Settings, with [rows] on it.
    Future<void> openStorage(
      WidgetTester tester, {
      StorageGroupingView grouping = StorageGroupingView.sessions,
      List<StorageRowView> rows = const [],
    }) async {
      await open(tester);
      await tester.ensureVisible(find.byKey(const Key('storage')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('storage')));
      await tester.pumpAndSettle();
      expect(find.byType(StoragePage), findsOneWidget);
      expect(find.byType(SettingsPage), findsNothing);
      expect(askedStorage.single, isA<StorageIntentOpen>());
      stored.add(StorageShownStorage(grouping: grouping, rows: rows));
      await tester.pumpAndSettle();
    }

    testWidgets('stays under storage opened from it, and back returns to it as '
        'it was, without Rust', (tester) async {
      await openStorage(tester);
      final page = tester.state(find.byType(SettingsPage, skipOffstage: false));

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(StoragePage), findsNothing);
      expect(askedStorage.last, isA<StorageIntentClose>());
      expect(tester.state(find.byType(SettingsPage)), same(page));
      expectBackOnSettings();
    });

    testWidgets('a session opened from storage goes over it, and back returns '
        'to storage as it was', (tester) async {
      await openStorage(
        tester,
        rows: const [
          StorageRowView(
            label: 'fix the build',
            detail: '',
            size: '4.0 KiB',
            session: StorageSessionView(
              sessionId: 's1',
              opens: true,
              ticked: false,
            ),
          ),
        ],
      );
      final page = tester.state(find.byType(StoragePage));
      await tester.tap(find.text('fix the build'));
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsOneWidget);
      expect(find.byType(StoragePage), findsNothing);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsNothing);
      expect(tester.state(find.byType(StoragePage)), same(page));
      expect(find.text('fix the build'), findsOneWidget);
      expect(askedStorage, hasLength(1), reason: 'it was never closed');
    });

    testWidgets('crop on a storage row opens the crop page on its blob', (
      tester,
    ) async {
      await openStorage(
        tester,
        grouping: StorageGroupingView.blobs,
        rows: const [
          StorageRowView(
            label: 'fix the build',
            detail: 'tool output · event 7',
            size: '4.0 KiB',
            target: BlobTargetView(
              blobId: 'b1',
              canCrop: true,
              title: 'fix the build · tool output',
            ),
          ),
        ],
      );
      await tester.tap(find.byKey(const Key('blob-menu-b1')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('blob-crop')));
      await tester.pumpAndSettle();
      final page = tester.widget<CropPage>(find.byType(CropPage));
      expect((page.blobId, page.title), ('b1', 'fix the build · tool output'));

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(CropPage), findsNothing);
      expect(find.byType(StoragePage), findsOneWidget);
    });
  });

  group('the worktrees page', () {
    late RouteStack routes;
    late StreamController<LinkShown> links;
    late StreamController<WorktreesShown> shown;
    late List<WorktreesIntent> asked;

    Widget app() => MaterialApp(
      home: ScreenNavigator(
        routes: routes,
        channels: PageChannels(
          approvals: silentChannel(),
          crop: silentChannel(),
          link: LinkChannel(
            shown: links.stream,
            send: (_) {},
            epoch: ValueNotifier(0),
          ),
          notifications: silentChannel(),
          pairing: silentChannel(),
          workdir: silentChannel(),
          workdirText: const Stream.empty(),
          session: silentChannel(),
          timeline: const Stream.empty(),
          sessionInfo: silentChannel(),
          sessions: silentChannel(),
          search: silentChannel(),
          serverAddresses: silentChannel(),
          settings: silentChannel(),
          storage: silentChannel(),
          usage: silentChannel(),
          usageLimits: silentChannel(),
          worktrees: WorktreesChannel(
            shown: shown.stream,
            send: asked.add,
            epoch: ValueNotifier(0),
          ),
        ),
      ),
    );

    /// The session list, with the worktrees page opened from its app bar.
    Future<void> open(WidgetTester tester) async {
      routes = RouteStack();
      links = StreamController.broadcast(sync: true);
      addTearDown(links.close);
      shown = StreamController.broadcast(sync: true);
      addTearDown(shown.close);
      asked = [];
      await tester.pumpWidget(app());
      routes.start(StartPageView.sessionList);
      await tester.pumpAndSettle();
      expect(find.byType(WorktreesPage), findsNothing);
      await tester.tap(find.byTooltip('Worktrees'));
      await tester.pumpAndSettle();
      expect(find.byType(WorktreesPage), findsOneWidget);
      expect(asked.single, isA<WorktreesIntentOpen>());
    }

    void expectClosedOnTheList() {
      expect(find.byType(WorktreesPage), findsNothing);
      expect(find.byType(SessionListPage), findsOneWidget);
      expect(asked.last, isA<WorktreesIntentClose>());
    }

    testWidgets('opens over the session list, which stays', (tester) async {
      await open(tester);
      expect(find.byType(SessionListPage, skipOffstage: false), findsOneWidget);
      // The list sent again keeps the page open.
      routes.start(StartPageView.sessionList);
      await tester.pumpAndSettle();
      expect(find.byType(WorktreesPage), findsOneWidget);
      expect(asked, hasLength(1));
    });

    testWidgets('closes on system back', (tester) async {
      await open(tester);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expectClosedOnTheList();
    });

    testWidgets('closes on its back button', (tester) async {
      await open(tester);
      await tester.tap(find.byType(BackButton));
      await tester.pumpAndSettle();
      expectClosedOnTheList();
    });

    testWidgets('closes on Escape', (tester) async {
      await open(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expectClosedOnTheList();
    });

    /// Taps the session of a worktree, which opens over the page.
    Future<void> openSession(WidgetTester tester) async {
      shown.add(
        const WorktreesShownList(
          repos: [
            WorktreeRepoView(
              repo: '/srv/app',
              worktrees: [
                WorktreeView(
                  path: '/srv/app-fix',
                  branch: 'fix-login',
                  tags: [],
                  sessions: [
                    WorktreeSessionView(sessionId: 's1', title: 'work'),
                  ],
                  archived: [],
                ),
              ],
            ),
          ],
        ),
      );
      await tester.pump();
      await tester.tap(find.byKey(const Key('worktree-session-s1')));
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsOneWidget);
      expect(find.byType(WorktreesPage), findsNothing);
    }

    testWidgets('stays under a session opened from it, and back returns to it '
        'as it was', (tester) async {
      await open(tester);
      final page = tester.state(find.byType(WorktreesPage));
      await openSession(tester);

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsNothing);
      expect(tester.state(find.byType(WorktreesPage)), same(page));
      expect(find.text('fix-login'), findsOneWidget);
      expect(asked, hasLength(1), reason: 'it was never closed');

      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expectClosedOnTheList();
    });

    testWidgets('gives way to the session of a tapped notification', (
      tester,
    ) async {
      await open(tester);
      // The tap opens the session whatever page is open.
      routes.openSession('s1');
      await tester.pumpAndSettle();
      expect(find.byType(SessionPage), findsOneWidget);
      expect(find.byType(WorktreesPage), findsNothing);
    });

    testWidgets('is still open in a new widget tree', (tester) async {
      await open(tester);
      // The Activity went, or the boot page took over after a failure.
      await tester.pumpWidget(const SizedBox());
      expect(asked.last, isA<WorktreesIntentClose>());
      await tester.pumpWidget(app());
      await tester.pumpAndSettle();
      expect(find.byType(WorktreesPage), findsOneWidget);
      expect(asked.last, isA<WorktreesIntentOpen>());
    });

    testWidgets('comes back after the re-pair notice', (tester) async {
      await open(tester);
      links.add(link(LinkState.repairNeeded, repair: _revoked));
      await tester.pumpAndSettle();
      expect(find.byType(RepairPage), findsOneWidget);
      expect(find.byType(WorktreesPage), findsNothing);
      links.add(link(LinkState.online));
      await tester.pumpAndSettle();
      expect(find.byType(WorktreesPage), findsOneWidget);
    });
  });
  group('the session info page', () {
    late RouteStack routes;
    late StreamController<LinkShown> links;
    late List<SessionInfoIntent> asked;
    late FakeSession session;

    /// The session `s1`, with its info page opened from the session panel.
    Future<void> open(WidgetTester tester) async {
      routes = RouteStack();
      session = FakeSession();
      links = StreamController.broadcast(sync: true);
      addTearDown(links.close);
      asked = [];
      await tester.pumpWidget(
        MaterialApp(
          home: ScreenNavigator(
            routes: routes,
            channels: PageChannels(
              approvals: silentChannel(),
              crop: silentChannel(),
              link: LinkChannel(
                shown: links.stream,
                send: (_) {},
                epoch: ValueNotifier(0),
              ),
              notifications: silentChannel(),
              pairing: silentChannel(),
              workdir: silentChannel(),
              workdirText: const Stream.empty(),
              session: session.channel,
              timeline: session.timeline,
              sessionInfo: SessionInfoChannel(
                shown: const Stream.empty(),
                send: asked.add,
                epoch: ValueNotifier(0),
              ),
              sessions: silentChannel(),
              search: silentChannel(),
              serverAddresses: silentChannel(),
              settings: silentChannel(),
              storage: silentChannel(),
              usage: silentChannel(),
              usageLimits: silentChannel(),
              worktrees: silentChannel(),
            ),
          ),
        ),
      );
      routes.start(StartPageView.sessionList);
      routes.openSession('s1');
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('session-title')));
      await tester.pumpAndSettle();
      final details = find.text('All details');
      await tester.ensureVisible(details);
      await tester.pumpAndSettle();
      await tester.tap(details);
      await tester.pumpAndSettle();
      expect(find.byType(InfoPage), findsOneWidget);
      expect(find.byType(BottomSheet), findsNothing);
      expect((asked.single as SessionInfoIntentOpen).sessionId, 's1');
    }

    void expectClosedOnTheSession() {
      expect(find.byType(InfoPage), findsNothing);
      expect(find.byType(SessionPage), findsOneWidget);
      expect(asked.last, isA<SessionInfoIntentClose>());
    }

    testWidgets('lies over its session, which stays, and closes on system '
        'back without Rust', (tester) async {
      await open(tester);
      final page = tester.state(find.byType(SessionPage, skipOffstage: false));
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expectClosedOnTheSession();
      expect(tester.state(find.byType(SessionPage)), same(page));
    });

    testWidgets('covers the session page under it, which opens again once '
        'back on top', (tester) async {
      await open(tester);
      final opened = session.sent.whereType<SessionIntentOpen>().last;
      expect(
        session.sent.last,
        SessionIntentCover(visit: opened.visit),
        reason: 'covered, the session is out of view',
      );
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      final again = session.sent.last as SessionIntentOpen;
      expect(again.sessionId, 's1');
      expect(again.visit, greaterThan(opened.visit));
    });

    testWidgets('gives way to its session on the next-approval key', (
      tester,
    ) async {
      await open(tester);
      links.add(
        link(
          LinkState.online,
          elsewhere: const ApprovalsElsewhereView(
            count: 1,
            label: '1 approval',
            nextSessionId: 's1',
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyG);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      expectClosedOnTheSession();
    });

    testWidgets('gives way to another session opened meanwhile', (
      tester,
    ) async {
      await open(tester);
      // A notification tapped, say.
      routes.openSession('s2');
      await tester.pumpAndSettle();
      expectClosedOnTheSession();
      expect(find.byType(SessionPage, skipOffstage: false), findsOneWidget);
      expect(routes.routes.last, const SessionRoute('s2'));
    });
  });
}
