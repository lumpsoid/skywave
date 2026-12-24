import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/info_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

SessionInfoShownInfo infoShown({
  String sessionId = 's1',
  List<SubagentRowView> subagents = const [],
  String? subagentsEmptyLabel,
  List<ConversationIdView> conversations = const [],
  String noConversationLabel = 'not started',
}) => SessionInfoShownInfo(
  sessionId: sessionId,
  conversations: conversations,
  noConversationLabel: noConversationLabel,
  sections: const [
    InfoSectionView(
      title: 'Session',
      fields: [
        InfoFieldView(label: 'Name', value: 'fix the flaky test'),
        InfoFieldView(label: 'Workdir', value: '/srv/projects/app'),
      ],
    ),
    InfoSectionView(
      title: 'Usage',
      fields: [
        InfoFieldView(label: 'Tokens in', value: '153k'),
        InfoFieldView(label: 'Context', value: '19k/1M · 2%'),
      ],
    ),
    InfoSectionView(
      title: 'Agent',
      fields: [InfoFieldView(label: 'Model', value: 'Opus')],
    ),
  ],
  limits: const LimitsView(
    readLabel: 'Read 12 min ago',
    rows: [
      LimitRowView(
        label: 'Weekly',
        percentLabel: '40%',
        fillPercent: 40,
        warning: false,
      ),
    ],
  ),
  subagents: subagents,
  subagentsEmptyLabel: subagentsEmptyLabel,
);

void main() {
  late StreamController<SessionInfoShown> shown;
  late ValueNotifier<int> epoch;
  late List<SessionInfoIntent> sent;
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

  Future<void> place(WidgetTester tester, {String sessionId = 's1'}) =>
      tester.pumpWidget(
        MaterialApp(
          home: InfoPage(
            channel: SessionInfoChannel(
              shown: shown.stream,
              send: sent.add,
              epoch: epoch,
            ),
            link: silentLink(),
            sessionId: sessionId,
            onBack: () => opened.add('back'),
          ),
        ),
      );

  /// Shows the page with [next] on it, and drops the `Open` it sends.
  Future<void> pump(WidgetTester tester, SessionInfoShownInfo next) async {
    await place(tester, sessionId: next.sessionId);
    sent.clear();
    shown.add(next);
    await tester.pump();
  }

  testWidgets('it opens on its session with the epoch, again when that '
      'changes, and closes its visit', (tester) async {
    await place(tester);
    final open = sent.single as SessionInfoIntentOpen;
    expect((open.epoch, open.sessionId), (3, 's1'));

    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [
      open,
      SessionInfoIntentOpen(epoch: 4, visit: open.visit, sessionId: 's1'),
      SessionInfoIntentClose(visit: open.visit),
    ]);
  });

  testWidgets("another session's particulars change nothing", (tester) async {
    await pump(tester, infoShown());
    shown.add(infoShown(sessionId: 's2'));
    await tester.pump();
    expect(find.text('s1'), findsOneWidget);
    expect(find.text('s2'), findsNothing);
  });

  testWidgets('a failure shows over what the page showed, until the next '
      'intent', (tester) async {
    await pump(tester, infoShown());
    shown.add(const SessionInfoShownFailed(message: 'It went wrong.'));
    await tester.pump();
    expect(find.text('It went wrong.'), findsOneWidget);
    expect(find.text('fix the flaky test'), findsOneWidget);
    // A screen Rust sends by itself is no answer to it.
    shown.add(infoShown());
    await tester.pump();
    expect(find.text('It went wrong.'), findsOneWidget);
    await tester.tap(find.byTooltip('Refresh usage limits'));
    await tester.pump();
    expect(find.text('It went wrong.'), findsNothing);
  });

  testWidgets('the info page shows the sections, limits and subagents', (
    tester,
  ) async {
    await pump(
      tester,
      infoShown(
        subagents: const [
          SubagentRowView(
            title: 'find the bug',
            detail: 'Explore',
            trail: 'outer',
            statusLabel: 'finished · 14 steps · 4.3s · ctx 12k',
            live: false,
          ),
        ],
      ),
    );
    for (final text in [
      'fix the flaky test',
      '/srv/projects/app',
      'Usage limits',
      'Read 12 min ago',
      'Weekly',
      '153k',
      '19k/1M · 2%',
      'Opus',
      'Subagents (1)',
      'outer › find the bug',
      'Explore · finished · 14 steps · 4.3s · ctx 12k',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }

    expect(find.text('Agent conversations'), findsNothing);

    await tester.tap(find.byTooltip('Refresh usage limits'));
    await tester.tap(find.byType(BackButton));
    expect(sent, [const SessionInfoIntentRefreshLimits()]);
    expect(opened, ['back']);
  });

  testWidgets('a model name too long for the label column shows whole', (
    tester,
  ) async {
    const model = 'claude-opus-5-5-20261101[1m] (1M context)';
    await pump(
      tester,
      SessionInfoShownInfo(
        sessionId: 's1',
        sections: [
          ...infoShown().sections,
          const InfoSectionView(
            title: 'Models',
            fields: [
              InfoFieldView(
                label: model,
                value: r'$1.23 · 3.1k in · 812 out · 2 turns',
              ),
            ],
          ),
        ],
        limits: const LimitsView(rows: []),
        subagents: const [],
        conversations: const [],
        noConversationLabel: 'not started',
      ),
    );
    final label = find.text(model);
    expect(label, findsOneWidget);
    // Laid out whole on its own line, wider than the label column.
    expect(tester.getSize(label).width, greaterThan(112));
    expect(
      tester.getTopLeft(find.text(r'$1.23 · 3.1k in · 812 out · 2 turns')).dy,
      greaterThan(tester.getBottomLeft(label).dy - 1),
    );
  });

  testWidgets('a session without subagents says so', (tester) async {
    await pump(
      tester,
      infoShown(subagentsEmptyLabel: 'No subagents ran in this session.'),
    );
    expect(find.text('Subagents (0)'), findsOneWidget);
    expect(find.text('No subagents ran in this session.'), findsOneWidget);
  });

  testWidgets('the info page shows the session id and copies it', (
    tester,
  ) async {
    const id = '0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b';
    final copied = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied.add((call.arguments as Map)['text'] as String);
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await pump(tester, infoShown(sessionId: id));
    expect(find.text('Id'), findsOneWidget);
    expect(find.text(id), findsOneWidget);
    await tester.tap(find.byTooltip('Copy session id'));
    await tester.pump();
    expect(copied, [id]);
    // The button says it, where the user looked; nothing to dismiss.
    expect(find.byTooltip('Session id copied'), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
  });

  testWidgets('the info page lists the agent conversations and copies one', (
    tester,
  ) async {
    const id = '4db19322-0630-45e3-be00-c8136df97cf0';
    final copied = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied.add((call.arguments as Map)['text'] as String);
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );
    await pump(
      tester,
      infoShown(
        conversations: const [
          ConversationIdView(label: 'start', conversation: id),
          ConversationIdView(label: 'calm owl', conversation: null),
        ],
      ),
    );
    expect(find.text('Agent conversations'), findsOneWidget);
    expect(find.text('start'), findsOneWidget);
    expect(find.text('calm owl'), findsOneWidget);
    expect(find.text(id), findsOneWidget);
    expect(find.text('not started'), findsOneWidget);
    expect(find.byTooltip('Copy conversation id'), findsOneWidget);
    await tester.tap(find.byTooltip('Copy conversation id'));
    await tester.pump();
    expect(copied, [id]);
    // The button says it, where the user looked; nothing to dismiss.
    expect(find.byTooltip('Conversation id copied'), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
  });
}
