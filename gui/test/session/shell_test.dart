import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/shell_output.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';
import 'rows.dart';

ComposerScreenView shellComposer({
  String text = '',
  int rev = 1,
  String? whenLabel,
  String cwd = 'work',
  ComposerModeView mode = ComposerModeView.shell,
  List<SnippetView> snippets = const [],
}) => composerWith(
  text: text,
  rev: rev,
  mode: mode,
  prompt: mode == ComposerModeView.shell
      ? ShellPromptView(cwd: cwd, whenLabel: whenLabel, sigil: r'$')
      : null,
  snippets: snippets,
);

ShellRunView shellRun(
  String key,
  String command, {
  ShellRunKind state = ShellRunKind.running,
  String stateLabel = 'running since 14:02:11',
  bool canStop = true,
  bool discardable = false,
  String tail = '',
  String? tailNote,
  BlobFacts? output,
  bool expanded = false,
  String? whole,
  String? wholeNote,
  BlobTargetView? target,
}) => ShellRunView(
  key: key,
  command: command,
  state: state,
  stateLabel: stateLabel,
  tail: tail,
  tailNote: tailNote,
  output: output,
  expanded: expanded,
  whole: whole,
  wholeNote: wholeNote,
  target: target,
  discardable: discardable,
  canStop: canStop,
);

/// A page on the Shell tab, its runs [runs].
FakeSession shellSession(List<ShellRunView> runs) => FakeSession(
  composer: shellComposer(),
  shown: tabsWith(view: SessionViewKind.shell),
  shell: runs,
);

List<TimelineRow> timelineOf(String text) => [row('s:1', text)];

IconButton iconButton(WidgetTester tester, String key) =>
    tester.widget<IconButton>(find.byKey(Key(key)));

void main() {
  testWidgets('the Shell tab shows only while the server runs shell '
      'commands, and the composer has no shell toggle', (tester) async {
    final sent = <GuiIntent>[];
    await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(mode: ComposerModeView.agent),
      timeline: timelineOf('hello'),
      sent: sent,
    );
    expect(find.text('Shell'), findsNothing);
    // Positive control: the same page with the server's shell on.
    await tester.pumpWidget(const SizedBox());
    final session = FakeSession(shown: tabsWith(shell: true));
    await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(mode: ComposerModeView.agent),
      session: session,
      timeline: timelineOf('hello'),
      sent: sent,
    );
    // The shell is a tab now, not a composer mode.
    expect(find.text(r'$'), findsNothing);
    await tester.tap(find.text('Shell'));
    expect(session.asked, [
      const SessionIntentShowView(sessionId: 's1', view: SessionViewKind.shell),
    ]);
  });

  testWidgets('the agent settings pill hides in shell mode', (tester) async {
    await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(),
      timeline: timelineOf('hello'),
      sent: [],
    );
    expect(find.byKey(const Key('agent-settings')), findsNothing);
    // Positive control: the same composer messaging the agent.
    await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(mode: ComposerModeView.agent),
      timeline: timelineOf('hello'),
      sent: [],
    );
    expect(find.byKey(const Key('agent-settings')), findsOneWidget);
  });

  testWidgets('shell mode swaps the timeline for the runs and shows the '
      'cwd prompt', (tester) async {
    final session = shellSession([
      shellRun(
        'r1',
        'cargo test',
        tail: 'test b ... ok\ntest c ... ok',
        tailNote: '… 12 earlier lines',
      ),
      shellRun(
        'r2',
        'make',
        state: ShellRunKind.pending,
        stateLabel: 'queued 14:02:11',
        discardable: true,
      ),
    ]);
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: timelineOf('from the agent'),
      sent: [],
    );
    expect(find.text('from the agent'), findsNothing);
    expect(find.text('cargo test'), findsOneWidget);
    // The tail as Rust cut it, and what it leaves out.
    expect(find.text('test b ... ok\ntest c ... ok'), findsOneWidget);
    expect(find.text('… 12 earlier lines'), findsOneWidget);
    expect(find.text('queued 14:02:11'), findsOneWidget);
    // The prompt reads cwd, condition, sigil, left to right.
    final cwd = tester.getTopLeft(find.byKey(const Key('shell-cwd')));
    final chip = tester.getTopLeft(find.byKey(const Key('shell-condition')));
    final sigil = tester.getTopLeft(find.byKey(const Key('shell-sigil')));
    expect(
      tester.widget<Text>(find.byKey(const Key('shell-cwd'))).data,
      'work',
    );
    expect(
      tester.widget<Text>(find.byKey(const Key('shell-sigil'))).data,
      r'$',
    );
    expect(cwd.dx < chip.dx && chip.dx < sigil.dx, isTrue);

    // Each run's own stop names it, as Edit and Discard do.
    await tester.tap(find.byTooltip('Stop this run').last);
    await tester.tap(find.text('Edit'));
    await tester.tap(find.text('Discard'));
    expect(session.asked, [
      const SessionIntentStopShellRun(sessionId: 's1', runId: 'r1'),
      const SessionIntentEditQueued(sessionId: 's1', commandId: 'r2'),
      const SessionIntentDiscard(sessionId: 's1', commandId: 'r2'),
    ]);

    // Positive control: the Chat tab shows the timeline.
    session.show(shown: tabsWith(view: SessionViewKind.chat, shell: true));
    await tester.pumpAndSettle();
    expect(find.text('from the agent'), findsOneWidget);
    expect(find.text('cargo test'), findsNothing);
  });

  testWidgets("a run's output downloads, and its delete goes once asked", (
    tester,
  ) async {
    const blob = BlobFacts(
      blobId: 'b1',
      state: BlobStateKind.notDownloaded,
      label: 'not downloaded · 4.0 KiB',
      canDownload: true,
    );
    const target = BlobTargetView(
      blobId: 'b1',
      canCrop: true,
      deleteQuestion: 'Delete this output?',
      title: 'cargo test',
    );
    final session = shellSession([
      shellRun(
        'r1',
        'cargo test',
        state: ShellRunKind.succeeded,
        stateLabel: 'exit 0 · 2s',
        canStop: false,
        tail: 'line 12',
        output: blob,
        target: target,
      ),
    ]);
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: timelineOf('hello'),
      sent: [],
    );
    expect(find.text('whole output · ${blob.label}'), findsOneWidget);
    await tester.tap(find.text('Download'));
    await tester.tap(find.byKey(const Key('blob-menu-b1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('blob-delete')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirm-ok')));
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentDownloadBlob(sessionId: 's1', blobId: 'b1'),
      const SessionIntentDeleteBlob(sessionId: 's1', blobId: 'b1'),
    ]);
  });

  testWidgets('Show all opens the whole output in the app, with a copy, '
      'and closing it collapses the run', (tester) async {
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
    const blob = BlobFacts(
      blobId: 'b1',
      state: BlobStateKind.notDownloaded,
      label: 'not downloaded · 4.0 KiB',
      canDownload: true,
    );
    ShellRunView run({bool expanded = false, String? whole}) => shellRun(
      'r1',
      'cargo test',
      state: ShellRunKind.succeeded,
      stateLabel: 'exit 0 · 2s',
      canStop: false,
      tail: 'line 11\nline 12',
      tailNote: '… 10 earlier lines',
      output: blob,
      expanded: expanded,
      whole: whole,
      wholeNote: whole == null ? null : '… 3 earlier lines not shown',
    );
    final session = shellSession([run()]);
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: timelineOf('hello'),
      sent: [],
    );
    // The card holds the tail only, and opens nothing outside the app.
    expect(find.text('line 1'), findsNothing);
    expect(find.text('Open'), findsNothing);
    await tester.tap(find.byKey(const Key('shell-show-r1')));
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentExpandShellRun(sessionId: 's1', runId: 'r1'),
    ]);

    // Not here yet: where the download stands, and its button.
    final view = find.byType(ShellOutputView);
    expect(
      find.descendant(of: view, matching: find.text(blob.label)),
      findsOneWidget,
    );
    expect(find.byKey(const Key('shell-output-lines')), findsNothing);
    await tester.tap(
      find.descendant(of: view, matching: find.text('Download')),
    );
    expect(
      session.asked.last,
      const SessionIntentDownloadBlob(sessionId: 's1', blobId: 'b1'),
    );

    // Rust sends the whole output in the expanded run.
    final whole = [for (var n = 1; n <= 12; n++) 'line $n'].join('\n');
    session.show(shell: [run(expanded: true, whole: '$whole\n')]);
    await tester.pumpAndSettle();
    final lines = find.byKey(const Key('shell-output-lines'));
    expect(
      find.descendant(of: lines, matching: find.text('line 1')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: lines, matching: find.text('line 12')),
      findsOneWidget,
    );
    expect(find.text('… 3 earlier lines not shown'), findsOneWidget);

    await tester.tap(find.byKey(const Key('shell-output-copy')));
    expect(
      session.asked.last,
      const SessionIntentCopyShellOutput(sessionId: 's1', runId: 'r1'),
    );
    // Rust's answer: what to copy, and what to say of it in the view.
    session
      ..rowEffect = RowEffectView(
        number: 1,
        key: 'r:r1',
        kind: RowEffectKindCopy(text: whole, note: 'copied 91 B'),
      )
      ..show();
    await tester.pumpAndSettle();
    expect(copied, [whole]);
    expect(
      find.descendant(of: view, matching: find.text('copied 91 B')),
      findsOneWidget,
    );
    // The same screen again copies nothing more.
    session.show();
    await tester.pumpAndSettle();
    expect(copied, hasLength(1));
    expect(session.asked.whereType<SessionIntentCollapseShellRun>(), isEmpty);

    await tester.tap(find.byType(CloseButton));
    await tester.pumpAndSettle();
    expect(view, findsNothing);
    expect(
      session.asked.last,
      const SessionIntentCollapseShellRun(sessionId: 's1', runId: 'r1'),
    );
  });

  testWidgets(
    'a crop from the whole output closes it and hands its target on',
    (tester) async {
      const target = BlobTargetView(
        blobId: 'b1',
        canCrop: true,
        title: 'cargo test',
      );
      final cropped = <BlobTargetView>[];
      await pumpSession(
        tester,
        screen: screenWith(),
        session: shellSession([
          shellRun('r1', 'cargo test', tail: 'line 1', target: target),
        ]),
        timeline: timelineOf('hello'),
        sent: [],
        onCrop: cropped.add,
      );
      await tester.tap(find.byKey(const Key('shell-show-r1')));
      await tester.pumpAndSettle();
      final view = find.byType(ShellOutputView);
      await tester.tap(
        find.descendant(
          of: view,
          matching: find.byKey(const Key('blob-menu-b1')),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('blob-crop')));
      await tester.pumpAndSettle();
      expect(view, findsNothing);
      expect(cropped, [target]);
    },
  );

  testWidgets('the condition chip steps, and resets once a run is sent', (
    tester,
  ) async {
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(text: 'make'),
      timeline: timelineOf('hello'),
      sent: [],
    );
    final chip = find.byKey(const Key('shell-condition'));
    expect(
      find.descendant(of: chip, matching: find.text('always')),
      findsOneWidget,
    );
    await tester.tap(chip);
    expect(session.asked, [const SessionIntentCycleCondition(sessionId: 's1')]);
    // Rust says the condition stepped.
    session.show(
      composer: shellComposer(text: 'make', whenLabel: 'if ok ✓'),
    );
    await tester.pumpAndSettle();
    expect(
      find.descendant(of: chip, matching: find.text('if ok ✓')),
      findsOneWidget,
    );
    await tester.tap(find.byTooltip('Run'));
    expect(session.asked.whereType<SessionIntentSend>(), [
      const SessionIntentSend(sessionId: 's1', rev: 1),
    ]);
    // Rust took the run: cleared, condition back to always.
    session.show(composer: shellComposer(rev: 2));
    await tester.pumpAndSettle();
    expect(
      find.descendant(of: chip, matching: find.text('always')),
      findsOneWidget,
    );
    expect(find.text('if ok ✓'), findsNothing);
  });

  testWidgets('the prompt sits inside the input box, nothing between the '
      'Now strip and it, and no stop of its own', (tester) async {
    await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(),
      timeline: timelineOf('hello'),
      sent: [],
    );
    final field = find.descendant(
      of: find.byType(Composer),
      matching: find.byType(TextField),
    );
    final box = find.byKey(const Key('composer-box'));
    for (final key in ['shell-cwd', 'shell-condition', 'shell-sigil']) {
      expect(
        find.descendant(of: box, matching: find.byKey(Key(key))),
        findsOneWidget,
        reason: key,
      );
    }
    // The prompt is on the field's first line, before its text.
    final prompt = tester.getRect(find.byKey(const Key('shell-prompt')));
    final text = tester.getRect(field);
    expect(prompt.right, lessThanOrEqualTo(text.left));
    expect(prompt.top, lessThan(text.center.dy));
    // No taller than the field: the row under it stays where it is.
    expect(prompt.bottom, lessThanOrEqualTo(text.bottom));
    expect(prompt.top, greaterThanOrEqualTo(text.top));
    // On the text's baseline: the sigil and the hint share a style, so
    // their lines match exactly when their baselines do.
    final sigil = tester.getRect(find.byKey(const Key('shell-sigil')));
    final hint = tester.getRect(find.text('command'));
    expect(sigil.top, moreOrLessEquals(hint.top, epsilon: 0.5));
    expect(sigil.bottom, moreOrLessEquals(hint.bottom, epsilon: 0.5));
    // Nothing between the strip and the box: the composer starts with it,
    // under its own top padding.
    expect(
      tester.getTopLeft(box).dy - tester.getTopLeft(find.byType(Composer)).dy,
      lessThanOrEqualTo(6),
    );
    expect(find.byKey(const Key('shell-stop')), findsNothing);
  });

  testWidgets('the field and the row under it keep their place across '
      'Chat and Shell', (tester) async {
    final timeline = timelineOf('hello');
    final session = FakeSession();
    Future<(Rect, Rect)> measure(
      ComposerModeView mode,
      SessionViewKind view,
    ) async {
      await pumpSession(
        tester,
        screen: screenWith(),
        composer: shellComposer(mode: mode),
        session: session,
        timeline: timeline,
        sent: [],
      );
      session.show(shown: tabsWith(view: view, shell: true));
      await tester.pumpAndSettle();
      return (
        tester.getRect(
          find.descendant(
            of: find.byType(Composer),
            matching: find.byType(TextField),
          ),
        ),
        tester.getRect(find.byKey(const Key('composer-menu'))),
      );
    }

    final (chatField, chatMenu) = await measure(
      ComposerModeView.agent,
      SessionViewKind.chat,
    );
    final (shellField, shellMenu) = await measure(
      ComposerModeView.shell,
      SessionViewKind.shell,
    );
    expect(shellField.height, chatField.height);
    expect(shellMenu, chatMenu);
  });

  testWidgets('a long cwd ellipsizes and leaves the field room on a phone', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(360, 780)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(cwd: 'a-very-long-directory-name/' * 6),
      timeline: timelineOf('hello'),
      sent: [],
    );
    expect(tester.takeException(), isNull);
    final field = find.descendant(
      of: find.byType(Composer),
      matching: find.byType(TextField),
    );
    final text = tester.getRect(field);
    expect(text.right, lessThanOrEqualTo(360));
    expect(text.width, greaterThanOrEqualTo(360 * 0.3));
    final cwd = tester.renderObject<RenderParagraph>(
      find.byKey(const Key('shell-cwd')),
    );
    expect(cwd.didExceedMaxLines, isTrue);
    // The chip still steps.
    await tester.tap(find.byKey(const Key('shell-condition')));
    expect(
      session.asked.whereType<SessionIntentCycleCondition>(),
      hasLength(1),
    );
  });

  testWidgets('a saved command is put in with a tap and run with a long '
      'press', (tester) async {
    const build = SnippetView(
      snippetId: 'n1',
      label: 'build',
      detail: 'cargo build',
      name: 'build',
      text: 'cargo build',
    );
    final session = await pumpSession(
      tester,
      screen: screenWith(),
      composer: shellComposer(snippets: const [build]),
      timeline: timelineOf('hello'),
      sent: [],
    );
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('composer-snippets')));
    await tester.pumpAndSettle();
    expect(find.text('Saved commands'), findsOneWidget);
    await tester.longPress(find.text('build'));
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentRunSnippet(sessionId: 's1', snippetId: 'n1'),
    ]);

    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('composer-snippets')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('build'));
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentInsertSnippet(sessionId: 's1', snippetId: 'n1'),
    );
  });

  testWidgets("a run's command saves as a saved command, named or not", (
    tester,
  ) async {
    // A phone: the save button is there at every width.
    tester.view.physicalSize = const Size(400, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final session = shellSession([
      shellRun('r1', 'cargo test'),
      shellRun(
        'r2',
        'ls -la',
        state: ShellRunKind.succeeded,
        stateLabel: 'exit 0',
        canStop: false,
      ),
    ]);
    await pumpSession(
      tester,
      screen: screenWith(),
      session: session,
      timeline: timelineOf('hello'),
      sent: [],
    );
    await tester.tap(find.byKey(const Key('shell-save-r1')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('snippet-name-field')),
      'tests',
    );
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();

    // Saved with no name: the dialog's blank name goes through as ''.
    await tester.tap(find.byKey(const Key('shell-save-r1')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();

    // Cancelled: nothing is sent.
    await tester.tap(find.byKey(const Key('shell-save-r1')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();

    // A finished run saves too: the button is there in every state.
    await tester.tap(find.byKey(const Key('shell-save-r2')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(session.asked.whereType<SessionIntentSaveShellCommand>(), [
      const SessionIntentSaveShellCommand(
        sessionId: 's1',
        runId: 'r1',
        name: 'tests',
      ),
      const SessionIntentSaveShellCommand(
        sessionId: 's1',
        runId: 'r1',
        name: '',
      ),
      const SessionIntentSaveShellCommand(
        sessionId: 's1',
        runId: 'r2',
        name: '',
      ),
    ]);
  });
}
