import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const _picker = Key('conversation-picker');

/// The active list with the prompt open, and [conversations] over it.
SessionsShownList withPicker(ConversationsView? conversations) =>
    SessionsShownList(
      plain: false,
      list: ListKindView.active,
      canGoBack: false,
      rows: const [],
      groups: const [],
      creating: const [],
      canCreate: true,
      marksArchived: false,
      nextSessionId: 'n1',
      newSession: NewSessionView(
        prompt: const CreatePrompt(
          input: '',
          inputRev: 0,
          conversation: '',
          worktree: '',
          statusLine: 'Enter create',
        ),
        conversations: conversations,
      ),
    );

const _listed = ConversationsView(
  rows: [
    ConversationRowView(
      conversationId: 'aaa',
      title: 'fix the flaky test',
      detail: '…/personal/skywave · 3 h ago · 42 messages',
      linkLabel: 'already in Skywave: “flaky”',
      sessionId: 's-1',
    ),
    ConversationRowView(
      conversationId: 'bbb',
      title: 'write the docs',
      detail: '…/personal/docs · 2 d ago · 7 messages',
    ),
  ],
  statusLabel: 'only the newest are listed',
  unavailable: false,
);

void main() {
  late StreamController<SessionsShown> shown;
  late ValueNotifier<int> epoch;

  /// What went to Rust's screens, and what went on the page's own channel.
  /// The sessions the page opened.
  late List<String> opened;
  late List<SessionsIntent> asked;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(0);
    opened = [];
    asked = [];
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Future<void> pump(WidgetTester tester, SessionsShownList list) async {
    await tester.pumpWidget(
      MaterialApp(
        home: SessionListPage(
          link: silentLink(),
          channel: SessionsChannel(
            shown: shown.stream,
            send: asked.add,
            epoch: epoch,
          ),
          onBackInside: (_, {required active}) {},
          onOpenSession: opened.add,
          onSearch: () {},
          onSettings: () {},
          onWorktrees: () {},
        ),
      ),
    );
    shown.add(list);
    asked.clear();
    await tester.pump();
    // The sheet takes the focus after the frame that shows it.
    await tester.pump();
  }

  testWidgets('the dialog button opens the picker', (tester) async {
    await pump(tester, withPicker(null));
    expect(find.byKey(_picker), findsNothing);
    await tester.tap(find.byKey(const Key('create-pick-conversation')));
    expect(find.text('Pick a conversation…'), findsOneWidget);
    expect(asked, [const SessionsIntentConversationsOpen()]);
    // The paste field stays.
    expect(find.byKey(const Key('create-conversation')), findsOneWidget);
  });

  testWidgets('the sheet lists rows; a tap continues one, Open opens its '
      'session', (tester) async {
    await pump(tester, withPicker(_listed));
    expect(find.byKey(_picker), findsOneWidget);
    for (final text in [
      'fix the flaky test',
      '…/personal/skywave · 3 h ago · 42 messages',
      'already in Skywave: “flaky”',
      'write the docs',
      'only the newest are listed',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    // Only the row running in a session offers Open.
    expect(find.text('Open'), findsOneWidget);

    await tester.tap(find.text('write the docs'));
    await tester.tap(find.byTooltip('List again'));
    await tester.tap(find.text('Open'));
    expect(asked, [
      const SessionsIntentConversationPick(conversationId: 'bbb'),
      const SessionsIntentConversationsOpen(),
      const SessionsIntentCreateClose(),
    ]);
    expect(opened, ['s-1']);
  });

  testWidgets('Close, Esc, a tap outside and paste-instead close the sheet', (
    tester,
  ) async {
    await pump(tester, withPicker(_listed));
    await tester.tap(find.byTooltip('Close'));
    await tester.tap(find.text('Paste an id instead'));
    // Esc goes to the sheet, not the prompt under it.
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.tapAt(const Offset(10, 10));
    expect(asked, List.filled(4, const SessionsIntentConversationsClose()));
  });

  testWidgets('an empty picker says why, a refusal as a warning', (
    tester,
  ) async {
    await pump(
      tester,
      withPicker(
        const ConversationsView(
          rows: [],
          statusLabel: 'listing…',
          emptyLabel: "Asking the server for its agent's conversations…",
          unavailable: false,
        ),
      ),
    );
    expect(find.text('listing…'), findsOneWidget);
    expect(
      find.text("Asking the server for its agent's conversations…"),
      findsOneWidget,
    );
    const offline =
        'offline · the server lists its conversations once connected';
    Future<Color?> colorWhen({required bool unavailable}) async {
      await pump(
        tester,
        withPicker(
          ConversationsView(
            rows: const [],
            emptyLabel: offline,
            unavailable: unavailable,
          ),
        ),
      );
      return tester.widget<Text>(find.text(offline)).style?.color;
    }

    final plain = await colorWhen(unavailable: false);
    final warning = await colorWhen(unavailable: true);
    expect(plain, isNotNull);
    expect(warning, isNot(plain));
    expect(find.text('Open'), findsNothing);
  });

  testWidgets('the sheet goes once Rust clears it', (tester) async {
    await pump(tester, withPicker(_listed));
    expect(find.byKey(_picker), findsOneWidget);
    await pump(tester, withPicker(null));
    expect(find.byKey(_picker), findsNothing);
    expect(
      find.byKey(const Key('create-workdir')),
      findsOneWidget,
      reason: 'the prompt stays',
    );
  });
}
