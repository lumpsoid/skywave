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

void _ignore() {}

void main() {
  testWidgets('settings shows the device and the picker sets the policy', (
    tester,
  ) async {
    // Tall enough that the Server section, near the end, is built.
    tester.view
      ..physicalSize = const Size(800, 2000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final sent = <GuiIntent>[];
    var repairs = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          link: silentLink(),
          screen: const ScreenViewSettings(
            blobPolicy: BlobPolicyView.onDemand,
            blobPolicyLabel: "A tool's blob downloads when you expand it.",
            server: 'srv:7443',
            serverAddresses: null,
            device: 'dev-1',
            fingerprint: 'AB:CD',
            agentLogin: 'expires in 12 days · 2026-11-21',
            stayConnected: null,
            notifications: NotificationsView(
              all: true,
              approvals: true,
              idle: true,
              shell: true,
            ),
            safetyRules: [],
            defaultModes: [],
            defaultModeLabel: "the agent's own",
            defaultSafetyCheck: false,
            version: '0.1.0 (abc1234)',
          ),
          canGoBack: true,
          send: sent.add,
          onNotifications: _ignore,
          onRepair: () => repairs++,
        ),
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
    expect(sent, isEmpty);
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
    await tester.tap(find.byKey(const Key('confirm-cancel')));
    await tester.pumpAndSettle();
    await tester.tap(rePair);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirm-ok')));
    await tester.pumpAndSettle();
    expect(repairs, 1, reason: 'not when cancelled');
    await tester.tap(find.byType(BackButton));
    expect(sent, [
      const GuiIntentAct(
        action: ActionIntentSetBlobPolicy(policy: BlobPolicyChoice.eager),
      ),
      const GuiIntentAct(action: ActionIntentBack()),
    ]);
  });

  Widget settings(
    List<GuiIntent> sent, {
    String? serverAddresses,
    bool? stayConnected,
    List<SafetyRuleRow> safetyRules = const [],
    List<ModeOption> defaultModes = const [],
    PermissionModeView? defaultMode,
    String defaultModeLabel = "the agent's own",
    bool defaultSafetyCheck = false,
    NotificationsView notifications = const NotificationsView(
      all: true,
      approvals: true,
      idle: true,
      shell: true,
    ),
    VoidCallback onNotifications = _ignore,
  }) => MaterialApp(
    home: SettingsPage(
      link: silentLink(),
      screen: ScreenViewSettings(
        blobPolicy: BlobPolicyView.onDemand,
        blobPolicyLabel: "A tool's blob downloads when you expand it.",
        server: serverAddresses == null ? 'not paired' : 'srv:7443',
        serverAddresses: serverAddresses,
        device: 'dev-1',
        fingerprint: null,
        agentLogin: null,
        stayConnected: stayConnected,
        notifications: notifications,
        safetyRules: safetyRules,
        defaultModes: defaultModes,
        defaultMode: defaultMode,
        defaultModeLabel: defaultModeLabel,
        defaultSafetyCheck: defaultSafetyCheck,
        version: '0.1.0 (abc1234)',
      ),
      send: sent.add,
      onNotifications: onNotifications,
      onRepair: _ignore,
    ),
  );

  testWidgets('the version shows under About', (tester) async {
    await tester.pumpWidget(settings([]));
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
    await tester.pumpWidget(settings([]));
    expect(toggle, findsNothing);

    final sent = <GuiIntent>[];
    await tester.pumpWidget(settings(sent, stayConnected: false));
    expect(toggle, findsOneWidget);
    expect(find.text('Stay connected'), findsOneWidget);
    expect(tester.widget<SwitchListTile>(toggle).value, isFalse);
    await tester.tap(toggle);
    expect(sent, [const GuiIntentSetStayConnected(on: true)]);

    sent.clear();
    await tester.pumpWidget(settings(sent, stayConnected: true));
    expect(tester.widget<SwitchListTile>(toggle).value, isTrue);
    await tester.tap(toggle);
    expect(sent, [const GuiIntentSetStayConnected(on: false)]);
  });

  testWidgets(
    'the notifications tile says off, some off or on, and opens its page',
    (tester) async {
      Finder label(String text) => find.descendant(
        of: find.byKey(const Key('notifications')),
        matching: find.text(text),
      );
      await tester.pumpWidget(settings([]));
      expect(label('On'), findsOneWidget);

      await tester.pumpWidget(
        settings(
          [],
          notifications: const NotificationsView(
            all: true,
            approvals: true,
            idle: false,
            shell: true,
          ),
        ),
      );
      expect(label('Some off'), findsOneWidget);

      await tester.pumpWidget(
        settings(
          [],
          notifications: const NotificationsView(
            all: false,
            approvals: true,
            idle: true,
            shell: true,
          ),
        ),
      );
      expect(label('Off'), findsOneWidget);

      var opened = 0;
      await tester.pumpWidget(
        settings(
          [],
          onNotifications: () {
            opened++;
          },
        ),
      );
      await tester.tap(find.byKey(const Key('notifications')));
      expect(opened, 1);
    },
  );

  testWidgets('a paired server tile opens its addresses', (tester) async {
    final sent = <GuiIntent>[];
    await tester.pumpWidget(
      settings(sent, serverAddresses: '2 other addresses'),
    );
    // In the Server section, below the fold.
    final tile = find.byKey(const Key('server-addresses'));
    await tester.scrollUntilVisible(tile, 200, scrollable: pageScrollable());
    await tester.ensureVisible(tile);
    await tester.pumpAndSettle();
    expect(find.text('srv:7443\n2 other addresses'), findsOneWidget);
    await tester.tap(tile);
    expect(sent, [
      const GuiIntentAct(
        action: ActionIntentNavigate(route: RouteView.serverAddresses),
      ),
    ]);
  });

  testWidgets('the usage and storage tiles open their pages', (tester) async {
    final sent = <GuiIntent>[];
    await tester.pumpWidget(settings(sent));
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
    expect(sent, [
      const GuiIntentAct(action: ActionIntentNavigate(route: RouteView.usage)),
      const GuiIntentAct(
        action: ActionIntentNavigate(route: RouteView.storage),
      ),
    ]);
  });

  testWidgets('an unpaired device has no address to change', (tester) async {
    await tester.pumpWidget(settings([]));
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
    final sent = <GuiIntent>[];
    await tester.pumpWidget(
      settings(
        sent,
        safetyRules: const [
          SafetyRuleRow(
            sessionId: 's1',
            words: ['git', 'commit'],
            label: 'git commit',
            on: true,
          ),
          SafetyRuleRow(
            sessionId: 's2',
            words: ['cargo', 'test'],
            label: 'cargo test',
            on: false,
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
    expect(sent, [
      const GuiIntentAct(
        action: ActionIntentSetSafetyRule(
          sessionId: 's1',
          words: ['git', 'commit'],
          on: false,
        ),
      ),
    ]);

    // A pending add has nothing logged to remove yet: its button is disabled.
    await tester.tap(find.byKey(const Key('remove-safety-rule-1')));
    expect(sent, hasLength(1));
  });

  testWidgets('a failed safety rule change can be dismissed', (tester) async {
    final sent = <GuiIntent>[];
    await tester.pumpWidget(
      settings(
        sent,
        safetyRules: const [
          SafetyRuleRow(
            sessionId: 's1',
            words: ['ls'],
            label: 'ls',
            on: false,
            pending: 'could not add: refused',
            discard: 'c9',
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
    expect(sent, [
      const GuiIntentAct(action: ActionIntentDiscard(commandId: 'c9')),
    ]);
  });

  testWidgets('safety rules with the same label are both listed', (
    tester,
  ) async {
    final sent = <GuiIntent>[];
    await tester.pumpWidget(
      settings(
        sent,
        safetyRules: const [
          SafetyRuleRow(
            sessionId: 's1',
            words: ['git', 'commit', '-m', 'fix it'],
            label: 'git commit -m fix it',
            on: true,
          ),
          SafetyRuleRow(
            sessionId: 's1',
            words: ['git', 'commit', '-m', 'fix', 'it'],
            label: 'git commit -m fix it',
            on: true,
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
    expect(sent, [
      const GuiIntentAct(
        action: ActionIntentSetSafetyRule(
          sessionId: 's1',
          words: ['git', 'commit', '-m', 'fix', 'it'],
          on: false,
        ),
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
    await tester.pumpWidget(settings([]));
    await tester.scrollUntilVisible(
      find.text(hint),
      200,
      scrollable: pageScrollable(),
    );
    expect(find.text('Trusted commands'), findsOneWidget);
    expect(find.text(hint), findsOneWidget);
  });

  testWidgets('every row in New sessions has an icon', (tester) async {
    await tester.pumpWidget(settings([]));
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
    await tester.pumpWidget(settings([], serverAddresses: '1 other address'));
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
    await tester.pumpWidget(settings([], defaultModeLabel: 'Plan'));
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
    final sent = <GuiIntent>[];
    await tester.pumpWidget(settings(sent));
    await tester.scrollUntilVisible(
      find.byKey(const Key('default-safety-check')),
      200,
      scrollable: pageScrollable(),
    );
    await tester.ensureVisible(find.byKey(const Key('default-safety-check')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('default-safety-check')));
    expect(sent, [
      const GuiIntentAct(action: ActionIntentSetDefaultSafetyCheck(on: true)),
    ]);
  });

  testWidgets('the mode default picker sends the picked mode', (tester) async {
    final sent = <GuiIntent>[];
    await tester.pumpWidget(
      settings(
        sent,
        defaultModes: const [
          ModeOption(
            mode: PermissionModeView.ask,
            label: 'Ask',
            detail: 'Asks before each tool runs',
            needsConfirmation: false,
            current: false,
            pending: false,
          ),
          ModeOption(
            mode: PermissionModeView.plan,
            label: 'Plan',
            detail: 'Plans without running tools',
            needsConfirmation: false,
            current: false,
            pending: false,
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

    expect(sent, [
      const GuiIntentAct(
        action: ActionIntentSetDefaultMode(mode: PermissionModeView.plan),
      ),
      const GuiIntentAct(action: ActionIntentSetDefaultMode(mode: null)),
    ]);
  });

  testWidgets('a bypass default asks first', (tester) async {
    final sent = <GuiIntent>[];
    await tester.pumpWidget(
      settings(
        sent,
        defaultModes: const [
          ModeOption(
            mode: PermissionModeView.bypass,
            label: 'Bypass',
            detail: 'Every tool runs unasked',
            needsConfirmation: true,
            current: false,
            pending: false,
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
    expect(sent, isEmpty);

    await tester.tap(find.text('Start in Bypass'));
    await tester.pumpAndSettle();
    expect(sent, [
      const GuiIntentAct(
        action: ActionIntentSetDefaultMode(mode: PermissionModeView.bypass),
      ),
    ]);
  });
}
