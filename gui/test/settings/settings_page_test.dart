import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/screen/repair_page.dart';
import 'package:skywave_gui/settings/settings_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

/// The page's one list, which the sections below the fold scroll.
Finder pageScrollable() => find
    .descendant(of: find.byType(ListView), matching: find.byType(Scrollable))
    .first;

void main() {
  late StreamController<SettingsShown> shown;
  late ValueNotifier<int> epoch;

  /// What went on the page's own channel, and what to the pages Rust opens.
  late List<SettingsIntent> asked;
  late List<GuiIntent> sent;
  late List<String> opened;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    asked = [];
    sent = [];
    opened = [];
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Future<void> place(WidgetTester tester) => tester.pumpWidget(
    MaterialApp(
      home: SettingsPage(
        channel: SettingsChannel(
          shown: shown.stream,
          send: asked.add,
          epoch: epoch,
        ),
        link: silentLink(),
        send: sent.add,
        onBack: () => opened.add('back'),
        onNotifications: () => opened.add('notifications'),
        onRepair: () => opened.add('pairing'),
        onServerAddresses: () => opened.add('server addresses'),
        onUsage: () => opened.add('usage'),
      ),
    ),
  );

  /// Shows the page with [settings] on it, and drops the `Open` it sends.
  Future<void> pump(WidgetTester tester, SettingsShownSettings settings) async {
    await place(tester);
    asked.removeWhere((intent) => intent is SettingsIntentOpen);
    shown.add(settings);
    await tester.pump();
  }

  testWidgets('it opens with the epoch, again when that changes, and closes '
      'its visit', (tester) async {
    await place(tester);
    final open = asked.single as SettingsIntentOpen;
    expect(open.epoch, 3);
    expect(find.byType(ListTile), findsNothing);

    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(asked, [
      open,
      SettingsIntentOpen(epoch: 4, visit: open.visit),
      SettingsIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('a failure shows over the settings until the next intent', (
    tester,
  ) async {
    await pump(tester, settingsShown());
    shown.add(const SettingsShownFailed(message: 'Not saved.'));
    await tester.pump();
    expect(find.text('Not saved.'), findsOneWidget);
    expect(find.byKey(const Key('default-mode')), findsOneWidget);

    // Settings sent unasked, as after a sync, leave it.
    shown.add(settingsShown(defaultModeLabel: 'Plan'));
    await tester.pump();
    expect(find.text('Plan'), findsOneWidget);
    expect(find.text('Not saved.'), findsOneWidget);

    await tester.tap(find.byKey(const Key('default-safety-check')));
    await tester.pump();
    expect(find.text('Not saved.'), findsNothing);
  });

  testWidgets('a pick made after the page went sends nothing', (tester) async {
    final navigator = GlobalKey<NavigatorState>();
    await tester.pumpWidget(
      MaterialApp(
        navigatorKey: navigator,
        home: const SizedBox(),
        routes: {
          '/settings': (_) => SettingsPage(
            channel: SettingsChannel(
              shown: shown.stream,
              send: asked.add,
              epoch: epoch,
            ),
            link: silentLink(),
            send: sent.add,
            onBack: () {},
            onNotifications: () {},
            onRepair: () {},
            onServerAddresses: () {},
            onUsage: () {},
          ),
        },
      ),
    );
    unawaited(navigator.currentState!.pushNamed('/settings'));
    await tester.pumpAndSettle();
    final page = ModalRoute.of(tester.element(find.byType(SettingsPage)))!;
    shown.add(settingsShown());
    await tester.pump();
    await tester.tap(find.byKey(const Key('default-mode')));
    await tester.pumpAndSettle();
    navigator.currentState!.removeRoute(page);
    await tester.pumpAndSettle();
    expect(asked.last, isA<SettingsIntentClose>());
    final before = asked.length;

    await tester.tap(find.byKey(const Key('default-mode-none')));
    await tester.pumpAndSettle();
    expect(asked, hasLength(before));
    expect(tester.takeException(), isNull);
  });

  testWidgets('settings shows the device and the picker sets the policy', (
    tester,
  ) async {
    // Tall enough that the Server section, near the end, is built.
    tester.view
      ..physicalSize = const Size(800, 2000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pump(
      tester,
      settingsShown(
        server: 'srv:7443',
        fingerprint: 'AB:CD',
        loginExpiry: 'expires in 12 days · 2026-11-21',
      ),
    );
    for (final text in [
      "A tool's blob downloads when you expand it.",
      'srv:7443',
      'dev-1',
      'AB:CD',
      'expires in 12 days · 2026-11-21',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    // Each value says what to compare it with.
    expect(find.textContaining('skywaved devices list'), findsOneWidget);
    expect(find.textContaining('skywaved pair'), findsOneWidget);

    // The picker says what details are and what each choice costs; a
    // closed picker sends nothing.
    final policy = find.byKey(const Key('blob-policy'));
    await tester.tap(policy);
    await tester.pumpAndSettle();
    expect(find.textContaining('full input and output'), findsOneWidget);
    expect(find.textContaining('Ready offline'), findsOneWidget);
    await tester.tap(find.text('Close'));
    await tester.pumpAndSettle();
    expect(asked, isEmpty);
    await tester.tap(policy);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('blob-policy-eager')));
    await tester.pumpAndSettle();

    final rePair = find.byKey(const Key('re-pair'));
    expect(
      find.descendant(of: rePair, matching: find.textContaining('Drops')),
      findsOneWidget,
    );
    await tester.ensureVisible(rePair);
    await tester.pumpAndSettle();
    await tester.tap(rePair);
    await tester.pumpAndSettle();
    // Opening the form loses nothing, so nothing asks first.
    expect(opened, ['pairing']);
    await tester.tap(find.byType(BackButton));
    expect(opened, ['pairing', 'back']);
    expect(asked, const [
      SettingsIntentSetBlobPolicy(policy: BlobPolicyView.eager),
    ]);
    expect(sent, isEmpty);
  });

  testWidgets('the version shows under About', (tester) async {
    await pump(tester, settingsShown());
    await tester.scrollUntilVisible(
      find.byKey(const Key('version')),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('0.1.0 (abc1234)'), findsOneWidget);

    await tester.scrollUntilVisible(
      find.byKey(const Key('licenses')),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.ensureVisible(find.byKey(const Key('licenses')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('licenses')));
    await tester.pumpAndSettle();
    expect(find.byType(LicensePage), findsOneWidget);
  });

  testWidgets('stay connected shows only where offered, and toggles', (
    tester,
  ) async {
    final toggle = find.byKey(const Key('stay-connected'));
    await pump(tester, settingsShown());
    expect(toggle, findsNothing);

    await pump(tester, settingsShown(stayConnected: false));
    expect(toggle, findsOneWidget);
    expect(find.text('Stay connected'), findsOneWidget);
    expect(tester.widget<SwitchListTile>(toggle).value, isFalse);
    await tester.tap(toggle);
    expect(asked, const [SettingsIntentSetStayConnected(on: true)]);

    asked.clear();
    await pump(tester, settingsShown(stayConnected: true));
    expect(tester.widget<SwitchListTile>(toggle).value, isTrue);
    await tester.tap(toggle);
    expect(asked, const [SettingsIntentSetStayConnected(on: false)]);
  });

  testWidgets('the notifications tile says what Rust sent, and opens its '
      'page', (tester) async {
    final tile = find.byKey(const Key('notifications'));
    for (final label in ['On', 'Some off', 'Off']) {
      await pump(tester, settingsShown(notificationsLabel: label));
      expect(
        find.descendant(of: tile, matching: find.text(label)),
        findsOneWidget,
      );
    }
    await tester.tap(tile);
    expect(opened, ['notifications']);
  });

  testWidgets('a paired server tile opens its addresses', (tester) async {
    await pump(
      tester,
      settingsShown(server: 'srv:7443', serverAddresses: '2 other addresses'),
    );
    // In the Server section, below the fold.
    final tile = find.byKey(const Key('server-addresses'));
    await tester.scrollUntilVisible(tile, 200, scrollable: pageScrollable());
    await tester.ensureVisible(tile);
    await tester.pumpAndSettle();
    expect(find.text('srv:7443\n2 other addresses'), findsOneWidget);
    await tester.tap(tile);
    expect(opened, ['server addresses']);
  });

  testWidgets('the usage and storage tiles open their pages', (tester) async {
    await pump(tester, settingsShown());
    for (final key in ['usage', 'storage']) {
      await tester.scrollUntilVisible(
        find.byKey(Key(key)),
        200,
        scrollable: pageScrollable(),
      );
      await tester.ensureVisible(find.byKey(Key(key)));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(Key(key)));
    }
    expect(opened, ['usage']);
    expect(sent, [
      const GuiIntentAct(
        action: ActionIntentNavigate(route: RouteView.storage),
      ),
    ]);
  });

  testWidgets('an unpaired device has no address to change', (tester) async {
    await pump(tester, settingsShown());
    // Scrolled to the Server section, so the lazy list has built it.
    await tester.scrollUntilVisible(
      find.byKey(const Key('connection-label')),
      200,
      scrollable: pageScrollable(),
    );
    expect(find.text('not paired'), findsOneWidget);
    expect(find.byKey(const Key('server-addresses')), findsNothing);
  });

  testWidgets('safety rules list with a remove button', (tester) async {
    await pump(
      tester,
      settingsShown(
        rules: const [
          TrustedCommandView(
            words: ['git', 'commit'],
            label: 'git commit',
            canRemove: true,
          ),
          TrustedCommandView(
            words: ['cargo', 'test'],
            label: 'cargo test',
            canRemove: false,
            pending: 'adding',
          ),
        ],
      ),
    );
    await tester.scrollUntilVisible(
      find.byKey(const Key('remove-safety-rule-1')),
      200,
      scrollable: pageScrollable(),
    );
    expect(find.text('Trusted commands'), findsOneWidget);
    expect(
      find.text(
        'In every session with the safety check on, these run without '
        'asking.',
      ),
      findsOneWidget,
    );
    expect(find.text('git commit'), findsOneWidget);
    expect(find.text('cargo test'), findsOneWidget);
    expect(find.text('adding'), findsOneWidget);

    await tester.tap(find.byKey(const Key('remove-safety-rule-0')));
    expect(asked, [
      const SettingsIntentStopTrusting(words: ['git', 'commit']),
    ]);

    // A pending add has nothing logged to remove yet: its button is disabled.
    await tester.tap(find.byKey(const Key('remove-safety-rule-1')));
    expect(asked, hasLength(1));
  });

  testWidgets('a failed safety rule change can be dismissed', (tester) async {
    await pump(
      tester,
      settingsShown(
        rules: const [
          TrustedCommandView(
            words: ['ls'],
            label: 'ls',
            canRemove: false,
            pending: 'could not add: refused',
            refused: 'c9',
          ),
        ],
      ),
    );
    await tester.scrollUntilVisible(
      find.byKey(const Key('dismiss-safety-rule-0')),
      200,
      scrollable: pageScrollable(),
    );
    await tester.ensureVisible(find.byKey(const Key('dismiss-safety-rule-0')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('remove-safety-rule-0')), findsNothing);

    await tester.tap(find.byKey(const Key('dismiss-safety-rule-0')));
    expect(asked, [const SettingsIntentDismissChange(commandId: 'c9')]);
  });

  testWidgets('safety rules with the same label are both listed', (
    tester,
  ) async {
    await pump(
      tester,
      settingsShown(
        rules: const [
          TrustedCommandView(
            words: ['git', 'commit', '-m', 'fix it'],
            label: 'git commit -m fix it',
            canRemove: true,
          ),
          TrustedCommandView(
            words: ['git', 'commit', '-m', 'fix', 'it'],
            label: 'git commit -m fix it',
            canRemove: true,
          ),
        ],
      ),
    );
    // Below the fold: the lazy list builds the rows only once scrolled to.
    await tester.scrollUntilVisible(
      find.byKey(const Key('remove-safety-rule-1')),
      200,
      scrollable: pageScrollable(),
    );
    expect(tester.takeException(), isNull);
    expect(find.text('git commit -m fix it'), findsNWidgets(2));

    await tester.tap(find.byKey(const Key('remove-safety-rule-1')));
    expect(asked, [
      const SettingsIntentStopTrusting(
        words: ['git', 'commit', '-m', 'fix', 'it'],
      ),
    ]);
  });

  testWidgets('no safety rules says what they do and where to add one', (
    tester,
  ) async {
    const hint =
        'None yet. In every session with the safety check on, a trusted '
        'command runs without asking. To trust one, pick "Trust command…" in '
        'a shell command\'s menu, or "Trust…" on its approval.';
    await pump(tester, settingsShown());
    await tester.scrollUntilVisible(
      find.text(hint),
      200,
      scrollable: pageScrollable(),
    );
    expect(find.text('Trusted commands'), findsOneWidget);
    expect(find.text(hint), findsOneWidget);
  });

  testWidgets('every row in New sessions has an icon', (tester) async {
    await pump(tester, settingsShown());
    expect(
      tester
          .widget<SwitchListTile>(find.byKey(const Key('default-safety-check')))
          .secondary,
      isNotNull,
    );
  });

  testWidgets('the sections run from the most visited to About', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(800, 3000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pump(
      tester,
      settingsShown(server: 'srv:7443', serverAddresses: '1 other address'),
    );
    const order = [
      'New sessions',
      'Trusted commands',
      'Alerts',
      'Usage and data',
      'Server',
      'About',
    ];
    final tops = [
      for (final section in order)
        tester.getTopLeft(find.text(section).first).dy,
    ];
    expect(tops, [...tops]..sort(), reason: '$order');
  });

  testWidgets('the connection tile follows the link and its latency', (
    tester,
  ) async {
    final shown = ValueNotifier<LinkShownLink?>(null);
    addTearDown(shown.dispose);
    void show(LinkState state, String connection) =>
        shown.value = link(state, connectionLabel: connection);
    final bar = AppBarLink(shown: shown, onRetry: () {}, onApprovals: () {});
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: ConnectionTile(link: bar)),
      ),
    );
    String label() =>
        tester.widget<Text>(find.byKey(const Key('connection-label'))).data!;
    expect(label(), 'Not known yet');

    show(LinkState.online, 'Connected · 12 ms');
    await tester.pump();
    expect(label(), 'Connected · 12 ms');
    expect(find.byIcon(Icons.link), findsOneWidget);

    show(LinkState.online, 'Connected · 30 ms');
    await tester.pump();
    expect(label(), 'Connected · 30 ms');

    show(LinkState.reconnecting, 'Offline · server unreachable');
    await tester.pump();
    expect(label(), 'Offline · server unreachable');
    expect(find.byIcon(Icons.link_off), findsOneWidget);
  });

  testWidgets('the re-pair notice re-pairs or browses local data', (
    tester,
  ) async {
    final done = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: RepairPage(
          notice: const RepairNoticeView(
            title: 'This device was revoked.',
            body: 'The server no longer accepts this device.',
            canRetry: false,
          ),
          onRepair: () => done.add('re-pair'),
          onRetry: () => done.add('retry'),
          onDismiss: () => done.add('dismiss'),
        ),
      ),
    );
    expect(find.text('Try again'), findsNothing);
    await tester.tap(find.text('Re-pair'));
    await tester.tap(find.text('Browse local data'));
    expect(done, ['re-pair', 'dismiss']);
  });

  testWidgets('a re-pair notice a server fix may clear offers a retry', (
    tester,
  ) async {
    final done = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: RepairPage(
          notice: const RepairNoticeView(
            title: "The server's identity changed.",
            body: 'Re-pair with what `skywaved pair` prints now.',
            canRetry: true,
          ),
          onRepair: () => done.add('re-pair'),
          onRetry: () => done.add('retry'),
          onDismiss: () => done.add('dismiss'),
        ),
      ),
    );
    expect(find.text("The server's identity changed."), findsOneWidget);
    await tester.tap(find.text('Try again'));
    expect(done, ['retry']);
  });

  testWidgets('the mode default tile shows its label', (tester) async {
    await pump(tester, settingsShown(defaultModeLabel: 'Plan'));
    await tester.scrollUntilVisible(
      find.byKey(const Key('default-mode')),
      200,
      scrollable: pageScrollable(),
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('default-mode')),
        matching: find.text('Plan'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('the safety check default switch sends the change', (
    tester,
  ) async {
    await pump(tester, settingsShown());
    await tester.scrollUntilVisible(
      find.byKey(const Key('default-safety-check')),
      200,
      scrollable: pageScrollable(),
    );
    await tester.ensureVisible(find.byKey(const Key('default-safety-check')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('default-safety-check')));
    expect(asked, [const SettingsIntentSetSafetyCheck(on: true)]);
  });

  testWidgets('the mode default picker sends the picked mode', (tester) async {
    await pump(
      tester,
      settingsShown(
        modes: const [
          DefaultModeView(
            mode: PermissionModeView.ask,
            label: 'Ask',
            detail: 'Asks before each tool runs',
            needsConfirmation: false,
            current: false,
          ),
          DefaultModeView(
            mode: PermissionModeView.plan,
            label: 'Plan',
            detail: 'Plans without running tools',
            needsConfirmation: false,
            current: false,
          ),
        ],
      ),
    );
    await tester.scrollUntilVisible(
      find.byKey(const Key('default-mode')),
      200,
      scrollable: pageScrollable(),
    );
    await tester.ensureVisible(find.byKey(const Key('default-mode')));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('default-mode')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('default-mode-plan')));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('default-mode')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('default-mode-none')));
    await tester.pumpAndSettle();

    expect(asked, [
      const SettingsIntentSetDefaultMode(mode: PermissionModeView.plan),
      const SettingsIntentSetDefaultMode(mode: null),
    ]);
  });

  testWidgets('a bypass default asks first', (tester) async {
    await pump(
      tester,
      settingsShown(
        modes: const [
          DefaultModeView(
            mode: PermissionModeView.bypass,
            label: 'Bypass',
            detail: 'Every tool runs unasked',
            needsConfirmation: true,
            current: false,
          ),
        ],
      ),
    );
    await tester.scrollUntilVisible(
      find.byKey(const Key('default-mode')),
      200,
      scrollable: pageScrollable(),
    );
    await tester.ensureVisible(find.byKey(const Key('default-mode')));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('default-mode')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('default-mode-bypass')));
    await tester.pumpAndSettle();

    expect(find.text('Start new sessions in Bypass?'), findsOneWidget);
    expect(asked, isEmpty);

    await tester.tap(find.text('Start in Bypass'));
    await tester.pumpAndSettle();
    expect(asked, [
      const SettingsIntentSetDefaultMode(mode: PermissionModeView.bypass),
    ]);
  });
}
