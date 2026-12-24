import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/app_screen_view.dart';
import 'package:skywave_gui/session/background_work.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/now_strip.dart';
import 'package:skywave_gui/session/row_tile.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/session/session_panel.dart';
import 'package:skywave_gui/session/shell_view.dart';
import 'package:skywave_gui/session/timeline_view.dart';
import 'package:skywave_gui/sessions/create_dialog.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../finders.dart';
import '../fakes.dart';
import 'rows.dart';

void tall(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1200, 3000)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

/// Opens the session panel with a tap on the title: a sheet, on a window
/// too narrow for it beside the page.
Future<void> openPanel(WidgetTester tester) async {
  await tester.tap(find.byKey(const Key('session-title')));
  await tester.pumpAndSettle();
}

/// Taps [text] in the session panel, scrolled into view first.
Future<void> tapInPanel(WidgetTester tester, String text) async {
  final target = find.text(text);
  await tester.ensureVisible(target);
  await tester.pumpAndSettle();
  await tester.tap(target);
  await tester.pumpAndSettle();
}

/// Opens the agent settings with a tap on the composer's pill.
Future<void> openAgentSettings(WidgetTester tester) async {
  await tester.tap(find.byKey(const Key('agent-settings')));
  await tester.pumpAndSettle();
}

/// Opens the setting keyed `agent-settings-<name>` from the agent
/// settings: its dialog, once the sheet closes.
Future<void> openSetting(WidgetTester tester, String name) async {
  await openAgentSettings(tester);
  await tester.tap(find.byKey(Key('agent-settings-$name')));
  await tester.pumpAndSettle();
}

/// The rows Rust answers the page's `Open` with.
List<TimelineRow> holding(List<TimelineRow> rows) => rows;

Finder listScrollable() => find
    .descendant(of: find.byType(ListView), matching: find.byType(Scrollable))
    .first;

double scrolled(WidgetTester tester) =>
    tester.state<ScrollableState>(listScrollable()).position.pixels;

void main() {
  testWidgets('every row kind renders', (tester) async {
    tall(tester);
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.userMessage,
        'from the laptop',
        author: 'laptop',
        timeLabel: '14:02',
      ),
      anyRow(
        'p:c1',
        RowKind.pendingMessage,
        'on its way',
        author: 'you',
        own: true,
        discardable: true,
        commandId: 'c1',
        outgoing: const OutgoingView(
          state: OutgoingState.queued,
          label: 'queued',
        ),
        deliveryLabel: 'queued 14:02:11',
      ),
      anyRow('s:2', RowKind.agentMessage, 'agent says', author: 'agent'),
      anyRow(
        's:3',
        RowKind.tool,
        '',
        tool: shellFacts(r'$ ls -la'),
        turnStart: true,
      ),
      anyRow('s:4', RowKind.toolCall, '', tool: shellFacts('legacy call')),
      anyRow('s:5', RowKind.toolResult, '', tool: shellFacts('legacy result')),
      anyRow(
        's:6',
        RowKind.approval,
        '',
        tool: shellFacts('rm -rf', state: ToolState.needsApproval),
      ),
      anyRow(
        's:7',
        RowKind.interrupted,
        'interrupted · the agent stopped its turn',
        unreadRule: true,
      ),
      anyRow('s:8', RowKind.stopped, 'stopped · a message restarts it'),
      anyRow('s:9', RowKind.renamed, 'renamed to “x” by you'),
      anyRow('created', RowKind.created, 'Session created · /srv/x'),
      anyRow('s:10', RowKind.archived, 'archived by you'),
      anyRow('s:11', RowKind.agentError, 'it broke'),
      anyRow('s:12', RowKind.turnUsage, r'turn · 12.4s · $0.04'),
      anyRow('s:13', RowKind.agentSetting, 'mode → plan by laptop'),
      anyRow(
        's:14',
        RowKind.settingRefused,
        'mode bypass refused: not launched for it',
      ),
      anyRow(
        's:15',
        RowKind.contextDivider,
        'New context · velvet walrus · by laptop',
      ),
      anyRow('create:1', RowKind.creating, 'creating · /srv/x'),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );

    for (final text in [
      'from the laptop',
      'laptop',
      '14:02',
      'on its way',
      'queued',
      'queued 14:02:11',
      'Edit',
      'Discard',
      'agent says',
      r'Bash  $ ls -la',
      'Bash  legacy call',
      'Bash  legacy result',
      'Bash  rm -rf',
      'interrupted · the agent stopped its turn',
      'new',
      'stopped · a message restarts it',
      'renamed to “x” by you',
      'Session created · /srv/x',
      'archived by you',
      'agent error',
      'it broke',
      r'turn · 12.4s · $0.04',
      'mode → plan by laptop',
      'mode bypass refused: not launched for it',
      'New context · velvet walrus · by laptop',
      'creating · /srv/x',
    ]) {
      expect(find.text(text, findRichText: true), findsWidgets, reason: text);
    }
    // A context divider reads as a branch, not a warning.
    expect(find.byIcon(Icons.alt_route), findsOneWidget);

    await tester.tap(find.text('Discard'));
    expect(
      session.asked.last,
      const SessionIntentDiscard(sessionId: 's1', commandId: 'c1'),
    );
    await tester.tap(find.text('Edit'));
    expect(
      session.asked.last,
      const SessionIntentEditQueued(sessionId: 's1', commandId: 'c1'),
    );
  });

  testWidgets('a switch on its way reads as pending, with its state', (
    tester,
  ) async {
    tall(tester);
    final timeline = holding([
      anyRow(
        'p:c2',
        RowKind.contextDivider,
        'New context · velvet walrus',
        own: true,
        commandId: 'c2',
        outgoing: const OutgoingView(
          state: OutgoingState.sending,
          label: 'sending',
        ),
      ),
      anyRow(
        'p:c3',
        RowKind.agentSetting,
        'mode → plan',
        own: true,
        commandId: 'c3',
        outgoing: const OutgoingView(
          state: OutgoingState.sending,
          label: 'waiting for the agent',
        ),
      ),
    ]);
    final sent = <GuiIntent>[];
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );

    for (final text in [
      'New context · velvet walrus',
      'sending',
      'mode → plan',
      'waiting for the agent',
    ]) {
      expect(find.text(text, findRichText: true), findsWidgets, reason: text);
    }
    // Both read as waiting, not as the divider or the setting they stand for.
    expect(find.byIcon(Icons.hourglass_top), findsNWidgets(2));
    expect(find.byIcon(Icons.alt_route), findsNothing);
    expect(find.byIcon(Icons.tune), findsNothing);
  });

  testWidgets('a failed switch can be dismissed, not edited', (tester) async {
    tall(tester);
    final timeline = holding([
      anyRow(
        'p:c3',
        RowKind.agentSetting,
        'mode → plan',
        own: true,
        discardable: true,
        commandId: 'c3',
        outgoing: const OutgoingView(
          state: OutgoingState.failed,
          label: 'refused',
        ),
      ),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );

    expect(find.text('Edit'), findsNothing);
    expect(find.text('Discard'), findsNothing);
    await tester.tap(find.text('Dismiss'));
    expect(
      session.asked.last,
      const SessionIntentDiscard(sessionId: 's1', commandId: 'c3'),
    );

    // The row's menu offers Dismiss alone: no Copy, no Edit or Discard.
    session.sent.clear();
    await tester.longPress(find.text('mode → plan', findRichText: true));
    await tester.pumpAndSettle();
    // The inline link and the menu's entry both show.
    expect(find.text('Dismiss'), findsNWidgets(2));
    expect(find.text('Copy'), findsNothing);
    expect(find.text('Edit queued'), findsNothing);
    expect(find.text('Discard'), findsNothing);
    await tester.tap(find.text('Dismiss').last);
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentDiscard(sessionId: 's1', commandId: 'c3'),
    ]);
  });

  testWidgets('a refused creation offers Recreate and Dismiss', (tester) async {
    tall(tester);
    final timeline = holding([
      anyRow(
        'create:c9',
        RowKind.creating,
        'not created · refused',
        outgoing: const OutgoingView(
          state: OutgoingState.failed,
          label: 'failed: refused',
        ),
        discardable: true,
        commandId: 'c9',
      ),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );
    // Laying out sends the following state; only the taps' intents count.
    sent.clear();
    await tester.tap(find.byKey(const Key('recreate')));
    await tester.tap(find.byKey(const Key('dismiss-create')));
    expect(sent, isEmpty);
    expect(session.asked, [
      const SessionIntentStartRecreate(sessionId: 's1'),
      const SessionIntentDiscard(sessionId: 's1', commandId: 'c9'),
    ]);
  });

  testWidgets('the recreate prompt sends its intents and picks no '
      'conversation', (tester) async {
    tall(tester);
    final session = FakeSession(
      recreate: const CreatePrompt(
        input: '/srv/typo',
        inputRev: 7,
        conversation: '',
        worktree: '',
      ),
    );
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      sent: <GuiIntent>[],
    );
    await tester.enterText(find.byKey(const Key('create-workdir')), '/srv/x');
    await tester.tap(find.text('Create'));
    expect(session.asked, [
      const SessionIntentRecreate(
        sessionId: 's1',
        intent: CreatePromptIntentWorkdirTyped(rev: 7, workdir: '/srv/x'),
      ),
      const SessionIntentRecreate(
        sessionId: 's1',
        intent: CreatePromptIntentAccept(),
      ),
    ]);
    expect(find.byKey(const Key('create-pick-conversation')), findsNothing);

    // A recreate that could not be saved says so in the prompt.
    session.fail('No session was started in /srv/x: try again.');
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(CreateDialog),
        matching: find.text('No session was started in /srv/x: try again.'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('a queued creation offers Dismiss but not Recreate', (
    tester,
  ) async {
    tall(tester);
    final timeline = holding([
      anyRow(
        'create:c8',
        RowKind.creating,
        'creating · /srv/typo',
        outgoing: const OutgoingView(
          state: OutgoingState.queued,
          label: 'queued',
        ),
        discardable: true,
        commandId: 'c8',
      ),
    ]);
    final sent = <GuiIntent>[];
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );
    expect(find.byKey(const Key('dismiss-create')), findsOneWidget);
    expect(find.byKey(const Key('recreate')), findsNothing);
  });

  testWidgets('collapsed calls step back from the messages', (tester) async {
    tall(tester);
    final timeline = holding([
      anyRow('s:1', RowKind.agentMessage, 'on it', author: 'agent'),
      anyRow('s:2', RowKind.tool, '', tool: shellFacts('cargo build')),
      anyRow(
        's:3',
        RowKind.tool,
        '',
        tool: shellFacts('cargo test'),
        expandable: true,
        expanded: true,
      ),
      anyRow(
        's:4',
        RowKind.tool,
        '',
        tool: shellFacts('rm -rf target', state: ToolState.needsApproval),
      ),
    ]);
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: <GuiIntent>[],
    );
    double opacityOf(String text) => tester
        .widget<Opacity>(
          find
              .ancestor(
                of: find.text(text, findRichText: true),
                matching: find.byType(Opacity),
              )
              .first,
        )
        .opacity;
    expect(opacityOf('on it'), 1);
    expect(opacityOf('Bash  cargo build'), lessThan(1));
    // Open, or waiting on the user: at full strength.
    expect(opacityOf('Bash  cargo test'), 1);
    expect(opacityOf('Bash  rm -rf target'), 1);
  });

  testWidgets('imported history is marked beside its time and dimmed', (
    tester,
  ) async {
    tall(tester);
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.importedUserMessage,
        'fix the build',
        author: 'you',
        mark: 'imported',
        timeLabel: '09:15',
      ),
      anyRow(
        's:2',
        RowKind.importedTool,
        '',
        tool: shellFacts('cargo test'),
        mark: 'imported',
      ),
      anyRow(
        's:3',
        RowKind.importedAgentMessage,
        'fixed',
        author: 'agent',
        mark: 'imported',
      ),
      anyRow('s:4', RowKind.contextDivider, 'Continued in Skywave from here'),
      anyRow('s:5', RowKind.agentMessage, 'live again', author: 'agent'),
    ]);
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: <GuiIntent>[],
    );
    expect(find.text('09:15 · imported', findRichText: true), findsOneWidget);
    expect(find.text('imported', findRichText: true), findsNWidgets(2));
    expect(find.text('Bash  cargo test', findRichText: true), findsOneWidget);
    expect(
      find.text('Continued in Skywave from here', findRichText: true),
      findsOneWidget,
    );
    double opacityOf(String text) => tester
        .widget<Opacity>(
          find
              .ancestor(
                of: find.text(text, findRichText: true),
                matching: find.byType(Opacity),
              )
              .first,
        )
        .opacity;
    expect(opacityOf('fix the build'), lessThan(1));
    expect(opacityOf('fixed'), lessThan(1));
    expect(opacityOf('Bash  cargo test'), lessThan(1));
    // The session's own rows are not.
    expect(opacityOf('live again'), 1);
  });

  testWidgets('a logged message replacing its pending one keeps the scroll', (
    tester,
  ) async {
    final timeline = holding([
      for (var i = 0; i < 30; i++) row('s:$i', 'row $i'),
      message('p:c1', 'mine', pending: true),
      for (var i = 30; i < 60; i++) row('s:$i', 'row $i'),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );
    // Scroll back until the pending message shows.
    await tester.scrollUntilVisible(
      find.text('mine'),
      200,
      scrollable: listScrollable(),
    );
    await tester.pumpAndSettle();
    final where = tester.getTopLeft(find.text('mine'));

    session.show(
      rows: [
        for (final row in timeline)
          row.key == 'p:c1' ? message('s:99', 'mine', pending: false) : row,
      ],
    );
    await tester.pumpAndSettle();

    expect(tester.getTopLeft(find.text('mine')), where);
  });

  testWidgets('rows in view leaving while scrolled back lay out cleanly', (
    tester,
  ) async {
    // As folding a run of steps does: the rows on screen go at once.
    final timeline = holding([
      for (var i = 0; i < 60; i++) row('s:$i', 'row $i'),
    ]);
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: <GuiIntent>[],
    );
    await tester.scrollUntilVisible(
      find.text('row 25'),
      200,
      scrollable: listScrollable(),
    );
    await tester.pumpAndSettle();

    session.show(rows: [...timeline.take(10), ...timeline.skip(50)]);
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(find.text('row 25'), findsNothing);
  });

  testWidgets('a tap expands or collapses an item; Download fetches its blob', (
    tester,
  ) async {
    tall(tester);
    const blob = BlobFacts(
      blobId: 'b1',
      state: BlobStateKind.notDownloaded,
      label: 'not downloaded · 4.0 KiB',
      canDownload: true,
    );
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.tool,
        '',
        tool: shellFacts('cat a'),
        expandable: true,
      ),
      anyRow(
        's:2',
        RowKind.tool,
        '',
        tool: shellFacts('cat b'),
        expandable: true,
        expanded: true,
        sections: [
          lines(['first'], blob: blob, note: '… +12 lines'),
          lines(
            ['big'],
            blob: const BlobFacts(
              blobId: 'b2',
              state: BlobStateKind.available,
              label: 'downloaded',
              canDownload: false,
            ),
            cutShort: true,
          ),
        ],
      ),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );
    await tester.tap(find.text('Bash  cat a', findRichText: true));
    expect(session.asked, [
      const SessionIntentExpandItem(sessionId: 's1', key: 's:1'),
    ]);
    await tester.tap(find.text('Bash  cat b', findRichText: true));
    expect(
      session.asked.last,
      const SessionIntentCollapseItem(sessionId: 's1', key: 's:2'),
    );

    expect(find.text('not downloaded · 4.0 KiB'), findsOneWidget);
    expect(find.text('… +12 lines'), findsOneWidget);
    await tester.tap(find.text('Download'));
    expect(
      session.asked.last,
      const SessionIntentDownloadBlob(sessionId: 's1', blobId: 'b1'),
    );
    await tester.tap(find.text('Open full file'));
    expect(
      session.asked.last,
      const SessionIntentOpenFull(sessionId: 's1', blobId: 'b2'),
    );

    // The menu downloads a collapsed item's content, and copies.
    await tester.longPress(find.text('Bash  cat a', findRichText: true));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Download').last);
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentDownloadItem(sessionId: 's1', key: 's:1'),
    );

    final at = tester.getCenter(find.text('Bash  cat a', findRichText: true));
    await tester.tapAt(at, buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Copy call'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentCopy(sessionId: 's1', key: 's:1', what: CopyWhat.call),
    );
  });

  testWidgets(
    'a shell row the safety check judged sends feedback with a note',
    (tester) async {
      tall(tester);
      final timeline = holding([
        anyRow(
          's:1',
          RowKind.tool,
          '',
          tool: shellFacts(
            'cat a',
            feedback: const SafetyFeedbackFacts(
              call: 'c1',
              judgment: SafetyJudgmentView.shouldAsk,
            ),
          ),
          expandable: true,
        ),
        anyRow(
          's:2',
          RowKind.tool,
          '',
          tool: shellFacts('cat b'),
          expandable: true,
        ),
        anyRow(
          's:3',
          RowKind.tool,
          '',
          tool: shellFacts(
            'cat c',
            feedback: const SafetyFeedbackFacts(
              call: 'c2',
              judgment: SafetyJudgmentView.shouldApprove,
            ),
          ),
          expandable: true,
        ),
      ]);
      final sent = <GuiIntent>[];
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        timeline: timeline,
        sent: sent,
      );
      sent.clear();

      Future<void> openMenu(String label) async {
        await tester.tapAt(
          tester.getCenter(find.text(label, findRichText: true)),
          buttons: kSecondaryButton,
        );
        await tester.pumpAndSettle();
      }

      Finder dialogButton(String label) => find.descendant(
        of: find.byType(AlertDialog),
        matching: find.text(label),
      );

      // A row the hub does not mark has no feedback item. The menu is open
      // (Copy call shows), so the absence is not an empty check.
      await openMenu('Bash  cat b');
      expect(find.text('Copy call'), findsOneWidget);
      expect(find.text('Safety feedback…'), findsNothing);
      await tester.tapAt(Offset.zero);
      await tester.pumpAndSettle();

      // Cancel sends nothing.
      await openMenu('Bash  cat a');
      await tester.tap(find.text('Safety feedback…'));
      await tester.pumpAndSettle();
      expect(find.text('Should have asked'), findsOneWidget);
      await tester.tap(dialogButton('Cancel'));
      await tester.pumpAndSettle();
      expect(session.asked, isEmpty);

      // Send trims the note.
      await openMenu('Bash  cat a');
      await tester.tap(find.text('Safety feedback…'));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const Key('safety-feedback-note')),
        '  too broad  ',
      );
      await tester.tap(dialogButton('Send'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentSafetyCheckFeedback(
          sessionId: 's1',
          call: 'c1',
          note: 'too broad',
        ),
      ]);

      // A blank note is sent as no note.
      await openMenu('Bash  cat a');
      await tester.tap(find.text('Safety feedback…'));
      await tester.pumpAndSettle();
      await tester.tap(dialogButton('Send'));
      await tester.pumpAndSettle();
      expect(session.asked, hasLength(2));
      expect(
        session.asked.last,
        const SessionIntentSafetyCheckFeedback(
          sessionId: 's1',
          call: 'c1',
          note: null,
        ),
      );

      // The other judgment names itself in the dialog.
      await openMenu('Bash  cat c');
      await tester.tap(find.text('Safety feedback…'));
      await tester.pumpAndSettle();
      expect(find.text('Should have been approved'), findsOneWidget);
      expect(find.text('Should have asked'), findsNothing);
      await tester.tap(dialogButton('Cancel'));
      await tester.pumpAndSettle();
      expect(session.asked, hasLength(2));
    },
  );

  testWidgets('a shell row offers to trust its commands', (tester) async {
    tall(tester);
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.tool,
        '',
        tool: shellFacts(
          'cargo test -p x | tail -n 5',
          ruleCandidates: const [
            ['cargo', 'test', '-p', 'x'],
            ['tail', '-n', '5'],
          ],
        ),
        expandable: true,
      ),
      anyRow(
        's:2',
        RowKind.tool,
        '',
        tool: shellFacts('cat b'),
        expandable: true,
      ),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );
    sent.clear();

    Future<void> openMenu(String label) async {
      await tester.tapAt(
        tester.getCenter(find.text(label, findRichText: true)),
        buttons: kSecondaryButton,
      );
      await tester.pumpAndSettle();
    }

    Finder dialogButton(String label) => find.descendant(
      of: find.byType(AlertDialog),
      matching: find.text(label),
    );

    // A row with no candidates has no trust item. The menu is open
    // (Copy call shows), so the absence is not an empty menu.
    await openMenu('Bash  cat b');
    expect(find.text('Copy call'), findsOneWidget);
    expect(find.text('Trust command…'), findsNothing);
    await tester.tapAt(Offset.zero);
    await tester.pumpAndSettle();

    // Cancel sends nothing.
    await openMenu('Bash  cargo test -p x | tail -n 5');
    await tester.tap(find.text('Trust command…'));
    await tester.pumpAndSettle();
    expect(find.text('Trust command'), findsOneWidget);
    await tester.tap(dialogButton('Cancel'));
    await tester.pumpAndSettle();
    expect(session.asked, isEmpty);

    // A word stops the rule there; an unchecked candidate is left out.
    await openMenu('Bash  cargo test -p x | tail -n 5');
    await tester.tap(find.text('Trust command…'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('trust-word-0-1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('trust-include-1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('trust-confirm')));
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentTrustCommand(
        sessionId: 's1',
        words: ['cargo', 'test'],
      ),
    ]);

    // The defaults keep each whole command, in candidate order.
    await openMenu('Bash  cargo test -p x | tail -n 5');
    await tester.tap(find.text('Trust command…'));
    await tester.pumpAndSettle();
    session.sent.clear();
    await tester.tap(find.byKey(const Key('trust-confirm')));
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentTrustCommand(
        sessionId: 's1',
        words: ['cargo', 'test', '-p', 'x'],
      ),
      const SessionIntentTrustCommand(
        sessionId: 's1',
        words: ['tail', '-n', '5'],
      ),
    ]);

    // With no candidate checked, Trust is disabled.
    await openMenu('Bash  cargo test -p x | tail -n 5');
    await tester.tap(find.text('Trust command…'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('trust-include-0')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('trust-include-1')));
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<FilledButton>(find.byKey(const Key('trust-confirm')))
          .onPressed,
      isNull,
    );
    await tester.tap(dialogButton('Cancel'));
    await tester.pumpAndSettle();
    expect(session.asked, hasLength(2));
  });

  testWidgets('a message\'s text selects; its menu copies it or the whole '
      'message; a tap and the row menu still work', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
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
    try {
      final timeline = holding([
        anyRow(
          's:1',
          RowKind.agentMessage,
          'hello brave new world',
          author: 'agent',
        ),
      ]);
      final sent = <GuiIntent>[];
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        timeline: timeline,
        sent: sent,
      );
      final text = find.text('hello brave new world', findRichText: true);
      expect(
        find.ancestor(of: text, matching: find.byType(SelectionArea)),
        findsOneWidget,
      );

      // A mouse drag selects part of it; Copy takes just that.
      final box = tester.getRect(text);
      final drag = await tester.startGesture(
        box.centerLeft + const Offset(1, 0),
        kind: PointerDeviceKind.mouse,
      );
      await tester.pump();
      await drag.moveTo(box.center);
      await tester.pump();
      await drag.up();
      await tester.pumpAndSettle();
      await tester.tapAt(
        box.centerLeft + const Offset(4, 0),
        buttons: kSecondaryButton,
        kind: PointerDeviceKind.mouse,
      );
      await tester.pumpAndSettle();
      expect(find.text('Copy message'), findsOneWidget);
      await tester.tap(find.text('Copy'));
      await tester.pumpAndSettle();
      expect(copied, hasLength(1));
      expect('hello brave new world', startsWith(copied.single));
      expect(copied.single, isNot('hello brave new world'));

      // Copy message is the whole message, through the hub.
      await tester.tapAt(
        box.center,
        buttons: kSecondaryButton,
        kind: PointerDeviceKind.mouse,
      );
      await tester.pumpAndSettle();
      session.sent.clear();
      await tester.tap(find.text('Copy message'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentCopy(
          sessionId: 's1',
          key: 's:1',
          what: CopyWhat.main,
        ),
      ]);
      expect(find.text('Copy message'), findsNothing);

      // Off the text, the row's menu.
      await tester.tapAt(
        tester.getCenter(find.text('agent')),
        buttons: kSecondaryButton,
        kind: PointerDeviceKind.mouse,
      );
      await tester.pumpAndSettle();
      expect(find.text('Copy message'), findsNothing);
      await tester.tap(find.text('Copy'));
      await tester.pumpAndSettle();
      expect(
        session.asked.last,
        const SessionIntentCopy(
          sessionId: 's1',
          key: 's:1',
          what: CopyWhat.main,
        ),
      );
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });

  testWidgets('on touch a long press on the text selects; off it, the row '
      'menu', (tester) async {
    final timeline = holding([
      anyRow('s:1', RowKind.agentMessage, 'hello world', author: 'agent'),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );
    await tester.longPress(find.text('hello world', findRichText: true));
    await tester.pumpAndSettle();
    expect(find.text('Copy message'), findsOneWidget);
    expect(find.text('Edit queued'), findsNothing);

    // A tap clears the text selection.
    await tester.tap(find.text('hello world', findRichText: true));
    await tester.pumpAndSettle();
    expect(find.text('Copy message'), findsNothing);

    await tester.longPress(find.text('agent'));
    await tester.pumpAndSettle();
    expect(find.text('Copy message'), findsNothing);
    await tester.tap(find.text('Copy'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentCopy(sessionId: 's1', key: 's:1', what: CopyWhat.main),
    );
  });

  testWidgets('a message of the user saves as a snippet, named or not', (
    tester,
  ) async {
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([
        anyRow('s:1', RowKind.userMessage, 'run the tests', author: 'you'),
        anyRow('s:2', RowKind.agentMessage, 'done', author: 'agent'),
      ]),
      sent: sent,
    );
    await tester.longPress(find.text('agent'));
    await tester.pumpAndSettle();
    expect(find.text('Save as snippet'), findsNothing);
    await tester.tapAt(Offset.zero);
    await tester.pumpAndSettle();

    await tester.longPress(find.text('you'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save as snippet'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('snippet-name-field')),
      'tests',
    );
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentSaveSnippet(
        sessionId: 's1',
        key: 's:1',
        name: 'tests',
      ),
    );
  });

  testWidgets('the snippet button inserts, edits, deletes and saves', (
    tester,
  ) async {
    const tests = SnippetView(
      snippetId: 'a',
      label: 'tests',
      detail: 'run the tests',
      name: 'tests',
      text: 'run the tests',
    );
    const commit = SnippetView(
      snippetId: 'b',
      label: 'commit this',
      text: 'commit this',
    );
    final sent = <GuiIntent>[];
    final session = FakeSession(
      composer: composerWith(snippets: const [tests, commit]),
    );
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: sent,
    );
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('composer-snippets')));
    await tester.pumpAndSettle();
    expect(find.text('run the tests'), findsOneWidget);
    expect(find.text('Save the message as a snippet'), findsNothing);

    await tester.tap(byTooltip('Edit snippet').first);
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('snippet-edit-name')), '');
    await tester.enterText(find.byKey(const Key('snippet-edit-text')), ' ');
    await tester.pump();
    expect(
      tester
          .widget<FilledButton>(find.widgetWithText(FilledButton, 'Save'))
          .onPressed,
      isNull,
      reason: 'blank text is not saved',
    );
    await tester.enterText(
      find.byKey(const Key('snippet-edit-text')),
      'run every test',
    );
    await tester.pump();
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(
      sent.whereType<GuiIntentAct>().last,
      const GuiIntentAct(
        action: ActionIntentEditSnippet(
          snippetId: 'a',
          name: '',
          text: 'run every test',
        ),
      ),
    );

    await tester.tap(byTooltip('Delete snippet').last);
    await tester.pumpAndSettle();
    expect(
      sent.whereType<GuiIntentAct>().last,
      const GuiIntentAct(action: ActionIntentDeleteSnippet(snippetId: 'b')),
    );
    // The open sheet follows what Rust sends next.
    session.show(
      composer: composerWith(
        snippets: const [
          SnippetView(
            snippetId: 'a',
            label: 'run every test',
            text: 'run every test',
          ),
        ],
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('commit this'), findsNothing);
    await tester.tap(find.text('run every test'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentInsertSnippet(sessionId: 's1', snippetId: 'a'),
    );

    await tester.enterText(find.byType(TextField), 'ship it');
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('composer-snippets')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save the message as a snippet'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentSaveAsSnippet(sessionId: 's1', name: ''),
    );
  });

  testWidgets('an empty timeline says how to start, once it is loaded', (
    tester,
  ) async {
    const hint = 'Send a message to start the agent.';
    // No rows sent yet: not known to be empty.
    final session = FakeSession()..answers = false;
    await pumpSession(tester, screen: screenWith(), session: session, sent: []);
    expect(find.text(hint), findsNothing);
    // Another session's page, still sent while this one's is on the way.
    session.show(sessionId: 's0');
    await tester.pump();
    expect(find.text(hint), findsNothing);

    session.show();
    await tester.pump();
    expect(find.text(hint), findsOneWidget);
    final context = tester.element(find.text(hint));
    expect(
      tester.widget<Text>(find.text(hint)).style?.color,
      SkyColors.of(context).muted,
    );

    session.show(
      rows: [anyRow('p:c1', RowKind.pendingMessage, 'hi', own: true)],
    );
    await tester.pump();
    expect(find.text(hint), findsNothing);
  });

  group('question', () {
    QuestionPartView part(
      String text, {
      bool multi = false,
      Set<int> picked = const {},
      String own = '',
      int rev = 0,
    }) => QuestionPartView(
      header: 'Bread',
      text: text,
      multiSelect: multi,
      options: [
        QuestionChoiceView(
          label: 'Rye',
          description: 'dense',
          picked: picked.contains(0),
        ),
        QuestionChoiceView(
          label: 'Spelt',
          description: '',
          preview: '+------+\n| LOAF |\n+------+',
          picked: picked.contains(1),
        ),
      ],
      own: OwnAnswerView(text: own, rev: rev),
    );

    AskView asks(
      List<QuestionPartView> parts, {
      bool oneTap = false,
      bool canSend = false,
      GivenAnswerView? answer,
    }) => AskViewQuestion(
      question: SessionQuestionView(
        questionId: 'q1',
        parts: parts,
        oneTap: oneTap,
        canAnswer: answer == null,
        canSend: canSend,
        answer: answer,
      ),
    );

    AskView oneTap({bool canSend = false}) =>
        asks([part('Which bread?')], oneTap: true, canSend: canSend);

    SessionIntent pick(int part, int option, {bool on = true}) =>
        SessionIntentPick(
          sessionId: 's1',
          questionId: 'q1',
          part: part,
          option: option,
          on: on,
        );

    SessionIntent write(int part, String text, {int rev = 0}) =>
        SessionIntentWriteAnswer(
          sessionId: 's1',
          questionId: 'q1',
          part: part,
          rev: rev,
          text: text,
        );

    const send = SessionIntentSendAnswers(sessionId: 's1', questionId: 'q1');
    const decline = SessionIntentResolve(
      sessionId: 's1',
      approvalId: 'q1',
      decision: DecisionView.deny,
    );

    Future<FakeSession> pumpAsk(WidgetTester tester, AskView ask) async {
      final session = FakeSession(ask: ask);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      return session;
    }

    Future<void> showAsk(
      WidgetTester tester,
      FakeSession session,
      AskView ask,
    ) async {
      session.ask = ask;
      session.show();
      await tester.pump();
    }

    // The panel scrolls: what a tap aims at is brought into view first.
    Future<void> tapIn(WidgetTester tester, Finder finder) async {
      await tester.ensureVisible(finder);
      await tester.pump();
      await tester.tap(finder);
      await tester.pump();
    }

    FilledButton sendButton(WidgetTester tester) =>
        tester.widget<FilledButton>(find.widgetWithText(FilledButton, 'Send'));

    final ownField = find.widgetWithText(TextField, 'Or your own answer');

    testWidgets('in the Now strip, a question a tap answers has no Send; '
        'descriptions and previews show', (tester) async {
      final session = await pumpAsk(tester, oneTap());
      final strip = find.byKey(const Key('now-strip'));
      expect(
        find.descendant(of: strip, matching: find.text('Which bread?')),
        findsOneWidget,
      );
      expect(find.text('dense'), findsOneWidget);
      expect(find.textContaining('| LOAF |'), findsOneWidget);
      expect(find.text('Send'), findsNothing, reason: 'a tap sends');
      await tapIn(tester, find.text('Spelt'));
      expect(session.asked, [pick(0, 1)]);
    });

    testWidgets('Other… opens a field for an answer of the user\'s own', (
      tester,
    ) async {
      final session = await pumpAsk(tester, oneTap());
      expect(ownField, findsNothing);
      await tapIn(tester, find.text('Other…'));
      expect(sendButton(tester).onPressed, isNull, reason: 'Rust says when');
      await tester.enterText(ownField, 'Barley');
      await showAsk(tester, session, oneTap(canSend: true));
      expect(find.text('Barley'), findsOneWidget, reason: 'same rev: kept');
      await tapIn(tester, find.text('Send'));
      expect(session.asked, [write(0, 'Barley'), send]);
    });

    testWidgets('a pick asks for the other state; the field is emptied by a '
        'newer rev alone', (tester) async {
      final session = await pumpAsk(
        tester,
        asks([
          part('Which bread?', own: 'Barley', rev: 1),
          part('Which toppings?', multi: true, picked: {1}),
        ]),
      );
      expect(find.text('Barley'), findsOneWidget, reason: 'as Rust kept it');
      await tapIn(tester, find.text('Spelt').last);
      await tapIn(tester, find.text('Rye').last);
      expect(session.asked, [pick(1, 1, on: false), pick(1, 0)]);

      // A restarted hub counts from 0 and has no words: these stay.
      final toppings = part('Which toppings?', multi: true);
      await showAsk(tester, session, asks([part('Which bread?'), toppings]));
      expect(find.text('Barley'), findsOneWidget);
      session.sent.clear();
      await tester.enterText(ownField, 'Barley!');
      expect(session.asked, [write(0, 'Barley!')]);

      final emptied = part('Which bread?', picked: {0}, rev: 1);
      await showAsk(tester, session, asks([emptied, toppings]));
      expect(find.text('Barley!'), findsNothing);
      session.sent.clear();
      await tester.enterText(ownField, 'Oat');
      expect(session.asked, [write(0, 'Oat', rev: 1)]);
    });

    testWidgets(
      'declined with a denial; once answered, only the answer shows',
      (tester) async {
        final session = await pumpAsk(tester, oneTap());
        await tapIn(tester, find.text('Decline'));
        expect(session.asked, [decline]);
        const answer = GivenAnswerView(
          label: 'you answered: Spelt · queued 14:02:11',
          outgoing: OutgoingView(state: OutgoingState.queued, label: 'queued'),
        );
        await showAsk(
          tester,
          session,
          asks([part('Which bread?')], oneTap: true, answer: answer),
        );
        expect(find.text(answer.label), findsOneWidget);
        expect(find.text('Send'), findsNothing);
        expect(find.text('Decline'), findsNothing);
      },
    );

    testWidgets(
      'Ctrl+Shift+D declines the question; Ctrl+Shift+A sends nothing',
      (tester) async {
        final session = await pumpAsk(tester, oneTap());
        // The composer has focus: the keys come from there, as in use.
        await tester.tap(
          find.descendant(
            of: find.byType(Composer),
            matching: find.byType(TextField),
          ),
        );
        await tester.pump();
        expect(find.byTooltip('Decline (Ctrl+Shift+D)'), findsOneWidget);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
        expect(session.asked, isEmpty);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        expect(session.asked, [decline]);
      },
    );
  });

  group('approval', () {
    SessionIntent resolve(DecisionView decision, [int? rule]) =>
        SessionIntentResolve(
          sessionId: 's1',
          approvalId: 'a1',
          decision: decision,
          rule: rule,
        );

    testWidgets('approve, deny, and always allow its one rule', (tester) async {
      final session = asking(approvalWith(rules: const ['Bash(rm:*)']));
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      final strip = find.byKey(const Key('now-strip'));
      expect(
        find.descendant(of: strip, matching: find.text('Approve')),
        findsOneWidget,
      );
      await tester.tap(find.text('Approve'));
      expect(session.asked.last, resolve(DecisionView.approve));
      await tester.tap(find.text('Deny'));
      expect(session.asked.last, resolve(DecisionView.deny));
      await tester.tap(find.text('Always allow Bash(rm:*)'));
      await tester.pumpAndSettle();
      expect(find.byType(SimpleDialog), findsNothing);
      expect(session.asked.last, resolve(DecisionView.approve, 0));
    });

    testWidgets(
      'Ctrl+Shift+A approves and Ctrl+Shift+D denies, once per press',
      (tester) async {
        final session = asking(approvalWith(callKey: 's:1'));
        await pumpSession(
          tester,
          screen: screenWith(),
          session: session,
          timeline: holding([]),
          sent: [],
        );
        // The composer has focus: the keys come from there, as in use.
        await tester.tap(
          find.descendant(
            of: find.byType(Composer),
            matching: find.byType(TextField),
          ),
        );
        await tester.pump();
        expect(find.byTooltip('Approve (Ctrl+Shift+A)'), findsOneWidget);
        expect(find.byTooltip('Deny (Ctrl+Shift+D)'), findsOneWidget);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
        expect(session.asked.last, resolve(DecisionView.approve));
        final before = session.asked.length;
        await tester.sendKeyDownEvent(LogicalKeyboardKey.keyD);
        await tester.sendKeyRepeatEvent(LogicalKeyboardKey.keyD);
        await tester.sendKeyRepeatEvent(LogicalKeyboardKey.keyD);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.keyD);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        expect(session.asked.sublist(before), [resolve(DecisionView.deny)]);
      },
    );

    testWidgets('several rules: a picker chooses which', (tester) async {
      final session = asking(
        approvalWith(
          rules: const ['Bash(rm:*) (project)', 'Bash(*) (session)'],
        ),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      session.sent.clear();
      await tester.tap(find.text('Always allow…'));
      await tester.pumpAndSettle();
      expect(find.byType(SimpleDialog), findsOneWidget);
      expect(session.asked, isEmpty);
      await tester.tap(find.text('Bash(*) (session)'));
      await tester.pumpAndSettle();
      expect(session.asked, [resolve(DecisionView.approve, 1)]);
    });

    testWidgets('a shell approval trusts its command and approves', (
      tester,
    ) async {
      final session = asking(
        approvalWith(
          commands: const [
            ['git', 'status'],
          ],
        ),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      session.sent.clear();
      await tester.tap(find.byKey(const Key('approval-trust')));
      await tester.pumpAndSettle();
      expect(find.text('Trust and approve'), findsOneWidget);
      await tester.tap(find.byKey(const Key('trust-confirm')));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentTrustAndApprove(
          sessionId: 's1',
          approvalId: 'a1',
          rules: [
            ['git', 'status'],
          ],
        ),
      ]);
    });

    testWidgets('cancelling trust sends nothing', (tester) async {
      final session = asking(
        approvalWith(
          commands: const [
            ['git', 'status'],
          ],
        ),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      session.sent.clear();
      await tester.tap(find.byKey(const Key('approval-trust')));
      await tester.pumpAndSettle();
      expect(find.text('Trust command'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(find.text('Trust command'), findsNothing);
      expect(session.asked, isEmpty);
    });

    testWidgets('no trust without a shell command', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(approvalWith(callKey: 's:1')),
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('Approve'), findsOneWidget);
      expect(find.byKey(const Key('approval-trust')), findsNothing);
    });

    testWidgets('Deny and Approve share a row, the same size; Always allow is '
        'a link under them', (tester) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(
          approvalWith(
            rules: const ['Bash(rm:*) (project)', 'Bash(*) (session)'],
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      final deny = tester.getRect(find.byKey(const Key('approval-deny')));
      final approve = tester.getRect(find.byKey(const Key('approval-approve')));
      expect(deny.center.dy, approve.center.dy);
      expect(deny.size, approve.size);
      final always = tester.getRect(find.byKey(const Key('approval-always')));
      expect(always.top, greaterThanOrEqualTo(approve.bottom));
      expect(always.height, lessThan(approve.height));
    });

    testWidgets('a phone with the keyboard up: one button row, no overflow', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      tester.view.viewInsets = const FakeViewPadding(bottom: 330);
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(
          approvalWith(
            detail: List.filled(12, 'a long line of what it does').join('\n'),
            rules: const ['Bash(rm:*) (project)', 'Bash(*) (session)'],
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(tester.takeException(), isNull);
      final row = tester.getCenter(find.text('Approve')).dy;
      expect(tester.getCenter(find.text('Deny')).dy, row);
    });

    SessionApprovalView withPreview(int count) => approvalWith(
      title: r'$ ./deploy.sh',
      preview: lines([for (var i = 1; i <= count; i++) 'line $i']),
    );

    testWidgets('a preview on a phone with the keyboard up: the title and the '
        'buttons stay on screen, the preview scrolls between them', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      tester.view.viewInsets = const FakeViewPadding(bottom: 330);
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(withPreview(60)),
        timeline: holding([]),
        sent: [],
      );
      expect(tester.takeException(), isNull);
      final strip = tester.getRect(find.byKey(const Key('now-strip')));
      for (final fixed in [
        find.textContaining('deploy.sh'),
        find.text('Approve'),
        find.text('Deny'),
      ]) {
        final at = tester.getRect(fixed);
        expect(
          strip.contains(at.topLeft) && strip.contains(at.bottomRight),
          isTrue,
        );
      }
      // The last line waits below until scrolled to (the preview builds
      // lazily, so it may not be built yet).
      expect(find.text('line 60').hitTestable(), findsNothing);
    });

    testWidgets('scrolling the strip does not tint the app bar', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      tester.view.viewInsets = const FakeViewPadding(bottom: 330);
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(withPreview(60)),
        timeline: holding([]),
        sent: [],
      );
      // The app bar tints on what the scaffold's observer hears.
      final heard = <ScrollNotification>[];
      ScrollNotificationObserver.of(
        tester.element(find.byKey(const Key('now-strip'))),
      ).addListener(heard.add);
      await tester.drag(find.text('line 1'), const Offset(0, -80));
      await tester.pump();
      expect(heard, isEmpty);
    });

    testWidgets('the ask takes the strip\'s place of the step and Stop, with '
        'the waiting icon, over the composer', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          ask: AskViewApproval(approval: withPreview(1)),
          now: nowWith(
            state: AgentState.awaitingApproval,
            step: const NowStep(tool: 'Bash', text: 'cargo test'),
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      final strip = find.byKey(const Key('now-strip'));
      expect(
        find.descendant(of: strip, matching: find.byType(AgentStateIcon)),
        findsOneWidget,
      );
      expect(
        tester.widget<AgentStateIcon>(find.byType(AgentStateIcon)).state,
        AgentState.awaitingApproval,
      );
      expect(find.byKey(const Key('now-step')), findsNothing);
      expect(find.byKey(const Key('now-stop')), findsNothing);
      expect(
        tester.getBottomLeft(strip).dy,
        lessThanOrEqualTo(tester.getTopLeft(find.byType(Composer)).dy),
      );
    });

    testWidgets('Show in chat reveals the gated call, expanded and '
        'highlighted, until the approval is gone', (tester) async {
      final sent = <GuiIntent>[];
      final call = anyRow(
        's:1',
        RowKind.tool,
        r'$ rm -rf build',
        expandable: true,
        tool: shellFacts(r'$ rm -rf build', state: ToolState.running),
      );
      // Far above the newest rows: revealing it scrolls.
      final timeline = holding([
        call,
        for (var i = 0; i < 40; i++)
          anyRow('m:$i', RowKind.agentMessage, 'm$i'),
      ]);
      final session = asking(approvalWith(callKey: 's:1'));
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: timeline,
        sent: sent,
      );
      expect(find.byKey(const Key('timeline-highlight')), findsNothing);
      await tester.tap(find.text('Show in chat'));
      await tester.pump();
      expect(session.asked, [
        const SessionIntentShowCall(sessionId: 's1', key: 's:1'),
      ]);
      // Rust answers that the row shows: Dart scrolls to it, once.
      session.rowEffect = const RowEffectView(
        number: 1,
        key: 's:1',
        kind: RowEffectKindReveal(),
      );
      session.show();
      await tester.pumpAndSettle();
      // Scrolled up to it, the timeline stops following too.
      final highlight = find.byKey(const Key('timeline-highlight'));
      expect(highlight, findsOneWidget);
      expect(
        find.descendant(of: highlight, matching: find.byType(RowTile)),
        findsOneWidget,
      );
      expect(
        tester
            .widget<RowTile>(
              find.descendant(of: highlight, matching: find.byType(RowTile)),
            )
            .row
            .key,
        's:1',
      );
      expect(highlight.hitTestable(), findsOneWidget, reason: 'in view');

      // Answered and gone: the highlight goes with it.
      session.ask = null;
      session.show();
      await tester.pump();
      expect(highlight, findsNothing);
    });

    testWidgets('while it waits, the composer says a message waits for the '
        'turn', (tester) async {
      final session = asking(approvalWith(callKey: 's:1'));
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('Message for after this turn'), findsOneWidget);
      session.ask = null;
      session.show();
      await tester.pump();
      expect(find.text('Message for after this turn'), findsNothing);
      expect(find.text('Message the agent'), findsOneWidget);
    });

    testWidgets('a short panel leaves no gap under the composer', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(withPreview(1)),
        timeline: holding([]),
        sent: [],
      );
      expect(tester.getBottomLeft(find.byType(Composer)).dy, 780);
    });

    testWidgets('answered: the answer shows and the buttons go', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(
          approvalWith(
            answer: const GivenAnswerView(
              label: 'you approved · queued 14:02:11',
              outgoing: OutgoingView(
                state: OutgoingState.queued,
                label: 'queued',
              ),
            ),
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('you approved · queued 14:02:11'), findsOneWidget);
      expect(find.text('Approve'), findsNothing);
      // No call in the timeline to show.
      expect(find.text('Show in chat'), findsNothing);
    });

    testWidgets('an input the server lost is said up front', (tester) async {
      const lost =
          'the server could not store the full input: you are seeing a summary';
      SessionApprovalView withLost(String? said) =>
          approvalWith(title: 'a.txt', lost: said);
      final session = asking(withLost(lost));
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.text(lost), findsOneWidget);
      expect(find.byIcon(Icons.warning_amber_rounded), findsOneWidget);

      // Control: nothing lost, nothing said.
      session.ask = AskViewApproval(approval: withLost(null));
      session.show();
      await tester.pump();
      expect(find.text(lost), findsNothing);
      expect(find.byIcon(Icons.warning_amber_rounded), findsNothing);
    });

    testWidgets('an input the approval asked beyond the call is named', (
      tester,
    ) async {
      const asked = "approval input: differs from the call's · 2.0 KiB";
      SessionApprovalView withAsked(String? said) =>
          approvalWith(title: r'$ make', askedLabel: said);
      final session = asking(withAsked(asked));
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.text(asked), findsOneWidget);

      // Control: nothing asked beyond the call, nothing named.
      session.ask = AskViewApproval(approval: withAsked(null));
      session.show();
      await tester.pump();
      expect(find.text(asked), findsNothing);
    });
  });

  group('composer', () {
    Finder composer() => find.byType(TextField).last;

    IconButton sendButton(WidgetTester tester) => tester.widget<IconButton>(
      find.ancestor(
        of: find.byIcon(Icons.arrow_upward),
        matching: find.byType(IconButton),
      ),
    );

    testWidgets('it shows Rust\'s composer, and each edit and Send name the '
        'rev its field was filled at', (tester) async {
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        composer: composerWith(
          text: 'draft',
          rev: 4,
          canSend: true,
          unsavedNote: 'This draft could not be saved on this device.',
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('draft'), findsOneWidget);
      expect(
        find.text('This draft could not be saved on this device.'),
        findsOneWidget,
      );
      await tester.enterText(composer(), 'draft 2');
      expect(
        session.edits.last,
        const SessionIntentDraftEdited(
          sessionId: 's1',
          rev: 4,
          text: 'draft 2',
          cursorUtf16: 7,
        ),
      );
      await tester.tap(byTooltip('Send'));
      expect(session.asked, [const SessionIntentSend(sessionId: 's1', rev: 4)]);
    });

    testWidgets('before Rust answers the field takes no typing, and Send is '
        'off', (tester) async {
      final session = FakeSession()..answers = false;
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(tester.widget<TextField>(composer()).readOnly, isTrue);
      expect(sendButton(tester).onPressed, isNull);

      // Control: once Rust answers, it does.
      session.show();
      await tester.pumpAndSettle();
      expect(tester.widget<TextField>(composer()).readOnly, isFalse);
    });

    testWidgets('each edit is DraftEdited with a UTF-16 cursor', (
      tester,
    ) async {
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      await tester.enterText(composer(), 'a👋');
      expect(
        session.edits.last,
        const SessionIntentDraftEdited(
          sessionId: 's1',
          rev: 1,
          text: 'a👋',
          cursorUtf16: 3,
        ),
      );
      // Moving the cursor is an edit too.
      final field = tester.widget<TextField>(composer()).controller!;
      field.selection = const TextSelection.collapsed(offset: 1);
      expect(
        session.sent.last,
        const SessionIntentDraftEdited(
          sessionId: 's1',
          rev: 1,
          text: 'a👋',
          cursorUtf16: 1,
        ),
      );
    });

    testWidgets('scrolling the composer does not tint the app bar', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      // The app bar tints on what the scaffold's observer hears.
      final heard = <ScrollNotification>[];
      ScrollNotificationObserver.of(tester.element(composer()))
          .addListener(heard.add);
      await tester.enterText(
        composer(),
        List.generate(30, (i) => 'line $i').join('\n'),
      );
      await tester.pump();
      await tester.drag(composer(), const Offset(0, -80));
      await tester.pump();
      // It tints when content lies scrolled under it. (The timeline
      // reports its resize as the field grows; nothing is scrolled.)
      expect(heard.where((n) => n.metrics.extentBefore > 0), isEmpty);
    });

    testWidgets('on desktop Enter asks Rust to send and Shift+Enter does not', (
      tester,
    ) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        final session = await pumpSession(
          tester,
          screen: screenWith(),
          timeline: holding([]),
          sent: [],
        );
        // Enter adds no line, blank or not: Rust decides what it sends.
        await tester.tap(composer());
        await tester.enterText(composer(), '  ');
        session.sent.clear();
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        expect(session.asked, [
          const SessionIntentSend(sessionId: 's1', rev: 1),
        ]);
        expect(tester.widget<TextField>(composer()).controller!.text, '  ');

        await tester.enterText(composer(), 'hi');
        session.sent.clear();
        await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
        expect(session.asked, isEmpty);
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        expect(session.asked, [
          const SessionIntentSend(sessionId: 's1', rev: 1),
        ]);
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyP);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        expect(
          session.asked.last,
          const SessionIntentRecall(sessionId: 's1', older: true),
        );
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    testWidgets(
      'the input menu offers snippets, a file and the previous prompt',
      (tester) async {
        tall(tester);
        final session = await pumpSession(
          tester,
          screen: screenWith(),
          timeline: holding([]),
          sent: [],
        );
        await tester.tap(find.byKey(const Key('composer-menu')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('composer-snippets')), findsOneWidget);
        expect(find.byKey(const Key('attach-file')), findsOneWidget);
        expect(find.byKey(const Key('history-older')), findsOneWidget);
        expect(find.byType(BottomSheet), findsNothing);

        await tester.tap(find.byKey(const Key('history-older')));
        await tester.pumpAndSettle();
        expect(
          session.asked.last,
          const SessionIntentRecall(sessionId: 's1', older: true),
        );
      },
    );

    testWidgets(
      'on a phone the input menu is a sheet and recalls the previous prompt',
      (tester) async {
        tester.view.physicalSize = const Size(360, 780);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final session = await pumpSession(
          tester,
          screen: screenWith(),
          timeline: holding([]),
          sent: [],
        );
        await tester.tap(find.byKey(const Key('composer-menu')));
        await tester.pumpAndSettle();
        expect(find.byType(BottomSheet), findsOneWidget);

        await tester.tap(find.byKey(const Key('history-older')));
        await tester.pumpAndSettle();
        expect(
          session.asked.last,
          const SessionIntentRecall(sessionId: 's1', older: true),
        );
        expect(find.byType(BottomSheet), findsNothing);
      },
    );

    testWidgets('while browsing history the note row steps older and newer', (
      tester,
    ) async {
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        composer: composerWith(text: 'recalled', historyLabel: '2 of 5'),
        timeline: holding([]),
        sent: [],
      );
      expect(find.textContaining('2 of 5'), findsOneWidget);

      await tester.tap(find.byKey(const Key('history-older-step')));
      await tester.pumpAndSettle();
      expect(
        session.asked.last,
        const SessionIntentRecall(sessionId: 's1', older: true),
      );

      await tester.tap(find.byKey(const Key('history-newer-step')));
      await tester.pumpAndSettle();
      expect(
        session.asked.last,
        const SessionIntentRecall(sessionId: 's1', older: false),
      );

      // Not browsing, but the note row shows (a to-label): no step buttons.
      session.show(
        composer: composerWith(
          text: 'recalled',
          rev: 2,
          toLabel: 'to the main agent',
        ),
      );
      await tester.pumpAndSettle();
      expect(find.textContaining('to the main agent'), findsOneWidget);
      expect(find.byKey(const Key('history-older-step')), findsNothing);
      expect(find.byKey(const Key('history-newer-step')), findsNothing);
    });

    testWidgets('the send button is on while Rust says it can send, and its '
        'note says why not', (tester) async {
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      expect(sendButton(tester).onPressed, isNull);
      await tester.tap(byTooltip('Send'));
      expect(session.asked, isEmpty);

      // Rust says the text can go.
      session.show(composer: composerWith(text: 'hi', canSend: true));
      await tester.pumpAndSettle();
      expect(sendButton(tester).onPressed, isNotNull);
      await tester.tap(byTooltip('Send'));
      expect(
        session.asked.last,
        const SessionIntentSend(sessionId: 's1', rev: 1),
      );

      // Rust says it can't, and why.
      session.show(
        composer: composerWith(
          text: 'hi',
          canSend: false,
          sendNote: 'Too long to send: cut it down.',
        ),
      );
      await tester.pumpAndSettle();
      expect(sendButton(tester).onPressed, isNull);
      expect(find.text('Too long to send: cut it down.'), findsOneWidget);
    });

    testWidgets('a new rev overwrites the field, the same one does not', (
      tester,
    ) async {
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      await tester.enterText(composer(), 'mine');
      session.show(composer: composerWith(text: 'old', cursor: 0));
      await tester.pumpAndSettle();
      expect(find.text('mine'), findsOneWidget);
      session.sent.clear();
      session.show(
        composer: composerWith(
          text: 'recalled 👋',
          rev: 2,
          historyLabel: '2 of 5',
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('recalled 👋'), findsOneWidget);
      expect(find.text('2 of 5'), findsOneWidget);
      final field = tester.widget<TextField>(composer()).controller!;
      expect(field.selection.extentOffset, 11);
      // Taking Rust's text is not an edit to report back.
      expect(session.edits, isEmpty);
    });
  });

  testWidgets('search marks its UTF-16 ranges, past an emoji', (tester) async {
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([row('s:1', 'héllo 👋 wave'), row('s:2', 'no match')]),
      sent: sent,
    );
    session.search = const TimelineSearchView(
      query: 'w',
      countLabel: '1 of 1',
      wrapped: true,
      partialLabel: '3 outputs not downloaded',
      currentKey: 's:1',
      hits: [
        SearchHit(
          key: 's:1',
          // '👋 w': 👋 is two UTF-16 units at 6..8.
          text: [Utf16Range(start: 6, end: 10)],
          title: [],
          detail: [],
          lines: [],
        ),
      ],
    );
    session.show();
    await tester.pumpAndSettle();

    expect(find.text('1 of 1'), findsOneWidget);
    expect(
      find.text('search wrapped · 3 outputs not downloaded'),
      findsOneWidget,
    );
    final marked = <String>[];
    for (final text in tester.widgetList<RichText>(find.byType(RichText))) {
      text.text.visitChildren((span) {
        if (span is TextSpan &&
            span.text != null &&
            span.style?.backgroundColor != null) {
          marked.add(span.text!);
        }
        return true;
      });
    }
    expect(marked, ['👋 w']);

    // n steps older from the timeline, which the opened bar handed focus to.
    await tester.sendKeyEvent(LogicalKeyboardKey.keyN);
    expect(
      session.asked.last,
      const SessionIntentStepSearch(sessionId: 's1', older: true),
    );

    // ↑ steps older; Esc closes. The tap focuses the read-only bar (and asks
    // for the search page, which the test does not check here).
    await tester.tap(find.byType(TextField).first);
    await tester.pump();
    session.sent.clear();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    expect(
      session.asked.last,
      const SessionIntentStepSearch(sessionId: 's1', older: true),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    expect(session.asked.last, const SessionIntentCloseSearch(sessionId: 's1'));
  });

  testWidgets('scrolling away from the newest row stops following, and back '
      'starts again', (tester) async {
    final timeline = holding([
      for (var i = 0; i < 60; i++) row('s:$i', 'row $i'),
    ]);
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: timeline,
      sent: sent,
    );
    expect(sent, [const GuiIntentFollowingChanged(following: true)]);
    expect(find.text('row 59'), findsOneWidget);

    await tester.drag(find.byType(ListView), const Offset(0, 400));
    await tester.pumpAndSettle();
    expect(sent.last, const GuiIntentFollowingChanged(following: false));
    expect(byTooltip('Jump to newest'), findsOneWidget);

    // New rows do not move a view scrolled back: the rows in view stay put.
    final newest = [
      for (var i = 59; i >= 0; i--)
        if (find.text('row $i').hitTestable().evaluate().isNotEmpty) i,
    ].first;
    final shown = find.text('row $newest');
    final where = tester.getTopLeft(shown);
    session.show(rows: [...timeline, row('s:60', 'row 60')]);
    await tester.pumpAndSettle();
    expect(tester.getTopLeft(shown), where);

    await tester.drag(find.byType(ListView), const Offset(0, -4000));
    await tester.pumpAndSettle();
    expect(sent.last, const GuiIntentFollowingChanged(following: true));
    expect(
      sent.whereType<GuiIntentFollowingChanged>().length,
      3,
      reason: 'only changes are sent',
    );

    // Following, a new row scrolls into view.
    session.show(
      rows: [...timeline, row('s:60', 'row 60'), row('s:61', 'row 61')],
    );
    await tester.pumpAndSettle();
    expect(find.text('row 61'), findsOneWidget);
  });

  testWidgets('the keyboard opening keeps the newest row in view', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(360, 780)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([for (var i = 0; i < 60; i++) row('s:$i', 'row $i')]),
      sent: [],
    );
    final list = find.byType(ListView);
    bool inView(String text) {
      final box = tester.getRect(list);
      final rect = tester.getRect(find.text(text));
      return rect.top >= box.top && rect.bottom <= box.bottom;
    }

    expect(inView('row 59'), isTrue);

    tester.view.viewInsets = const FakeViewPadding(bottom: 330);
    await tester.pumpAndSettle();
    expect(inView('row 59'), isTrue);
  });

  testWidgets('the current match scrolls into view, far from the end', (
    tester,
  ) async {
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([for (var i = 0; i < 200; i++) row('s:$i', 'row $i')]),
      sent: sent,
    );
    expect(find.text('row 3'), findsNothing);
    session.search = const TimelineSearchView(
      query: 'row 3',
      countLabel: '1 of 11',
      wrapped: false,
      currentKey: 's:3',
      hits: [],
    );
    session.show();
    await tester.pumpAndSettle();
    expect(
      find.descendant(of: find.byType(ListView), matching: find.text('row 3')),
      findsOneWidget,
    );
    expect(sent.last, const GuiIntentFollowingChanged(following: false));
  });

  testWidgets('Ctrl+F opens a search; Ctrl+X interrupts', (tester) async {
    final session = FakeSession();
    var searches = 0;
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([row('s:1', 'a')]),
      sent: [],
      onSearch: () => searches++,
    );
    await tester.tap(find.text('a'));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyF);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(searches, 1);
    expect(session.asked, [const SessionIntentInterrupt(sessionId: 's1')]);
  });

  testWidgets('tapping the open search bar opens the scoped search page', (
    tester,
  ) async {
    var searches = 0;
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([row('s:1', 'row 1')]),
      onSearch: () => searches++,
      sent: sent,
    );
    session.search = const TimelineSearchView(
      query: 'row',
      countLabel: '1 of 1',
      wrapped: false,
      currentKey: 's:1',
      hits: [],
    );
    session.show();
    await tester.pumpAndSettle();
    final field = find.byType(TextField).first;
    expect(tester.widget<TextField>(field).readOnly, isTrue);
    expect(
      tester.widget<TextField>(field).controller!.text,
      'row',
      reason: 'the bar shows the query',
    );
    await tester.tap(field);
    await tester.pump();
    expect(searches, 1);
  });

  testWidgets('opening the bar hands focus to the timeline', (tester) async {
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([row('s:1', 'row 1')]),
      sent: sent,
    );
    session.search = const TimelineSearchView(
      query: 'row',
      countLabel: '1 of 1',
      wrapped: false,
      currentKey: 's:1',
      hits: [],
    );
    session.show();
    await tester.pumpAndSettle();
    session.sent.clear();
    await tester.sendKeyEvent(LogicalKeyboardKey.keyN);
    expect(session.asked, [
      const SessionIntentStepSearch(sessionId: 's1', older: true),
    ]);
  });

  testWidgets('a search open at mount hands focus to the timeline', (
    tester,
  ) async {
    const search = TimelineSearchView(
      query: 'row',
      countLabel: '1 of 1',
      wrapped: false,
      currentKey: 's:1',
      hits: [],
    );
    final sent = <GuiIntent>[];
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([row('s:1', 'row 1')]),
      search: search,
      sent: sent,
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.keyN);
    expect(session.asked, [
      const SessionIntentStepSearch(sessionId: 's1', older: true),
    ]);
  });

  testWidgets('Stop only while there is a turn and none on its way', (
    tester,
  ) async {
    final session = FakeSession(now: nowWith(canInterrupt: false));
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([row('s:1', 'a')]),
      sent: [],
    );
    Future<void> show(NowStrip now) async {
      session.show(now: now);
      await tester.pumpAndSettle();
    }

    Future<void> ctrlX() async {
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    }

    final stop = find.byKey(const Key('now-stop'));
    await tester.tap(find.text('a'));
    expect(stop, findsNothing, reason: 'nothing to stop');
    await ctrlX();
    expect(session.asked, isEmpty, reason: 'agent idle');

    await show(nowWith(interruptBusy: true));
    // Still, not a spinner: offline it can wait as long as the link is down.
    expect(
      find.descendant(of: stop, matching: find.byIcon(Icons.hourglass_top)),
      findsOneWidget,
    );
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(byTooltip('Stopping…'), findsOneWidget);
    await tester.tap(stop);
    await ctrlX();
    expect(session.asked, isEmpty, reason: 'on its way');

    await show(nowWith(interruptRefusal: 'the server could not take it'));
    expect(
      byTooltip('Stop failed: the server could not take it'),
      findsOneWidget,
    );
    expect(find.textContaining('interrupt'), findsNothing);
    await ctrlX();
    expect(session.asked, [
      const SessionIntentInterrupt(sessionId: 's1'),
    ], reason: 'a failed interrupt can be tried again');
    session.sent.clear();
    await tester.tap(stop);
    expect(session.asked, [
      const SessionIntentInterrupt(sessionId: 's1'),
    ], reason: 'and so can its Stop');
  });

  testWidgets('a refusal that arrives is said once in a snack bar', (
    tester,
  ) async {
    // Already refused when the page opened: not news.
    final session = FakeSession(now: nowWith(interruptRefusal: 'old news'));
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    expect(find.byType(SnackBar), findsNothing);
    Future<void> show(NowStrip now) async {
      session.show(now: now);
      await tester.pumpAndSettle();
    }

    AgentSettingsView refusing({String? mode, String? model}) =>
        AgentSettingsView(
          modeLabel: 'ask',
          modelLabel: 'Sonnet',
          effortLabel: 'effort medium',
          pillLabel: askAgent.pillLabel,
          pillShort: askAgent.pillShort,
          modeRefusal: mode,
          modelRefusal: model,
          modes: askAgent.modes,
          models: askAgent.models,
          efforts: askAgent.efforts,
        );
    Finder snack(String text) =>
        find.descendant(of: find.byType(SnackBar), matching: find.text(text));
    Future<void> dismiss() async {
      await tester.tap(find.byIcon(Icons.close));
      await tester.pumpAndSettle();
    }

    await show(nowWith(interruptRefusal: 'the server could not take it'));
    expect(snack('Stop failed: the server could not take it'), findsOneWidget);
    await dismiss();
    // The same refusal again, as on any rebuild: said once.
    await show(nowWith(interruptRefusal: 'the server could not take it'));
    expect(find.byType(SnackBar), findsNothing);
    // It stays on Stop.
    expect(
      byTooltip('Stop failed: the server could not take it'),
      findsOneWidget,
    );

    await show(nowWith());
    session.show(agent: refusing(mode: 'bypass refused: not launched for it'));
    await tester.pumpAndSettle();
    expect(snack('bypass refused: not launched for it'), findsOneWidget);
    await dismiss();
    session.show(
      agent: refusing(
        mode: 'bypass refused: not launched for it',
        model: 'bogus refused: unknown model',
      ),
    );
    await tester.pumpAndSettle();
    expect(snack('bogus refused: unknown model'), findsOneWidget);
    expect(snack('bypass refused: not launched for it'), findsNothing);
    await dismiss();
    // The pill keeps both, a line each.
    expect(
      byTooltip(
        'bypass refused: not launched for it\nbogus refused: unknown model',
      ),
      findsOneWidget,
    );
  });

  testWidgets('no progress bar runs while the agent works', (tester) async {
    await pumpSession(
      tester,
      screen: screenWith(),
      session: FakeSession(now: nowWith(state: AgentState.working)),
      timeline: holding([row('s:1', 'first row')]),
      sent: <GuiIntent>[],
    );
    expect(find.byType(LinearProgressIndicator), findsNothing);
  });

  testWidgets('Stop agent is offered while there is an agent to stop', (
    tester,
  ) async {
    final session = FakeSession();
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    Future<void> open(SessionFrameView frame) async {
      session.show(frame: frame);
      await tester.pumpAndSettle();
      await openPanel(tester);
    }

    const stopped = 'Already stopped · a message restarts it';
    await open(frameWith(canStop: false, stopLabel: stopped));
    expect(find.text(stopped), findsOneWidget);
    await tapInPanel(tester, 'Stop agent');
    expect(session.asked, isEmpty);
    await tester.tapAt(Offset.zero);
    await tester.pumpAndSettle();

    // A stop that failed can be tried again.
    for (final label in [null, 'stop failed: offline']) {
      session.sent.clear();
      await open(frameWith(stopLabel: label));
      expect(find.text(stopped), findsNothing);
      if (label != null) expect(find.text(label), findsOneWidget);
      await tapInPanel(tester, 'Stop agent');
      expect(session.asked, [
        const SessionIntentStopAgent(sessionId: 's1'),
      ], reason: '$label');
    }
  });

  testWidgets('New session here is off where none can be made', (tester) async {
    final session = FakeSession(frame: frameWith(canCreateHere: false));
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    await openPanel(tester);
    await tapInPanel(tester, 'New session here');
    expect(session.asked, isEmpty);
    expect(find.byType(BottomSheet), findsOneWidget);
  });

  group('the view tabs', () {
    Finder tab(String label) => find.descendant(
      of: find.byKey(const Key('view-tabs')),
      matching: find.text(label),
    );

    testWidgets('Screen shows only where the server drives screens, and the '
        'App screen entry is gone from the panel', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(shown: tabsWith(shell: true)),
        timeline: holding([]),
        sent: [],
      );
      expect(tab('Chat'), findsOneWidget);
      expect(tab('Shell'), findsOneWidget);
      expect(tab('Screen'), findsNothing);
      // Positive control: the same page where the server drives screens.
      await tester.pumpWidget(const SizedBox());
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(shown: tabsWith(shell: true, screen: true)),
        timeline: holding([]),
        sent: [],
      );
      expect(tab('Screen'), findsOneWidget);
      await openPanel(tester);
      expect(find.text('App screen'), findsNothing);
    });

    testWidgets('a tap asks for its view, and the body and the tab row follow '
        'the view Rust sends; the Now strip stays in each', (tester) async {
      final session = FakeSession(shown: tabsWith(shell: true, screen: true));
      Future<void> show(SessionViewKind view) async {
        session.show(shown: tabsWith(view: view, shell: true, screen: true));
        await tester.pumpAndSettle();
      }

      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([row('s:1', 'from the agent')]),
        sent: [],
      );
      expect(find.byType(TimelineView), findsOneWidget);
      expect(find.byType(ShellView), findsNothing);
      expect(find.byType(AppScreenView), findsNothing);
      expect(find.byType(NowStripView), findsOneWidget);
      expect(byTooltip('Search (Ctrl+F)'), findsOneWidget);
      // The tab shown sends nothing: only another one does.
      for (final (label, view) in [
        ('Shell', SessionViewKind.shell),
        ('Screen', SessionViewKind.screen),
      ]) {
        await tester.tap(tab(label));
        await tester.pump();
        expect(
          session.asked.last,
          SessionIntentShowView(sessionId: 's1', view: view),
          reason: label,
        );
      }

      await show(SessionViewKind.shell);
      await tester.tap(tab('Chat'));
      await tester.pump();
      expect(
        session.asked.last,
        const SessionIntentShowView(
          sessionId: 's1',
          view: SessionViewKind.chat,
        ),
      );
      expect(find.byType(ShellView), findsOneWidget);
      expect(find.byType(TimelineView), findsNothing);
      expect(find.byType(NowStripView), findsOneWidget);
      // Search is the timeline's.
      expect(byTooltip('Search (Ctrl+F)'), findsNothing);

      await show(SessionViewKind.screen);
      expect(find.byType(AppScreenView), findsOneWidget);
      expect(find.byType(TimelineView), findsNothing);
      expect(find.byType(NowStripView), findsOneWidget);
    });

    testWidgets('a lone Chat tab is left out, but Search stays', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      expect(find.byKey(const Key('view-tabs')), findsNothing);
      expect(byTooltip('Search (Ctrl+F)'), findsOneWidget);
    });

    testWidgets('a subagent\'s view has no tab row', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        subagent: 'call-1',
        session: FakeSession(shown: shownSubagent(subagentHeader('call-1'))),
        timeline: holding([]),
        sent: [],
      );
      expect(find.byKey(const Key('view-tabs')), findsNothing);
      expect(byTooltip('Search (Ctrl+F)'), findsNothing);
      // Positive control: the main view has one.
      await tester.pumpWidget(const SizedBox());
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(shown: tabsWith(shell: true)),
        timeline: holding([]),
        sent: [],
      );
      expect(find.byKey(const Key('view-tabs')), findsOneWidget);
    });

    testWidgets('a subagent\'s page opens on its call; its back goes back', (
      tester,
    ) async {
      final session = FakeSession(
        shown: shownSubagent(subagentHeader('call-1')),
      );
      var backs = 0;
      await pumpSession(
        tester,
        screen: screenWith(),
        subagent: 'call-1',
        session: session,
        timeline: holding([]),
        sent: [],
        onBack: () => backs++,
      );
      expect(
        session.sent.whereType<SessionIntentOpen>().map(
          (open) => open.subagent,
        ),
        ['call-1'],
      );
      await tester.tap(find.byType(BackButton));
      await tester.pump();
      expect(backs, 1);
    });

    testWidgets('Ctrl+X stops the shell in the Shell tab and interrupts in '
        'Chat', (tester) async {
      final sent = <GuiIntent>[];
      final session = FakeSession();
      Future<void> ctrlX(SessionViewKind view) async {
        await pumpSession(
          tester,
          screen: screenWith(),
          session: session,
          timeline: holding([]),
          sent: sent,
        );
        session.show(shown: tabsWith(view: view, shell: true));
        await tester.pumpAndSettle();
        // The keyboard in the empty composer: nothing to cut there.
        await tester.tap(
          find.descendant(
            of: find.byType(Composer),
            matching: find.byType(TextField),
          ),
        );
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      }

      await ctrlX(SessionViewKind.shell);
      expect(session.asked, [const SessionIntentStopShell(sessionId: 's1')]);
      await ctrlX(SessionViewKind.chat);
      expect(session.asked, [
        const SessionIntentStopShell(sessionId: 's1'),
        const SessionIntentInterrupt(sessionId: 's1'),
      ]);
    });
  });

  group('contexts', () {
    final two = [
      contextRow('c1', 'start · fix the test'),
      contextRow('c2', 'velvet walrus', current: true),
    ];

    /// Opens the panel on [contexts]; what is sent by the channel is the
    /// session's `asked`, the rest `sent`.
    Future<({List<GuiIntent> sent, FakeSession session})> openOn(
      WidgetTester tester, [
      ContextsView? contexts,
    ]) async {
      final sent = <GuiIntent>[];
      final session = FakeSession(contexts: contexts);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: sent,
      );
      await openPanel(tester);
      return (sent: sent, session: session);
    }

    testWidgets('New context is off while Rust says there is nothing to '
        'clear', (tester) async {
      final (sent: _, :session) = await openOn(tester);
      expect(find.text('This context is empty'), findsOneWidget);
      await tapInPanel(tester, 'New context');
      expect(session.asked, isEmpty);
    });

    testWidgets('New context sends once Rust offers it', (tester) async {
      final (sent: _, :session) = await openOn(
        tester,
        contextsWith(canStart: true, startLabel: "Clear the agent's context"),
      );
      expect(find.text("Clear the agent's context"), findsOneWidget);
      await tapInPanel(tester, 'New context');
      expect(session.asked, [const SessionIntentNewContext(sessionId: 's1')]);
    });

    testWidgets('a new context and a switch on their way say so', (
      tester,
    ) async {
      await openOn(
        tester,
        contextsWith(
          startLabel: 'new context queued',
          switchLabel: 'switch queued',
        ),
      );
      expect(find.text('new context queued'), findsOneWidget);
      expect(find.text('switch queued'), findsOneWidget);
    });

    testWidgets('the picker lists contexts; switching sends the intent, '
        'the current one offers no switch', (tester) async {
      final (sent: _, :session) = await openOn(tester, contextsWith(rows: two));
      await tapInPanel(tester, 'Switch context…');
      final picker = find.byType(AlertDialog);
      expect(find.text('start · fix the test'), findsOneWidget);
      expect(
        find.descendant(of: picker, matching: find.text('velvet walrus')),
        findsOneWidget,
      );
      expect(find.text('Switch'), findsOneWidget, reason: 'not on current');
      await tester.tap(find.text('Switch'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentSwitchContext(sessionId: 's1', contextId: 'c1'),
      ]);
    });

    testWidgets('moving asks first; cancelling sends nothing, confirming '
        'sends the intent; a row that cannot move has no enabled action', (
      tester,
    ) async {
      final (sent: _, :session) = await openOn(
        tester,
        contextsWith(
          rows: [
            contextRow('c1', 'start · fix the test', canMove: true),
            contextRow(
              'c2',
              'velvet walrus',
              current: true,
              moveRefusal: "can't move yet: it needs an answered turn",
            ),
          ],
        ),
      );
      await tapInPanel(tester, 'Switch context…');
      final buttons = find.widgetWithText(TextButton, 'Move to new session');
      expect(buttons, findsNWidgets(2));
      expect(tester.widget<TextButton>(buttons.last).onPressed, isNull);
      expect(tester.widget<TextButton>(buttons.first).onPressed, isNotNull);

      await tester.tap(buttons.first);
      await tester.pumpAndSettle();
      expect(
        find.text('Move start · fix the test to a new session?'),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(session.asked, isEmpty);

      await tester.tap(buttons.first);
      await tester.pumpAndSettle();
      await tester.tap(find.widgetWithText(TextButton, 'Move'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentMoveContext(sessionId: 's1', contextId: 'c1'),
      ]);
    });

    testWidgets('a moved row names where it went and Open opens that '
        'session; Switch is not offered', (tester) async {
      final (:sent, :session) = await openOn(
        tester,
        contextsWith(
          rows: [
            contextRow(
              'c1',
              'start',
              movedTo: 's2',
              movedLabel: 'moved → “forked”',
            ),
            contextRow('c2', 'velvet walrus', current: true),
          ],
        ),
      );
      await tapInPanel(tester, 'Switch context…');
      expect(find.text('moved → “forked”'), findsOneWidget);
      expect(find.text('Switch'), findsNothing);
      expect(find.text('Move to new session'), findsOneWidget, reason: 'c2');
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      expect(sent.whereType<GuiIntentAct>(), [
        const GuiIntentAct(action: ActionIntentOpenSession(sessionId: 's2')),
      ]);
      expect(session.asked, isEmpty);
    });

    testWidgets('Discard move names its context, only on a row that has one', (
      tester,
    ) async {
      final (sent: _, :session) = await openOn(
        tester,
        contextsWith(
          rows: [
            contextRow('c1', 'start', canDiscardMove: true),
            contextRow('c2', 'velvet walrus', current: true),
          ],
        ),
      );
      await tapInPanel(tester, 'Switch context…');
      expect(find.text('Discard move'), findsOneWidget);
      await tester.tap(find.text('Discard move'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentDiscardMove(sessionId: 's1', contextId: 'c1'),
      ]);
    });

    testWidgets('View sends its context, and is off for what already shows', (
      tester,
    ) async {
      final (sent: _, :session) = await openOn(tester, contextsWith(rows: two));
      await tapInPanel(tester, 'Switch context…');
      final views = find.widgetWithText(TextButton, 'View');
      expect(
        [for (final view in tester.widgetList<TextButton>(views)) view.enabled],
        [true, false],
      );
      await tester.tap(views.first);
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentViewContext(sessionId: 's1', contextId: 'c1'),
      ]);
    });

    testWidgets("viewing shows Rust's hint; the panel has the way back", (
      tester,
    ) async {
      const hint = 'Viewing start — messages go to velvet walrus';
      final (sent: _, :session) = await openOn(tester);
      expect(find.text('Show all'), findsNothing, reason: 'not viewing');
      await tester.tapAt(Offset.zero);
      await tester.pumpAndSettle();

      session.show(
        contexts: contextsWith(rows: two, viewingHint: hint),
      );
      await tester.pumpAndSettle();
      expect(find.text(hint), findsOneWidget, reason: 'the banner');
      expect(find.text('Show all'), findsNothing, reason: 'in the panel');
      await openPanel(tester);
      // The current context, then the hint again with its way back.
      expect(
        find.descendant(
          of: find.byType(BottomSheet),
          matching: find.text('velvet walrus'),
        ),
        findsOneWidget,
      );
      expect(find.text(hint), findsNWidgets(2));
      await tapInPanel(tester, 'Show all');
      expect(session.asked, [const SessionIntentViewContext(sessionId: 's1')]);
    });
  });

  testWidgets('a steps row shows what it folds and a tap unfolds or folds it', (
    tester,
  ) async {
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([
        anyRow(
          'g:1',
          RowKind.steps,
          'read link.rs, searched ProtocolMismatch',
          expandable: true,
          stepsLabel: '2 steps',
        ),
        anyRow(
          'g:5',
          RowKind.steps,
          'Hide 1 step',
          expandable: true,
          expanded: true,
        ),
      ]),
      sent: [],
    );
    expect(find.text('2 steps'), findsOneWidget);
    expect(find.byIcon(Icons.chevron_right), findsOneWidget);
    expect(find.byIcon(Icons.expand_more), findsOneWidget);

    await tester.tap(find.text('read link.rs, searched ProtocolMismatch'));
    expect(
      session.asked.last,
      const SessionIntentUnfoldSteps(sessionId: 's1', key: 'g:1', unfold: true),
    );
    await tester.tap(find.text('Hide 1 step'));
    expect(
      session.asked.last,
      const SessionIntentUnfoldSteps(
        sessionId: 's1',
        key: 'g:5',
        unfold: false,
      ),
    );
    expect(session.asked.whereType<SessionIntentExpandItem>(), isEmpty);
  });

  testWidgets('a folded run with a step not over shows its state in place '
      'of the chevron', (tester) async {
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([
        anyRow(
          'g:1',
          RowKind.steps,
          'read link.rs, ran cargo test',
          expandable: true,
          stepsLabel: '2 steps',
          stepsState: ToolState.running,
        ),
        anyRow(
          'g:5',
          RowKind.steps,
          'ran git push',
          expandable: true,
          stepsLabel: '1 step',
          stepsState: ToolState.needsApproval,
        ),
      ]),
      sent: [],
    );
    expect(find.byIcon(Icons.play_arrow_rounded), findsOneWidget);
    expect(find.byIcon(Icons.warning_amber_rounded), findsOneWidget);
    expect(find.byIcon(Icons.chevron_right), findsNothing);
    await tester.tap(find.text('read link.rs, ran cargo test'));
    expect(
      session.asked.last,
      const SessionIntentUnfoldSteps(sessionId: 's1', key: 'g:1', unfold: true),
    );
  });

  testWidgets('the safety check is turned on and off from the agent '
      'settings, and only there', (tester) async {
    bool switchedOn() => tester
        .widget<SwitchListTile>(find.byKey(const Key('agent-settings-safety')))
        .value;
    final session = FakeSession();
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    expect(byTooltip('Safety check'), findsNothing, reason: 'not in the bar');
    // Off: the pill shows the safety-off icon.
    expect(find.byKey(const Key('agent-settings-safety-off')), findsOneWidget);
    await openAgentSettings(tester);
    expect(switchedOn(), isFalse);
    await tester.tap(find.byKey(const Key('agent-settings-safety')));
    await tester.pumpAndSettle();
    expect(find.byType(BottomSheet), findsNothing);
    expect(find.text('safety check off'), findsOneWidget);
    expect(
      find.textContaining('Skywave approves a shell command'),
      findsOneWidget,
    );
    await tester.tap(find.text('Close'));
    await tester.pumpAndSettle();
    expect(session.asked, isEmpty);

    await openSetting(tester, 'safety');
    await tester.tap(find.text('Turn on'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentSetSafetyCheck(sessionId: 's1', on: true),
    );

    session.show(
      safetyCheck: const SafetyCheckView(
        label: 'safety check on',
        turnOn: false,
        on: true,
        pending: false,
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('agent-settings-safety-off')), findsNothing);
    await openAgentSettings(tester);
    expect(switchedOn(), isTrue);
    await tester.tap(find.byKey(const Key('agent-settings-safety')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Turn off'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentSetSafetyCheck(sessionId: 's1', on: false),
    );
  });

  testWidgets('a refused safety check shows why', (tester) async {
    const refusal = 'safety check on failed: offline';
    const refused = SafetyCheckView(
      label: 'safety check off',
      refusal: refusal,
      turnOn: true,
      on: false,
      pending: false,
    );
    final session = FakeSession();
    Finder snack(String text) =>
        find.descendant(of: find.byType(SnackBar), matching: find.text(text));

    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    expect(find.byType(SnackBar), findsNothing);

    session.show(safetyCheck: refused);
    await tester.pumpAndSettle();
    expect(snack(refusal), findsOneWidget);
    await tester.tap(find.byIcon(Icons.close));
    await tester.pumpAndSettle();

    // The same refusal again, as on any rebuild: said once.
    session.show(safetyCheck: refused);
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsNothing);

    // It stays on the pill and on the switch's row.
    expect(byTooltip(refusal), findsOneWidget);
    await openAgentSettings(tester);
    expect(
      find.descendant(
        of: find.byKey(const Key('agent-settings-safety')),
        matching: find.textContaining(refusal, findRichText: true),
      ),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('agent-settings-safety')));
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(AlertDialog),
        matching: find.text(refusal),
      ),
      findsOneWidget,
    );
  });

  testWidgets('the panel sums up the usage and All details opens the session '
      'info; the Now strip\'s usage opens nothing', (tester) async {
    final sent = <GuiIntent>[];
    var details = 0;
    await pumpSession(
      tester,
      onSearch: () {},
      onDetails: () => details++,
      screen: screenWith(),
      session: FakeSession(
        now: nowWith(
          canInterrupt: false,
          usageLabel: r'2m 41s · 41k ctx · $1.27',
        ),
        frame: frameWith(
          usage: const [
            InfoFieldView(label: 'Last turn', value: r'$0.04'),
            InfoFieldView(label: 'Session cost', value: r'$1.27'),
          ],
        ),
      ),
      timeline: holding([]),
      sent: sent,
    );
    await tester.tap(find.byKey(const Key('now-usage')));
    await tester.pumpAndSettle();
    expect(sent.whereType<GuiIntentAct>(), isEmpty);
    await openPanel(tester);
    // One figure a row, its label beside it.
    final usage = find.byKey(const Key('panel-usage'));
    for (final text in ['Last turn', r'$0.04', 'Session cost', r'$1.27']) {
      expect(
        find.descendant(of: usage, matching: find.text(text)),
        findsOneWidget,
        reason: text,
      );
    }
    await tapInPanel(tester, 'All details');
    expect(details, 1);
    expect(sent.whereType<GuiIntentAct>(), isEmpty);
    expect(find.byType(BottomSheet), findsNothing, reason: 'it closed');
  });

  testWidgets('the panel archives an active session and unarchives an '
      'archived one', (tester) async {
    final session = FakeSession();
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    for (final (label, title, archived) in [
      (null, 'Archive', true),
      ('archived · a message brings it back', 'Unarchive', false),
    ]) {
      session.show(frame: frameWith(archivedLabel: label));
      await tester.pumpAndSettle();
      await openPanel(tester);
      await tapInPanel(tester, title);
      expect(
        session.asked.last,
        SessionIntentSetArchived(sessionId: 's1', archived: archived),
        reason: title,
      );
    }
  });

  testWidgets('header actions and the archived strip', (tester) async {
    var workdirs = 0;
    final session = FakeSession(
      frame: frameWith(
        usage: const [
          InfoFieldView(label: 'Last turn', value: r'12.4s · $0.04'),
        ],
        archivedLabel: 'archived · a message brings it back',
      ),
    );
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
      onWorkdir: () => workdirs++,
    );
    expect(find.text('archived · a message brings it back'), findsOneWidget);
    await tester.tap(find.byKey(const Key('now-stop')));
    expect(session.asked, [const SessionIntentInterrupt(sessionId: 's1')]);
    await openPanel(tester);
    await tester.tap(find.widgetWithText(TextButton, 'Open'));
    await tester.pumpAndSettle();
    expect(workdirs, 1);
    expect(find.byType(BottomSheet), findsNothing, reason: 'it closed');
  });

  group('the rename', () {
    final field = find.byKey(const Key('rename-field'));

    Future<FakeSession> open(WidgetTester tester) async {
      final session = FakeSession(
        frame: frameWith(title: 'work', renameInitial: 'my work'),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      await openPanel(tester);
      await tester.tap(byTooltip('Rename'));
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsNothing, reason: 'it closed');
      expect(find.text('Rename session'), findsOneWidget);
      return session;
    }

    testWidgets('is asked for from the panel, starts from the name and keeps '
        'what is typed; Rename sends it and closes', (tester) async {
      final session = await open(tester);
      expect(tester.widget<TextField>(field).controller!.text, 'my work');
      await tester.enterText(field, 'better');
      session.show(frame: frameWith(renameInitial: 'from elsewhere'));
      await tester.pumpAndSettle();
      expect(tester.widget<TextField>(field).controller!.text, 'better');
      expect(session.asked, isEmpty);

      await tester.tap(find.widgetWithText(FilledButton, 'Rename'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentRename(sessionId: 's1', name: 'better'),
      ]);
      expect(find.text('Rename session'), findsNothing);
    });

    testWidgets('Cancel sends nothing', (tester) async {
      final session = await open(tester);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(find.text('Rename session'), findsNothing);
      expect(session.asked, isEmpty);
    });

    testWidgets('goes when the page shows another session', (tester) async {
      final session = await open(tester);
      await pumpSession(
        tester,
        screen: screenWith().copyWith(sessionId: 's2'),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('Rename session'), findsNothing);
      expect(session.asked, isEmpty);
    });

    testWidgets('on its way shows by the title, in the error colour once it '
        'failed', (tester) async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.byType(StateBadge), findsNothing);
      final colors = Theme.of(tester.element(find.byType(SessionPage)))
          .colorScheme;
      for (final (label, failed, color) in [
        ('rename queued', false, colors.primary),
        ('rename failed: no', true, colors.error),
      ]) {
        session.show(
          frame: frameWith(
            rename: NoteView(label: label, failed: failed),
          ),
        );
        await tester.pumpAndSettle();
        final badge = tester.widget<StateBadge>(find.byType(StateBadge));
        expect((badge.label, badge.color), (label, color));
      }
    });
  });

  testWidgets('a panel action that failed says so on the page until the next '
      'one', (tester) async {
    final session = FakeSession();
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    const failure = 'The session could not be archived.';
    await openPanel(tester);
    await tapInPanel(tester, 'Archive');
    session.fail(failure);
    await tester.pumpAndSettle();
    expect(find.text(failure), findsOneWidget);
    session.show();
    await tester.pumpAndSettle();
    expect(
      find.text(failure),
      findsOneWidget,
      reason: 'a screen does not clear it',
    );

    await openPanel(tester);
    await tapInPanel(tester, 'New session here');
    expect(session.asked, const [
      SessionIntentSetArchived(sessionId: 's1', archived: true),
      SessionIntentCreateLike(sessionId: 's1'),
    ]);
    expect(find.text(failure), findsNothing);
  });

  testWidgets('before Rust answers the title is blank and the panel empty', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: SessionPage(
          channel: silentChannel(),
          onTop: true,
          link: silentLink(),
          screen: screenWith(),
          subagent: null,
          send: (_) {},
          onBack: () {},
          onSubagent: (_) {},
          onSearch: () {},
          onDetails: () {},
          onWorkdir: () {},
          onCrop: (_) {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('work'), findsNothing);
    await openPanel(tester);
    expect(find.byType(BottomSheet), findsOneWidget);
    expect(find.byType(SessionPanel), findsNothing);
  });

  testWidgets('before Rust answers neither the timeline nor a tab shows, and '
      'what is under the tab row does not move when it does', (tester) async {
    final session = FakeSession()..answers = false;
    final sent = <GuiIntent>[];
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([row('s:1', 'from the agent')]),
      sent: sent,
    );
    expect(find.byType(TimelineView), findsNothing);
    expect(find.byKey(const Key('view-tabs')), findsNothing);
    expect(byTooltip('Search (Ctrl+F)'), findsNothing);
    expect(sent, isEmpty, reason: 'no timeline says that it follows');
    final tabRow = find
        .byWidgetPredicate(
          (widget) => widget is SizedBox && widget.height == viewTabsHeight,
        )
        .first;
    final top = tester.getRect(find.byType(AppBar)).bottom;
    expect(tester.getRect(tabRow).top, top);
    expect(tester.getRect(tabRow).height, viewTabsHeight);

    session.show(shown: tabsWith(shell: true));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('view-tabs')), findsOneWidget);
    expect(find.text('from the agent'), findsOneWidget);
    expect(tester.getRect(find.byType(TimelineView)).top, top + viewTabsHeight);
  });

  testWidgets('the session\'s page keeps its own view when a subagent\'s '
      'comes', (tester) async {
    final session = FakeSession(shown: tabsWith(shell: true));
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: holding([]),
      sent: [],
    );
    session.show(
      shown: shownSubagent(subagentHeader('call-1')),
      frame: frameWith(title: 'of the subagent'),
    );
    await tester.pumpAndSettle();
    expect(find.text('Explore sync'), findsNothing);
    expect(find.text('of the subagent'), findsNothing);
    expect(find.text('work'), findsOneWidget);
    expect(find.byKey(const Key('view-tabs')), findsOneWidget);
    // Positive control: its own view is taken.
    session.show(
      shown: tabsWith(view: SessionViewKind.shell),
      frame: frameWith(title: 'renamed'),
    );
    await tester.pumpAndSettle();
    expect(find.text('renamed'), findsOneWidget);
    expect(find.byType(ShellView), findsOneWidget);
  });

  testWidgets('the header has no More menu and no Workdir: the title opens '
      'the session panel', (tester) async {
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: holding([]),
      sent: [],
    );
    expect(byTooltip('More'), findsNothing);
    expect(byTooltip('Workdir'), findsNothing);
    expect(
      find.descendant(
        of: find.byType(AppBar),
        matching: find.byType(PopupMenuButton<VoidCallback>),
      ),
      findsNothing,
    );
    // Too narrow to hold the panel beside the page: no button for it.
    expect(byTooltip('Session panel'), findsNothing);
    expect(find.byKey(const Key('session-panel-side')), findsNothing);
    await openPanel(tester);
    expect(find.byType(BottomSheet), findsOneWidget);
    expect(find.byType(SessionPanel), findsOneWidget);
  });

  testWidgets('the panel\'s sections come in order, the same as a sheet and '
      'beside the page', (tester) async {
    final screen = screenWith();
    final session = FakeSession(
      shown: tabsWith(screen: true),
      frame: frameWith(
        usage: const [InfoFieldView(label: 'Last turn', value: r'$0.04')],
      ),
      work: workWith(
        label: '1 background task',
        tasks: const [
          TaskRow(
            taskId: 't1',
            depth: 0,
            kindLabel: 'shell',
            title: 'npm test',
            canStop: true,
          ),
        ],
      ),
    );
    const order = [
      'work',
      '/home/me/skywave',
      'Background work · 1 background task',
      'npm test',
      'Usage',
      r'$0.04',
      'All details',
      'Context',
      'start',
      'New context',
      'Switch context…',
      'Session',
      'New session here',
      'Archive',
      'Stop agent',
    ];
    void inOrder(Finder within) {
      final tops = [
        for (final text in order)
          tester
              .getTopLeft(
                find.descendant(of: within, matching: find.text(text)),
              )
              .dy,
      ];
      for (var i = 1; i < tops.length; i++) {
        expect(tops[i], greaterThan(tops[i - 1]), reason: order[i]);
      }
    }

    Future<void> pump() => pumpSession(
      tester,
      screen: screen,
      session: session,
      timeline: holding([]),
      sent: [],
    );
    await pump();
    await openPanel(tester);
    inOrder(find.byType(SessionPanel));

    tester.view
      ..physicalSize = const Size(1600, 900)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pump();
    inOrder(find.byKey(const Key('session-panel-side')));
  });

  group('on a wide window', () {
    Future<void> wide(
      WidgetTester tester,
      List<GuiIntent> sent, {
      VoidCallback? onDetails,
    }) async {
      tester.view
        ..physicalSize = const Size(1600, 900)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: sent,
        onSearch: () {},
        onDetails: onDetails,
      );
    }

    final side = find.byKey(const Key('session-panel-side'));

    testWidgets('the panel shows beside the page; the header button hides '
        'and shows it, the title shows it', (tester) async {
      await wide(tester, []);
      expect(side, findsOneWidget, reason: 'open at first');
      expect(tester.getSize(side).width, sessionPanelWidth);
      expect(tester.getRect(side).right, 1600);
      IconButton toggle() => tester.widget<IconButton>(
        find.ancestor(
          of: byTooltip('Session panel'),
          matching: find.byType(IconButton),
        ),
      );
      expect(toggle().isSelected, isTrue);

      await tester.tap(byTooltip('Session panel'));
      await tester.pumpAndSettle();
      expect(side, findsNothing);
      expect(toggle().isSelected, isFalse);

      await openPanel(tester);
      expect(side, findsOneWidget);
      expect(find.byType(BottomSheet), findsNothing, reason: 'no sheet');

      await tester.tap(byTooltip('Session panel'));
      await tester.pumpAndSettle();
      await tester.tap(byTooltip('Session panel'));
      await tester.pumpAndSettle();
      expect(side, findsOneWidget);
    });

    testWidgets('the side panel is as tall as the page, even when its '
        'content is short', (tester) async {
      tester.view
        ..physicalSize = const Size(1600, 4000)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      expect(tester.getRect(side).top, 0);
      expect(tester.getSize(side).height, 4000);
    });

    testWidgets('the side panel stays open after an action', (tester) async {
      var details = 0;
      await wide(tester, [], onDetails: () => details++);
      await tester.tap(
        find.descendant(of: side, matching: find.text('All details')),
      );
      await tester.pumpAndSettle();
      expect(details, 1);
      expect(side, findsOneWidget);
    });
  });

  group('on a phone', () {
    Future<void> phone(
      WidgetTester tester,
      SessionScreen screen,
      List<GuiIntent> sent, {
      FakeSession? session,
    }) async {
      tester.view
        ..physicalSize = const Size(360, 780)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screen,
        session: session,
        timeline: holding([]),
        sent: sent,
      );
    }

    testWidgets('the header keeps the title and the workdir name; Stop is '
        'the strip\'s, without a key hint', (tester) async {
      await phone(tester, screenWith(), <GuiIntent>[]);
      expect(find.text('work'), findsOneWidget);
      expect(find.text('skywave'), findsOneWidget);
      expect(find.text('/home/me/skywave'), findsNothing);
      expect(
        find.descendant(
          of: find.byKey(const Key('now-strip')),
          matching: byTooltip('Stop'),
        ),
        findsOneWidget,
      );
      for (final tooltip in [
        'Stop (Ctrl+X)',
        'Interrupt (Ctrl+X)',
        'More',
        'Workdir',
        'Session panel',
      ]) {
        expect(byTooltip(tooltip), findsNothing, reason: tooltip);
      }
      // Back, the title, and the approvals bell, which shows only while
      // approvals wait elsewhere (none here). Search is the tab row's.
      final header = find.byType(AppBar);
      expect(
        find.descendant(of: header, matching: find.byType(IconButton)),
        findsOneWidget,
      );
      expect(
        find.descendant(of: header, matching: find.byType(BackButton)),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: header,
          matching: find.byKey(const Key('session-title')),
        ),
        findsOneWidget,
      );
      const search = 'Search (Ctrl+F)';
      expect(
        find.descendant(of: header, matching: byTooltip(search)),
        findsNothing,
      );
      expect(byTooltip(search), findsOneWidget);
    });

    testWidgets('the title opens the panel as a sheet with the name, the '
        'path and every action, but no view controls; a tap closes it', (
      tester,
    ) async {
      final session = FakeSession();
      await phone(tester, screenWith(), [], session: session);

      await openPanel(tester);
      expect(find.byType(BottomSheet), findsOneWidget);
      expect(find.widgetWithText(SelectableText, 'work'), findsOneWidget);
      expect(find.text('/home/me/skywave'), findsOneWidget);
      for (final title in [
        'Background work',
        'All details',
        'New context',
        'Switch context…',
        'New session here',
        'Archive',
        'Stop agent',
      ]) {
        expect(find.text(title), findsOneWidget, reason: title);
      }
      // The tab row's.
      for (final title in ['Search']) {
        expect(
          find.descendant(
            of: find.byType(BottomSheet),
            matching: find.text(title),
          ),
          findsNothing,
          reason: title,
        );
      }
      // The agent settings' own sheet has it.
      expect(find.text('Safety check'), findsNothing);

      for (final (label, intent) in const [
        ('New session here', SessionIntentCreateLike(sessionId: 's1')),
        ('Stop agent', SessionIntentStopAgent(sessionId: 's1')),
      ]) {
        await tapInPanel(tester, label);
        expect(session.asked.last, intent, reason: label);
        expect(find.byType(BottomSheet), findsNothing, reason: label);
        await openPanel(tester);
      }
      await tester.tapAt(Offset.zero);
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsNothing);
    });
  });

  group('the agent settings and the status line', () {
    testWidgets('a mode is picked; bypass only once confirmed', (tester) async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      await openSetting(tester, 'mode');
      expect(find.text('accept edits detail'), findsOneWidget);
      await tester.tap(find.text('plan'));
      await tester.pumpAndSettle();
      expect(
        session.asked.last,
        const SessionIntentSetMode(
          sessionId: 's1',
          mode: PermissionModeView.plan,
        ),
      );

      session.sent.clear();
      await openSetting(tester, 'mode');
      await tester.tap(find.text('bypass'));
      await tester.pumpAndSettle();
      expect(find.text('Switch to bypass?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(session.asked, isEmpty);

      await openSetting(tester, 'mode');
      await tester.tap(find.text('bypass'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Switch to bypass'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentSetMode(
          sessionId: 's1',
          mode: PermissionModeView.bypass,
        ),
      ]);
    });

    testWidgets('a model is picked from the list or typed in', (tester) async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      await openSetting(tester, 'model');
      await tester.tap(find.text('Opus'));
      await tester.pumpAndSettle();
      expect(
        session.asked.last,
        const SessionIntentSetModel(sessionId: 's1', model: 'opus'),
      );

      await openSetting(tester, 'model');
      await tester.enterText(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.byType(TextField),
        ),
        ' my-model ',
      );
      await tester.pump();
      await tester.tap(find.widgetWithText(FilledButton, 'Switch'));
      await tester.pumpAndSettle();
      expect(
        session.asked.last,
        const SessionIntentSetModel(sessionId: 's1', model: 'my-model'),
      );
    });

    testWidgets('an effort is picked from the list', (tester) async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('ask · Sonnet · medium'), findsOneWidget);
      await openSetting(tester, 'effort');
      expect(find.byType(AlertDialog), findsOneWidget);
      await tester.tap(find.text('high'));
      await tester.pumpAndSettle();
      // No confirmation: the pick is sent at once.
      expect(find.byType(AlertDialog), findsNothing);
      expect(
        session.asked.last,
        const SessionIntentSetEffort(sessionId: 's1', effort: EffortView.high),
      );

      // The level it runs at is sent too: Rust says whether it takes back a
      // switch still waiting.
      session.sent.clear();
      await openSetting(tester, 'effort');
      await tester.tap(find.text('medium'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentSetEffort(
          sessionId: 's1',
          effort: EffortView.medium,
        ),
      ]);
    });

    testWidgets('bypass is taken at once where Rust asks nothing more, still '
        'in the warning colour', (tester) async {
      final [...others, bypass] = askAgent.modes;
      final session = FakeSession(
        agent: askAgent.copyWith(
          modes: [
            for (final mode in others) mode.copyWith(current: false),
            bypass.copyWith(current: true, needsConfirmation: false),
          ],
        ),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      await openSetting(tester, 'mode');
      final label = find.text('bypass');
      expect(
        tester.widget<Text>(label).style?.color,
        Theme.of(tester.element(label)).colorScheme.error,
      );
      await tester.tap(label);
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsNothing);
      expect(session.asked, [
        const SessionIntentSetMode(
          sessionId: 's1',
          mode: PermissionModeView.bypass,
        ),
      ]);
    });

    testWidgets('a switch that failed says so over the composer until the '
        'next one', (tester) async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      await tester.enterText(find.byType(TextField), 'half a thought');
      session.fail('The switch could not be saved.');
      await tester.pumpAndSettle();
      expect(find.text('The switch could not be saved.'), findsOneWidget);
      expect(find.text('half a thought'), findsOneWidget);
      session.show();
      await tester.pumpAndSettle();
      expect(
        find.text('The switch could not be saved.'),
        findsOneWidget,
        reason: 'a screen does not clear it',
      );

      await openSetting(tester, 'effort');
      await tester.tap(find.text('high'));
      await tester.pumpAndSettle();
      expect(find.text('The switch could not be saved.'), findsNothing);
    });

    testWidgets('the settings sheet follows what Rust sends, for this session '
        'only', (tester) async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      await openAgentSettings(tester);
      Finder inSheet(String text) => find.descendant(
        of: find.byType(BottomSheet),
        matching: find.text(text),
      );
      session.show(agent: askAgent.copyWith(modeLabel: 'ask → plan'));
      await tester.pumpAndSettle();
      expect(inSheet('ask → plan'), findsOneWidget);
      session.show(
        sessionId: 's2',
        agent: askAgent.copyWith(modeLabel: 'auto'),
      );
      await tester.pumpAndSettle();
      expect(inSheet('ask → plan'), findsOneWidget);
    });

    testWidgets('no pill until Rust says how the agent is set; a restarted hub '
        'is asked again', (tester) async {
      final session = FakeSession();
      await tester.pumpWidget(
        MaterialApp(
          home: SessionPage(
            channel: silentChannel(),
            onTop: true,
            link: silentLink(),
            screen: screenWith(),
            subagent: null,
            send: (_) {},
            onBack: () {},
            onSubagent: (_) {},
            onSearch: () {},
            onDetails: () {},
            onWorkdir: () {},
            onCrop: (_) {},
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('agent-settings')), findsNothing);

      await tester.pumpWidget(const SizedBox());
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.byKey(const Key('agent-settings')), findsOneWidget);
      session.epoch.value = 1;
      final opens = session.sent.whereType<SessionIntentOpen>().toList();
      expect([for (final open in opens) open.epoch], [0, 1]);
      expect(opens.last.visit, greaterThan(opens.first.visit));
      await tester.pumpAndSettle();
    });

    testWidgets('a model that takes no effort says so, with nothing to pick', (
      tester,
    ) async {
      final session = FakeSession(
        agent: AgentSettingsView(
          modeLabel: 'ask',
          modelLabel: 'Haiku',
          effortLabel: 'no effort',
          pillLabel: 'ask · Haiku',
          pillShort: 'Haiku',
          modes: askAgent.modes,
          models: askAgent.models,
          efforts: const [],
        ),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('ask · Haiku'), findsOneWidget);
      await openAgentSettings(tester);
      expect(find.text('no effort'), findsOneWidget);
      await tester.tap(find.byKey(const Key('agent-settings-effort')));
      await tester.pumpAndSettle();
      expect(find.text('This model takes no effort level.'), findsOneWidget);
      expect(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.byType(ListTile),
        ),
        findsNothing,
      );
      expect(session.asked, isEmpty);
    });

    testWidgets('a refusal turns the pill and the refused setting red, and '
        'shows in its picker', (tester) async {
      const refusal = 'effort max refused: not for this model';
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          agent: AgentSettingsView(
            modeLabel: 'ask',
            modelLabel: 'Sonnet',
            effortLabel: 'effort medium',
            pillLabel: askAgent.pillLabel,
            pillShort: askAgent.pillShort,
            effortRefusal: refusal,
            modes: askAgent.modes,
            models: askAgent.models,
            efforts: askAgent.efforts,
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      final error = Theme.of(tester.element(find.byType(SessionPage)))
          .colorScheme
          .error;
      Color? colorOf(Finder text) => tester.widget<Text>(text).style?.color;
      Finder inside(String key, Finder finder) =>
          find.descendant(of: find.byKey(Key(key)), matching: finder);

      // The pill: the error colour, the refusal as its tooltip.
      expect(byTooltip(refusal), findsOneWidget);
      expect(colorOf(find.text('ask · Sonnet · medium')), error);
      expect(
        inside('agent-settings', find.byIcon(Icons.error_outline)),
        findsOneWidget,
      );

      // The sheet: the refused row alone, in the error colour.
      await openAgentSettings(tester);
      expect(
        inside(
          'agent-settings-effort',
          find.textContaining(refusal, findRichText: true),
        ),
        findsOneWidget,
      );
      expect(
        tester
            .widget<Icon>(
              inside('agent-settings-effort', find.byIcon(Icons.error_outline)),
            )
            .color,
        error,
      );
      for (final other in ['mode', 'model']) {
        expect(
          inside('agent-settings-$other', find.byIcon(Icons.error_outline)),
          findsNothing,
          reason: other,
        );
      }

      // Its picker says it over the choices.
      await tester.tap(find.byKey(const Key('agent-settings-effort')));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.text(refusal),
        ),
        findsOneWidget,
      );
    });

    testWidgets('a mode refusal shows in its picker; an unknown model still '
        'opens the name field', (tester) async {
      final sent = <GuiIntent>[];
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          agent: AgentSettingsView(
            modeLabel: 'ask',
            modelLabel: 'model unknown',
            effortLabel: 'effort medium',
            pillLabel: 'ask · model unknown · medium',
            pillShort: 'model unknown · medium',
            modeRefusal: 'bypass refused: not launched for it',
            modes: askAgent.modes,
            models: const [],
            efforts: askAgent.efforts,
          ),
        ),
        timeline: holding([]),
        sent: sent,
      );
      expect(byTooltip('bypass refused: not launched for it'), findsOne);
      await openSetting(tester, 'mode');
      expect(find.text('bypass refused: not launched for it'), findsOneWidget);
      await tester.tap(find.text('Close'));
      await tester.pumpAndSettle();

      await openSetting(tester, 'model');
      expect(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.byType(TextField),
        ),
        findsOneWidget,
      );
    });

    testWidgets('the header grows with the text scale; nothing clips', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(360, 760)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          home: Builder(
            builder: (context) => MediaQuery(
              data: MediaQuery.of(context)
                  .copyWith(textScaler: const TextScaler.linear(1.5)),
              child: SessionPage(
                channel: FakeSession(
                  frame: frameWith(
                    usage: const [
                      InfoFieldView(label: 'Last turn', value: r'$0.04'),
                    ],
                  ),
                  rows: [row('s:1', 'first row')],
                ).channel,
                onTop: true,
                link: silentLink(),
                screen: screenWith(),
                subagent: null,
                send: (_) {},
                onBack: () {},
                onSubagent: (_) {},
                onSearch: () {},
                onDetails: () {},
                onWorkdir: () {},
                onCrop: (_) {},
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);

      final bar = tester.getRect(find.byType(AppBar));
      final title = tester.getRect(find.text('work'));
      final workdir = tester.getRect(
        find.textContaining('skywave', findRichText: true),
      );
      final first = tester.getRect(find.text('first row'));
      expect(title.top, greaterThanOrEqualTo(bar.top));
      expect(workdir.top, greaterThanOrEqualTo(title.bottom));
      expect(workdir.bottom, lessThanOrEqualTo(bar.bottom));
      expect(first.top, greaterThanOrEqualTo(bar.bottom));
    });

    testWidgets('long labels are cut short on a phone', (tester) async {
      const long =
          "accept edits → don't ask · "
          'claude-sonnet-5-5-20261001 → claude-opus-5-5 · medium';
      tester.view
        ..physicalSize = const Size(360, 700)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          frame: frameWith(
            usage: const [
              InfoFieldView(label: 'Last turn', value: r'12.4s · $0.04'),
            ],
          ),
          agent: AgentSettingsView(
            modeLabel: "accept edits → don't ask",
            modelLabel: 'claude-sonnet-5-5-20261001 → claude-opus-5-5',
            effortLabel: 'effort medium',
            pillLabel: long,
            pillShort: 'claude-sonnet-5-5-20261001 → claude-opus-5-5 · medium',
            modes: askAgent.modes,
            models: const [],
            efforts: askAgent.efforts,
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(tester.takeException(), isNull);
      // The phone's pill: model and effort, cut short; the sheet has all.
      expect(find.text(long), findsNothing);
      final pill = tester.getRect(find.byKey(const Key('agent-settings')));
      expect(pill.right, lessThanOrEqualTo(360));
      await openAgentSettings(tester);
      final sheet = find.byType(BottomSheet);
      for (final label in [
        "accept edits → don't ask",
        'claude-sonnet-5-5-20261001 → claude-opus-5-5',
      ]) {
        expect(
          find.descendant(of: sheet, matching: find.text(label)),
          findsOneWidget,
          reason: label,
        );
      }
      await tester.tap(find.byKey(const Key('agent-settings-mode')));
      await tester.pumpAndSettle();
      expect(find.text('accept edits detail'), findsOneWidget);
    });

    testWidgets('an unknown mode and model say so; the phone pill shows the '
        'model, a screen reader hears them all', (tester) async {
      tester.view
        ..physicalSize = const Size(360, 700)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          agent: AgentSettingsView(
            modeLabel: 'mode unknown',
            modelLabel: 'unknown → claude-opus-5-5',
            effortLabel: 'effort unknown',
            pillLabel: 'mode unknown · unknown → claude-opus-5-5',
            pillShort: 'unknown → claude-opus-5-5',
            modes: askAgent.modes,
            models: const [],
            efforts: askAgent.efforts,
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(
        find.bySemanticsLabel(
          'Agent settings: mode unknown · unknown → claude-opus-5-5, '
          'safety check off',
        ),
        findsOneWidget,
      );
      expect(find.text('unknown → claude-opus-5-5'), findsOneWidget);
      expect(find.text('mode unknown'), findsNothing);
      await openAgentSettings(tester);
      final sheet = find.byType(BottomSheet);
      for (final label in [
        'mode unknown',
        'unknown → claude-opus-5-5',
        'effort unknown',
      ]) {
        expect(
          find.descendant(of: sheet, matching: find.text(label)),
          findsOneWidget,
        );
      }
    });

    testWidgets(
      'the agent state shows as its icon, its full label as a tooltip',
      (tester) async {
        await tester.pumpWidget(
          MaterialApp(
            home: SessionPage(
              channel: FakeSession(now: nowWith(state: AgentState.working))
                  .channel,
              onTop: true,
              link: silentLink(),
              screen: screenWith(),
              subagent: null,
              send: (_) {},
              onBack: () {},
              onSubagent: (_) {},
              onSearch: () {},
              onDetails: () {},
              onWorkdir: () {},
              onCrop: (_) {},
            ),
          ),
        );
        await tester.pump();
        expect(
          tester
              .widget<AgentStateIcon>(find.byKey(const Key('session-state')))
              .state,
          AgentState.working,
        );
        expect(
          find.textContaining('working', findRichText: true),
          findsNothing,
        );
        expect(byTooltip('agent working'), findsOneWidget);
        expect(find.text('/home/me/skywave'), findsOneWidget);
      },
    );

    testWidgets('a stop of the agent on its way shows on Stop agent only', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          now: nowWith(state: AgentState.working),
          frame: frameWith(canStop: false, stopLabel: 'stop queued'),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('stop queued'), findsNothing);
      await openPanel(tester);
      expect(find.widgetWithText(ListTile, 'Stop agent'), findsOneWidget);
      expect(find.text('stop queued'), findsOneWidget);
    });

    testWidgets('on a wide window the header keeps to the timeline column', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1600, 900)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          frame: frameWith(
            usage: const [InfoFieldView(label: 'Last turn', value: r'$0.04')],
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      // The session panel beside the page takes its share of the window.
      const left = (1600 - sessionPanelWidth - timelineMaxWidth) / 2;
      const right = left + timelineMaxWidth;
      final back = tester.getRect(find.byType(BackButton));
      final last = tester.getRect(byTooltip('Session panel'));
      final strip = tester.getRect(find.byType(NowStripView));
      final composer = tester.getRect(find.byType(Composer));
      expect(back.left, greaterThanOrEqualTo(left));
      expect(last.right, lessThanOrEqualTo(right));
      expect(strip.left, left);
      expect(strip.right, right);
      expect(composer.left, left);
    });

    testWidgets('the pill takes taps over 48 dp', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      final size = tester.getSize(find.byKey(const Key('agent-settings')));
      expect(size.width, greaterThanOrEqualTo(48));
      expect(size.height, greaterThanOrEqualTo(48));
    });
  });

  group('the composer pill', () {
    testWidgets('shows mode, model and effort and opens the agent settings; '
        'a phone shows model and effort', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      final pill = find.byKey(const Key('agent-settings'));
      expect(
        find.descendant(of: pill, matching: find.text('ask · Sonnet · medium')),
        findsOneWidget,
      );
      await openAgentSettings(tester);
      for (final key in ['mode', 'model', 'effort', 'safety']) {
        expect(
          find.byKey(Key('agent-settings-$key')),
          findsOneWidget,
          reason: key,
        );
      }
      expect(find.byKey(const Key('agent-settings-rules')), findsNothing);

      tester.view
        ..physicalSize = const Size(360, 700)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([]),
        sent: [],
      );
      expect(
        find.descendant(of: pill, matching: find.text('Sonnet · medium')),
        findsOneWidget,
      );
    });

    testWidgets('the rules granted here are listed from the sheet', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          frame: frameWith(
            rules: const ['Bash(git status)'],
            rulesLabel: '1 rule',
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      await openAgentSettings(tester);
      await tester.tap(find.byKey(const Key('agent-settings-rules')));
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.text('Bash(git status)'),
        ),
        findsOneWidget,
      );
    });
  });

  group('semantics', () {
    testWidgets('the pill reads as one named button', (tester) async {
      final semantics = tester.ensureSemantics();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          agent: AgentSettingsView(
            modeLabel: 'ask',
            modelLabel: 'Sonnet',
            effortLabel: 'effort medium',
            pillLabel: askAgent.pillLabel,
            pillShort: askAgent.pillShort,
            modelRefusal: 'no such model',
            modes: askAgent.modes,
            models: askAgent.models,
            efforts: askAgent.efforts,
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      const label =
          'Agent settings: ask · Sonnet · medium, safety check off, '
          'refused: no such model';
      expect(
        tester.getSemantics(find.bySemanticsLabel(label)),
        matchesSemantics(
          label: label,
          isButton: true,
          isFocusable: true,
          hasTapAction: true,
          hasFocusAction: true,
        ),
      );
      semantics.dispose();
    });

    testWidgets('the icon buttons have names', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        MaterialApp(
          home: SessionPage(
            channel: FakeSession(now: nowWith(state: AgentState.working))
                .channel,
            onTop: true,
            link: silentLink(),
            screen: screenWith(),
            subagent: null,
            send: (_) {},
            onBack: () {},
            onSubagent: (_) {},
            onSearch: () {},
            onDetails: () {},
            onWorkdir: () {},
            onCrop: (_) {},
          ),
        ),
      );
      await tester.pump();
      for (final (tooltip, menu) in [
        ('Search (Ctrl+F)', false),
        ('Stop', false),
      ]) {
        expect(
          tester.getSemantics(byTooltip(tooltip)),
          matchesSemantics(
            tooltip: tooltip,
            isButton: true,
            isFocusable: true,
            hasEnabledState: true,
            isEnabled: true,
            hasTapAction: true,
            hasFocusAction: true,
            hasExpandedState: menu,
          ),
          reason: tooltip,
        );
      }
      semantics.dispose();
    });

    testWidgets('the unread rule says new messages follow', (tester) async {
      final semantics = tester.ensureSemantics();
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: holding([
          anyRow('a', RowKind.agentMessage, 'hi', unreadRule: true),
        ]),
        sent: [],
      );
      expect(find.bySemanticsLabel('new messages below'), findsOneWidget);
      semantics.dispose();
    });
  });
  group('background work', () {
    const warning = 'Stopping ends 1 background task.';
    const task = TaskRow(
      taskId: 't1',
      depth: 0,
      kindLabel: 'shell',
      title: 'npm run dev',
      canStop: true,
    );
    const child = TaskRow(
      taskId: 't2',
      depth: 1,
      kindLabel: 'subagent',
      title: 'review the diff',
      stopLabel: 'queued',
      canStop: false,
    );
    const loop = LoopRow(
      when: '*/5 * * * *',
      repeatLabel: 'repeats',
      prompt: 'check the build',
      savedLabel: 'saved in this folder',
    );

    /// Opens the panel on [work]; what is sent by the channel is the
    /// session's `asked`, the rest `sent`.
    Future<({List<GuiIntent> sent, FakeSession session})> openOn(
      WidgetTester tester, {
      ContextsView? contexts,
      BackgroundWorkView? work,
    }) async {
      final sent = <GuiIntent>[];
      final session = FakeSession(contexts: contexts, work: work);
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: sent,
      );
      await openPanel(tester);
      return (sent: sent, session: session);
    }

    testWidgets('Stop agent and New context ask first while there is work', (
      tester,
    ) async {
      final (sent: _, :session) = await openOn(
        tester,
        contexts: contextsWith(canStart: true),
        work: workWith(
          label: '1 background task',
          stopWarning: warning,
          tasks: [task],
        ),
      );
      await tapInPanel(tester, 'Stop agent');
      expect(find.text('Stop the agent?'), findsOneWidget);
      expect(find.text(warning), findsOneWidget);
      expect(session.asked, isEmpty);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(session.asked, isEmpty);

      await openPanel(tester);
      await tapInPanel(tester, 'Stop agent');
      await tester.tap(find.widgetWithText(FilledButton, 'Stop agent'));
      await tester.pumpAndSettle();
      expect(session.asked, [const SessionIntentStopAgent(sessionId: 's1')]);

      session.sent.clear();
      await openPanel(tester);
      await tapInPanel(tester, 'New context');
      expect(find.text('Start a new context?'), findsOneWidget);
      expect(session.asked, isEmpty);
      await tester.tap(find.widgetWithText(FilledButton, 'New context'));
      await tester.pumpAndSettle();
      expect(session.asked, [const SessionIntentNewContext(sessionId: 's1')]);
    });

    testWidgets('without work they send at once', (tester) async {
      final (sent: _, :session) = await openOn(
        tester,
        contexts: contextsWith(canStart: true),
      );
      expect(find.text('Nothing is running in the background.'), findsOne);
      await tapInPanel(tester, 'Stop agent');
      expect(find.byType(AlertDialog), findsNothing);
      expect(session.asked, [const SessionIntentStopAgent(sessionId: 's1')]);
    });

    testWidgets('the sheet lists tasks and loops and stops a task after a '
        'confirm; a loop has no stop', (tester) async {
      final (sent: _, :session) = await openOn(
        tester,
        work: workWith(
          label: '2 background tasks · 1 loop',
          stopWarning: warning,
          tasks: [task, child],
          loops: [loop],
        ),
      );
      expect(
        find.text('Background work · 2 background tasks · 1 loop'),
        findsOneWidget,
      );
      expect(find.text('npm run dev'), findsOneWidget);
      expect(find.text('shell'), findsOneWidget);
      expect(find.text('subagent · stop queued'), findsOneWidget);
      expect(find.text('check the build'), findsOneWidget);
      expect(
        find.text('loop */5 * * * * · repeats · saved in this folder'),
        findsOneWidget,
      );
      expect(
        find.text('Loops as of the last turn; ask the agent to end one.'),
        findsOneWidget,
      );
      // The child sits deeper than its parent; only tasks have a Stop.
      expect(
        tester.getTopLeft(find.text('review the diff')).dx,
        greaterThan(tester.getTopLeft(find.text('npm run dev')).dx),
      );
      expect(find.widgetWithText(TextButton, 'Stop'), findsNWidgets(2));

      await tester.tap(find.widgetWithText(TextButton, 'Stop').first);
      await tester.pumpAndSettle();
      expect(find.text('Stop npm run dev?'), findsOneWidget);
      expect(session.asked, isEmpty);
      await tester.tap(find.widgetWithText(FilledButton, 'Stop'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentStopTask(sessionId: 's1', taskId: 't1'),
      ]);

      // The open sheet follows what Rust sends: the stop's progress shows.
      session.show(
        work: workWith(
          label: '2 background tasks · 1 loop',
          stopWarning: warning,
          tasks: [
            task.copyWith(stopLabel: () => 'queued', canStop: false),
            child,
          ],
          loops: [loop],
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsOneWidget);
      expect(find.text('shell · stop queued'), findsOneWidget);
    });

    testWidgets('a task whose stop is on its way has its Stop off', (
      tester,
    ) async {
      final (sent: _, :session) = await openOn(
        tester,
        work: workWith(tasks: [task, child]),
      );
      final stops = find.widgetWithText(TextButton, 'Stop');
      expect(
        [for (final stop in tester.widgetList<TextButton>(stops)) stop.enabled],
        [true, false],
      );
      await tester.tap(stops.last);
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsNothing);
      expect(session.asked, isEmpty);
    });

    testWidgets('an empty sheet says nothing runs', (tester) async {
      await openOn(tester);
      expect(
        find.text('Nothing is running in the background.'),
        findsOneWidget,
      );
    });

    testWidgets('switching and moving the current context warn', (
      tester,
    ) async {
      final (sent: _, :session) = await openOn(
        tester,
        contexts: contextsWith(
          rows: [
            contextRow('c1', 'start'),
            contextRow(
              'c2',
              'walrus',
              current: true,
              canMove: true,
              moveWarning: warning,
            ),
          ],
        ),
        work: workWith(stopWarning: warning, tasks: [task]),
      );
      await tapInPanel(tester, 'Switch context…');

      await tester.tap(find.text('Switch'));
      await tester.pumpAndSettle();
      expect(find.text('Switch context?'), findsOneWidget);
      expect(session.asked, isEmpty);
      await tester.tap(find.widgetWithText(FilledButton, 'Switch'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentSwitchContext(sessionId: 's1', contextId: 'c1'),
      ]);

      await openPanel(tester);
      await tapInPanel(tester, 'Switch context…');
      await tester.tap(
        find.widgetWithText(TextButton, 'Move to new session').last,
      );
      await tester.pumpAndSettle();
      // One dialog, the warning in its body.
      expect(find.byType(AlertDialog), findsNWidgets(2));
      expect(find.textContaining(warning), findsOneWidget);
    });
  });

  group('subagent', () {
    ToolFacts agentFacts(String? opens) => ToolFacts(
      kind: ToolKindView.subagent,
      name: 'Agent',
      title: 'Explore sync',
      state: ToolState.running,
      stateLabel: 'Async agent launched · 0.1s',
      opens: opens,
      status: opens == null ? null : 'running · 3 steps · Write src/sync.rs',
      ruleCandidates: const <List<String>>[],
    );

    testWidgets('a subagent row shows how it stands; Open opens its page; '
        'another call has no Open', (tester) async {
      final session = FakeSession();
      final opened = <String>[];
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([
          anyRow('s:1', RowKind.tool, '', tool: agentFacts('call-1')),
          anyRow('s:2', RowKind.tool, '', tool: shellFacts('ls')),
        ]),
        sent: [],
        onSubagent: opened.add,
      );
      expect(
        find.text('running · 3 steps · Write src/sync.rs'),
        findsOneWidget,
      );
      // The status stands in for the launch's own label.
      expect(find.text('Async agent launched · 0.1s'), findsNothing);
      expect(find.text('exit 0 · 0.4s'), findsOneWidget);
      expect(find.widgetWithText(TextButton, 'Open'), findsOneWidget);
      await tester.tap(find.widgetWithText(TextButton, 'Open'));
      await tester.pump();
      expect(opened, ['call-1']);
      expect(session.asked, isEmpty);
    });

    testWidgets('its approval says which subagent asks', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(
          approvalWith(
            from: 'from subagent: Explore sync · open it to see the call',
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('Approve'), findsOneWidget);
      expect(
        find.text('from subagent: Explore sync · open it to see the call'),
        findsOneWidget,
      );
    });

    testWidgets('the main agent\'s approval names no subagent', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: asking(approvalWith()),
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('Approve'), findsOneWidget);
      expect(find.textContaining('from subagent'), findsNothing);
    });

    testWidgets('a subagent\'s task opens from the background sheet', (
      tester,
    ) async {
      final session = FakeSession(
        work: workWith(
          label: '2 background tasks',
          tasks: const [
            TaskRow(
              taskId: 't0',
              depth: 0,
              kindLabel: 'shell',
              title: 'npm test',
              canStop: true,
            ),
            TaskRow(
              taskId: 't1',
              depth: 0,
              kindLabel: 'subagent',
              title: 'Explore sync',
              canStop: true,
              call: 'call-1',
            ),
          ],
        ),
      );
      final opened = <String>[];
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
        onSubagent: opened.add,
      );
      await openPanel(tester);
      // The workdir's Open is the panel's too: look among the work only.
      Finder work(String label) => find.descendant(
        of: find.byType(BackgroundWork),
        matching: find.widgetWithText(TextButton, label),
      );
      expect(work('Stop'), findsNWidgets(2));
      expect(work('Open'), findsOneWidget);
      await tester.tap(work('Open'));
      await tester.pumpAndSettle();
      expect(opened, ['call-1']);
      expect(session.asked, isEmpty);
      expect(find.text('npm test'), findsNothing, reason: 'the sheet closed');
    });

    testWidgets('its view is headed by its title, where it is and how it '
        'stands; Stop asks, then stops its task', (tester) async {
      final sent = <GuiIntent>[];
      final session = FakeSession(
        shown: shownSubagent(subagentHeader('call-1', taskId: 't1')),
        now: nowWith(task: 't1'),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        subagent: 'call-1',
        composer: composerWith(toLabel: 'to the main agent'),
        session: session,
        timeline: holding([]),
        sent: sent,
      );
      expect(find.text('Explore sync'), findsOneWidget);
      expect(find.text('work'), findsOneWidget);
      expect(find.text('/home/me/skywave'), findsNothing);
      expect(
        find.text('running · 3 steps · Write src/sync.rs'),
        findsOneWidget,
      );
      expect(find.text('to the main agent'), findsOneWidget);

      // Stop is the strip's, not the header's.
      expect(
        find.descendant(
          of: find.byType(AppBar),
          matching: find.byIcon(Icons.stop_circle_outlined),
        ),
        findsNothing,
      );
      expect(
        find.descendant(
          of: find.byKey(const Key('now-strip')),
          matching: byTooltip('Stop subagent'),
        ),
        findsOneWidget,
      );
      sent.clear();
      await tester.tap(find.byKey(const Key('now-stop')));
      await tester.pumpAndSettle();
      expect(find.text('Stop this subagent?'), findsOneWidget);
      expect(session.asked, isEmpty);
      await tester.tap(find.widgetWithText(FilledButton, 'Stop subagent'));
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentStopTask(sessionId: 's1', taskId: 't1'),
      ]);
      expect(sent, isEmpty);
    });

    testWidgets('a subagent with no task to stop is stopped with the turn', (
      tester,
    ) async {
      final session = FakeSession(
        shown: shownSubagent(subagentHeader('call-1')),
      );
      await pumpSession(
        tester,
        screen: screenWith(),
        subagent: 'call-1',
        session: session,
        timeline: holding([]),
        sent: [],
      );
      expect(find.text('Explore sync'), findsOneWidget);
      expect(byTooltip('Stop subagent'), findsNothing);
      await tester.tap(find.byKey(const Key('now-stop')));
      await tester.pumpAndSettle();
      expect(session.asked, [const SessionIntentInterrupt(sessionId: 's1')]);
    });
  });

  group('the Now strip', () {
    final strip = find.byKey(const Key('now-strip'));
    const step = NowStep(
      tool: 'Bash',
      text: 'cargo test -p skywave-replica link',
    );

    testWidgets('sits between the timeline and the composer, in the chat '
        'and the shell views', (tester) async {
      final session = FakeSession(
        now: nowWith(state: AgentState.working, step: step),
      );
      for (final (composer, view) in [
        (blankComposer, SessionViewKind.chat),
        (
          blankComposer.copyWith(mode: ComposerModeView.shell),
          SessionViewKind.shell,
        ),
      ]) {
        await pumpSession(
          tester,
          screen: screenWith(),
          composer: composer,
          session: session,
          timeline: holding([row('s:1', 'first row')]),
          sent: [],
        );
        session.show(shown: tabsWith(view: view, shell: true));
        await tester.pumpAndSettle();
        final shown = tester.getRect(strip);
        expect(
          shown.bottom,
          lessThanOrEqualTo(tester.getRect(find.byType(Composer)).top),
          reason: '${composer.mode}',
        );
        expect(
          shown.top,
          greaterThanOrEqualTo(tester.getRect(find.byType(AppBar)).bottom),
        );
        expect(
          find.descendant(
            of: strip,
            matching: find.byKey(const Key('now-stop')),
          ),
          findsOneWidget,
        );
      }
    });

    testWidgets('the header has no Interrupt and there is no status line', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          now: nowWith(state: AgentState.working),
          frame: frameWith(
            usage: const [InfoFieldView(label: 'Last turn', value: r'$0.04')],
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(byTooltip(RegExp('Interrupt')), findsNothing);
      expect(find.byIcon(Icons.pan_tool_outlined), findsNothing);
      expect(find.byIcon(Icons.pan_tool), findsNothing);
      // The usage summary was the status line's; it is the panel's now.
      expect(find.textContaining(r'$0.04'), findsNothing);
      // One state icon on the page: the strip's.
      expect(find.byType(AgentStateIcon), findsOneWidget);
      expect(
        find.descendant(of: strip, matching: find.byType(AgentStateIcon)),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: find.byType(AppBar),
          matching: find.byIcon(Icons.stop_rounded),
        ),
        findsNothing,
      );
    });

    testWidgets('shows the state icon and the step: the tool muted, its '
        'argument in mono, no state label', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          now: nowWith(state: AgentState.working, step: step),
        ),
        timeline: holding([]),
        sent: [],
      );
      final text = tester.widget<Text>(find.byKey(const Key('now-step')));
      expect(text.maxLines, 2);
      final spans = (text.textSpan! as TextSpan).children!.cast<TextSpan>();
      expect(spans.first.text, 'Bash');
      expect(spans.first.style?.color, isNotNull);
      expect(spans.last.text, 'cargo test -p skywave-replica link');
      expect(spans.last.style?.fontFamily, monoFamily);
      for (final label in ['Working', 'working', 'agent working']) {
        expect(
          find.descendant(
            of: strip,
            matching: find.textContaining(label, findRichText: true),
          ),
          findsNothing,
          reason: label,
        );
      }
      expect(byTooltip('agent working'), findsOneWidget);
    });

    testWidgets('at rest shows what the last turn took, and no Stop', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          now: nowWith(
            canInterrupt: false,
            usageLabel: r'2m 41s · 41k ctx · $0.82',
          ),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(
        find.descendant(
          of: strip,
          matching: find.text(r'2m 41s · 41k ctx · $0.82'),
        ),
        findsOneWidget,
      );
      expect(find.byKey(const Key('now-stop')), findsNothing);
      expect(find.byKey(const Key('now-step')), findsNothing);
    });

    testWidgets('nothing in it moves', (tester) async {
      final strips = [
        nowWith(state: AgentState.working, step: step),
        nowWith(state: AgentState.working, interruptBusy: true),
        nowWith(state: AgentState.working, interruptRefusal: 'no'),
        nowWith(canInterrupt: false, usageLabel: '2m 41s'),
        nowWith(offline: offlineWith(queued: 2)),
      ];
      for (final (i, now) in strips.indexed) {
        // Each state as it shows when it arrives: a fresh tree, so no
        // Material state change (a button's colour as it turns on)
        // carries over from the state before.
        await tester.pumpWidget(
          MaterialApp(
            key: ValueKey(i),
            home: Scaffold(
              body: NowStripView(
                now: now,
                onStop: (_) {},
                onBackground: () {},
                onRetry: () {},
              ),
            ),
          ),
        );
        await tester.pump();
        expect(tester.hasRunningAnimations, isFalse, reason: 'state $i');
        expect(
          find.descendant(
            of: strip,
            matching: find.byWidgetPredicate(
              (widget) =>
                  widget is ProgressIndicator ||
                  widget is AnimatedSwitcher ||
                  widget is AnimatedOpacity ||
                  widget is AnimatedSize ||
                  widget is AnimatedContainer ||
                  widget is AnimatedRotation,
            ),
          ),
          findsNothing,
        );
      }
    });

    testWidgets('before Rust has said, the row keeps its place and shows '
        'nothing; an ask shows', (tester) async {
      Future<void> show({NowStrip? now, Widget? ask}) => tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Align(
              alignment: Alignment.topCenter,
              child: NowStripView(
                now: now,
                onStop: (_) {},
                onBackground: () {},
                onRetry: () {},
                ask: ask,
              ),
            ),
          ),
        ),
      );
      await show(now: nowWith(canInterrupt: false));
      final rest = tester.getSize(strip);
      await show();
      expect(tester.getSize(strip), rest);
      expect(
        find.descendant(of: strip, matching: find.byType(AgentStateIcon)),
        findsNothing,
      );
      await show(ask: const Text('Approve?'));
      expect(find.text('Approve?'), findsOneWidget);
    });

    testWidgets('offline shows the queue and Retry in place of the agent', (
      tester,
    ) async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      for (final queued in [0, 1, 2]) {
        session.show(
          now: nowWith(
            state: AgentState.working,
            step: step,
            offline: offlineWith(queued: queued),
          ),
        );
        await tester.pumpAndSettle();
        expect(
          find.descendant(
            of: strip,
            matching: find.byKey(const Key('now-offline')),
          ),
          findsOneWidget,
        );
        expect(byTooltip('Offline · server unreachable'), findsOneWidget);
        expect(
          find.descendant(of: strip, matching: find.text('$queued queued')),
          queued == 0 ? findsNothing : findsOneWidget,
          reason: '$queued queued',
        );
        // The agent's row is gone: no state icon, step or Stop.
        expect(find.byKey(const Key('now-step')), findsNothing);
        expect(find.byKey(const Key('now-stop')), findsNothing);
        expect(
          find.descendant(of: strip, matching: find.byType(AgentStateIcon)),
          findsNothing,
        );
        session.sent.clear();
        await tester.tap(find.byKey(const Key('now-retry')));
        await tester.pump();
        expect(session.asked, [const SessionIntentRetryLink(sessionId: 's1')]);
      }
    });

    testWidgets('Retry is off when the hub says the link cannot retry', (
      tester,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          now: nowWith(offline: offlineWith(canRetry: false)),
        ),
        timeline: holding([]),
        sent: [],
      );
      final retry = tester.widget<IconButton>(
        find.byKey(const Key('now-retry')),
      );
      expect(retry.onPressed, isNull);
      expect(byTooltip('Retry the link now'), findsOneWidget);
    });

    testWidgets('an approval wins over offline', (tester) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        session: FakeSession(
          now: nowWith(offline: offlineWith(queued: 1)),
          ask: AskViewApproval(approval: approvalWith()),
        ),
        timeline: holding([]),
        sent: [],
      );
      expect(find.byKey(const Key('now-offline')), findsNothing);
      expect(find.byKey(const Key('now-retry')), findsNothing);
      expect(find.text('Approve'), findsOneWidget);
    });

    testWidgets('Stop carries Ctrl+X where a keyboard is the norm', (
      tester,
    ) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        final session = FakeSession(now: nowWith(state: AgentState.working));
        await pumpSession(
          tester,
          screen: screenWith(),
          session: session,
          timeline: holding([]),
          sent: [],
        );
        expect(byTooltip('Stop (Ctrl+X)'), findsOneWidget);
        session.show(now: nowWith(task: 't1'));
        await tester.pumpAndSettle();
        // Ctrl+X interrupts the turn; it does not stop this task.
        expect(byTooltip('Stop subagent'), findsOneWidget);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    group('the background count', () {
      const shell = TaskRow(
        taskId: 't0',
        depth: 0,
        kindLabel: 'shell',
        title: 'npm run dev',
        canStop: true,
      );
      const subagent = TaskRow(
        taskId: 't1',
        depth: 0,
        kindLabel: 'subagent',
        title: 'review the diff',
        canStop: true,
        call: 'call-1',
      );
      Future<FakeSession> show(
        WidgetTester tester,
        Size size,
        List<TaskRow> tasks,
        List<GuiIntent> sent, {
        ValueChanged<String>? onSubagent,
      }) async {
        tester.view
          ..physicalSize = size
          ..devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        final session = FakeSession(
          now: nowWith(
            canInterrupt: false,
            background: NowBackground(
              count: tasks.length,
              label: '${tasks.length} background tasks',
            ),
          ),
          work: workWith(tasks: tasks),
        );
        await pumpSession(
          tester,
          screen: screenWith(),
          session: session,
          timeline: holding([]),
          sent: sent,
          onSubagent: onSubagent,
        );
        return session;
      }

      final count = find.byKey(const Key('now-background'));
      Finder inSheet(Finder finder) =>
          find.descendant(of: find.byType(BottomSheet), matching: finder);

      testWidgets('opens the background work alone on a phone; the sheet '
          'follows Rust and closes on Open', (tester) async {
        final sent = <GuiIntent>[];
        final opened = <String>[];
        final session = await show(
          tester,
          const Size(360, 780),
          [shell, subagent],
          sent,
          onSubagent: opened.add,
        );
        expect(
          find.descendant(of: count, matching: find.text('2')),
          findsOneWidget,
        );
        expect(byTooltip('2 background tasks'), findsOneWidget);

        await tester.tap(count);
        await tester.pumpAndSettle();
        expect(inSheet(find.byType(BackgroundWork)), findsOneWidget);
        expect(inSheet(find.text('npm run dev')), findsOneWidget);
        expect(find.byType(SessionPanel), findsNothing);
        expect(find.byKey(const Key('panel-usage')), findsNothing);
        expect(find.text('All details'), findsNothing);

        // A task ends: the open sheet drops its row.
        session.show(work: workWith(tasks: [subagent]));
        await tester.pumpAndSettle();
        expect(inSheet(find.text('npm run dev')), findsNothing);
        expect(inSheet(find.text('review the diff')), findsOneWidget);

        await tester.tap(inSheet(find.text('Open')));
        await tester.pumpAndSettle();
        expect(opened, ['call-1']);
        expect(find.byType(BottomSheet), findsNothing);
      });

      testWidgets('opens the same sheet on a desktop width', (tester) async {
        await show(tester, const Size(1600, 900), [shell], []);
        await tester.tap(count);
        await tester.pumpAndSettle();
        expect(inSheet(find.byType(BackgroundWork)), findsOneWidget);
        expect(inSheet(find.text('npm run dev')), findsOneWidget);
        expect(inSheet(find.byType(SessionPanel)), findsNothing);
      });
    });

    testWidgets('Ctrl+X with text selected cuts, without interrupting', (
      tester,
    ) async {
      final session = FakeSession(now: nowWith(state: AgentState.working));
      await pumpSession(
        tester,
        screen: screenWith(),
        session: session,
        timeline: holding([]),
        sent: [],
      );
      final field = find.descendant(
        of: find.byType(Composer),
        matching: find.byType(TextField),
      );
      await tester.enterText(field, 'hello');
      tester.widget<TextField>(field).controller!.selection =
          const TextSelection(baseOffset: 0, extentOffset: 5);
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyX);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(session.asked, isEmpty);
    });
  });

  group('the page\'s answers to a hit and to row actions', () {
    testWidgets('a search page hit goes with the first Open only', (
      tester,
    ) async {
      const hit = SessionHit(at: 's:3', query: 'needle');
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        hit: hit,
        sent: [],
      );
      List<SessionIntentOpen> opens() =>
          session.sent.whereType<SessionIntentOpen>().toList();
      expect(opens().map((open) => open.hit), [hit]);

      // A restarted hub asks the page to open again: the hit was taken.
      session.epoch.value++;
      await tester.pumpAndSettle();
      expect(opens().map((open) => open.hit), [hit, null]);
    });

    testWidgets('a copy is carried out once per number, its note by the row, '
        'and counted anew after an Open', (tester) async {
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
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        timeline: [anyRow('s:1', RowKind.agentMessage, 'hello')],
        sent: [],
      );
      expect(find.text('Copied 5 characters'), findsNothing);

      session.rowEffect = const RowEffectView(
        number: 1,
        key: 's:1',
        kind: RowEffectKindCopy(text: 'hello', note: 'Copied 5 characters'),
      );
      session.show();
      await tester.pumpAndSettle();
      expect(copied, ['hello']);
      expect(find.text('Copied 5 characters'), findsOneWidget);

      // The same answer again (another change on the page) copies nothing.
      session.show();
      await tester.pumpAndSettle();
      expect(copied, ['hello']);

      // Opened again, the page counts from the start: number 1 is new.
      session.epoch.value++;
      await tester.pumpAndSettle();
      expect(copied, ['hello', 'hello']);
    });

    testWidgets('a note shows by its row and asks nothing of Dart', (
      tester,
    ) async {
      final session = await pumpSession(
        tester,
        screen: screenWith(),
        timeline: [anyRow('s:1', RowKind.agentMessage, 'hello')],
        sent: [],
      );
      session.rowEffect = const RowEffectView(
        number: 1,
        key: 's:1',
        kind: RowEffectKindNote(note: 'Nothing to copy'),
      );
      session.show();
      await tester.pumpAndSettle();
      final note = find.text('Nothing to copy');
      expect(note, findsOneWidget);
      expect(
        tester.getTopLeft(note).dy,
        greaterThan(
          tester.getTopLeft(find.text('hello', findRichText: true)).dy,
        ),
        reason: 'under its row',
      );
      expect(find.byType(SnackBar), findsNothing);
    });
  });

  testWidgets('a session Rust names to open is opened once', (tester) async {
    final sent = <GuiIntent>[];
    final session = await pumpSession(tester, screen: screenWith(), sent: sent);
    sent.clear();
    session.openedId = 'new';
    session.show();
    await tester.pump();
    // Sent again, as any change of the page sends it, it opens nothing more.
    session.show();
    await tester.pump();
    expect(sent, [
      const GuiIntentAct(action: ActionIntentOpenSession(sessionId: 'new')),
    ]);
  });
}
