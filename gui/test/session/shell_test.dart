import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/rendering.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/shell_holder.dart';
import 'package:skywave_gui/session/shell_output.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';
import 'rows.dart';

ComposerView shellComposer({
  String text = '',
  int rev = 1,
  String? whenLabel,
  String cwd = 'work',
  ComposerModeView mode = ComposerModeView.shell,
}) => ComposerView(
  text: text,
  cursorUtf16: text.length,
  rev: rev,
  mode: mode,
  prompt: mode == ComposerModeView.shell
      ? ShellPromptView(cwd: cwd, whenLabel: whenLabel, sigil: r'$')
      : null,
  images: const [],
  files: const [],
  preparing: 0,
  microphone: false,
);

ShellRunRow shellRun(
  String key,
  String command, {
  ShellRunKind state = ShellRunKind.running,
  String stateLabel = 'running 3s',
  bool canStop = true,
  bool discardable = false,
  String tail = '',
  int? lines,
  BlobFacts? output,
  bool expanded = false,
  String? whole,
  String? wholeNote,
  BlobTargetView? target,
}) => ShellRunRow(
  key: key,
  command: command,
  state: state,
  stateLabel: stateLabel,
  tail: tail,
  lines: lines ?? (tail.isEmpty ? 0 : tail.split('\n').length),
  output: output,
  truncated: output != null,
  expanded: expanded,
  whole: whole,
  wholeNote: wholeNote,
  target: target,
  stopping: false,
  discardable: discardable,
  canStop: canStop,
);

TimelineHolder timelineOf(String text) => TimelineHolder()
  ..apply(TimelineUpdateSnapshot(sessionId: 's1', items: [row('s:1', text)]));

IconButton iconButton(WidgetTester tester, String key) =>
    tester.widget<IconButton>(find.byKey(Key(key)));

void main() {
  test('a snapshot, then diffs, fold into the runs Rust holds', () {
    final holder = ShellHolder();
    var notified = 0;
    holder
      ..addListener(() => notified++)
      ..apply(
        ShellUpdateSnapshot(
          sessionId: 's1',
          runs: [shellRun('a', 'make'), shellRun('b', 'ls')],
        ),
      )
      ..apply(
        ShellUpdateUpserted(
          key: 'a',
          run: shellRun('a', 'make', stateLabel: 'exit 0'),
          index: 0,
        ),
      )
      ..apply(
        ShellUpdateUpserted(key: 'c', run: shellRun('c', 'pwd'), index: 2),
      )
      ..apply(const ShellUpdateRemoved(key: 'b'));
    expect(holder.sessionId, 's1');
    expect(
      [for (final run in holder.runs) '${run.key}=${run.stateLabel}'],
      ['a=exit 0', 'c=running 3s'],
    );
    expect(notified, 4);
  });

  testWidgets('the Shell tab shows only while the server runs shell '
      'commands, and the composer has no shell toggle', (tester) async {
    final sent = <GuiIntent>[];
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer(mode: ComposerModeView.agent)),
      timeline: timelineOf('hello'),
      sent: sent,
    );
    expect(find.text('Shell'), findsNothing);
    // Positive control: the same page with the server's shell on.
    await tester.pumpWidget(const SizedBox());
    final session = FakeSession(shown: tabsWith(shell: true));
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer(mode: ComposerModeView.agent)),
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
      screen: screenWith(composer: shellComposer()),
      timeline: timelineOf('hello'),
      sent: [],
    );
    expect(find.byKey(const Key('agent-settings')), findsNothing);
    // Positive control: the same composer messaging the agent.
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer(mode: ComposerModeView.agent)),
      timeline: timelineOf('hello'),
      sent: [],
    );
    expect(find.byKey(const Key('agent-settings')), findsOneWidget);
  });

  testWidgets('shell mode swaps the timeline for the runs and shows the '
      'cwd prompt', (tester) async {
    final sent = <GuiIntent>[];
    final shell = ShellHolder()
      ..apply(
        ShellUpdateSnapshot(
          sessionId: 's1',
          runs: [
            shellRun('r1', 'cargo test', tail: 'running 3 tests'),
            shellRun(
              'r2',
              'make',
              state: ShellRunKind.pending,
              stateLabel: 'queued 14:02:11',
              discardable: true,
            ),
          ],
        ),
      );
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer()),
      timeline: timelineOf('from the agent'),
      shell: shell,
      sent: sent,
    );
    expect(find.text('from the agent'), findsNothing);
    expect(find.text('cargo test'), findsOneWidget);
    expect(find.text('running 3 tests'), findsOneWidget);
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

    // Each run's own stop names it.
    await tester.tap(find.byTooltip('Stop this run').last);
    expect(sent.whereType<GuiIntentStopShellRun>().single.runId, 'r1');
    await tester.tap(find.text('Discard'));
    final discard = sent.whereType<GuiIntentAct>().single.action;
    expect((discard as ActionIntentDiscard).commandId, 'r2');

    // Positive control: agent mode shows the timeline.
    await tester.pumpWidget(const SizedBox());
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer(mode: ComposerModeView.agent)),
      timeline: timelineOf('from the agent'),
      shell: shell,
      sent: sent,
    );
    expect(find.text('from the agent'), findsOneWidget);
    expect(find.text('cargo test'), findsNothing);
  });

  testWidgets('Show all opens the whole output in the app, with a copy, '
      'and closing it collapses the run', (tester) async {
    final sent = <GuiIntent>[];
    const blob = BlobFacts(
      blobId: 'b1',
      state: BlobStateKind.notDownloaded,
      label: 'not downloaded · 4.0 KiB',
      canDownload: true,
    );
    final shell = ShellHolder()
      ..apply(
        ShellUpdateSnapshot(
          sessionId: 's1',
          runs: [
            shellRun(
              'r1',
              'cargo test',
              state: ShellRunKind.succeeded,
              stateLabel: 'exit 0 · 2s',
              canStop: false,
              tail: 'line 11\nline 12',
              lines: 12,
              output: blob,
            ),
          ],
        ),
      );
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer()),
      timeline: timelineOf('hello'),
      shell: shell,
      sent: sent,
    );
    // The card holds the tail only, and opens nothing outside the app.
    expect(find.text('line 1'), findsNothing);
    expect(find.text('Open'), findsNothing);
    await tester.tap(find.byKey(const Key('shell-show-r1')));
    await tester.pumpAndSettle();
    final expand = sent.whereType<GuiIntentExpandShellRun>().single;
    expect((expand.sessionId, expand.runId), ('s1', 'r1'));

    // Not here yet: where the download stands, and its button.
    final view = find.byType(ShellOutputView);
    expect(
      find.descendant(of: view, matching: find.text(blob.label)),
      findsOneWidget,
    );
    expect(find.byKey(const Key('shell-output-lines')), findsNothing);

    // Rust sends the whole output in the expanded row.
    final whole = [for (var n = 1; n <= 12; n++) 'line $n'].join('\n');
    shell.apply(
      ShellUpdateUpserted(
        key: 'r1',
        index: 0,
        run: shellRun(
          'r1',
          'cargo test',
          state: ShellRunKind.succeeded,
          stateLabel: 'exit 0 · 2s',
          canStop: false,
          tail: 'line 11\nline 12',
          lines: 12,
          output: blob,
          expanded: true,
          whole: '$whole\n',
          wholeNote: '… 3 earlier lines not shown',
        ),
      ),
    );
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
    final copy = sent.whereType<GuiIntentCopyShellOutput>().single;
    expect((copy.sessionId, copy.runId), ('s1', 'r1'));
    expect(sent.whereType<GuiIntentCollapseShellRun>(), isEmpty);

    await tester.tap(find.byType(CloseButton));
    await tester.pumpAndSettle();
    expect(view, findsNothing);
    expect(sent.whereType<GuiIntentCollapseShellRun>().single.runId, 'r1');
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
        screen: screenWith(composer: shellComposer()),
        timeline: timelineOf('hello'),
        shell: ShellHolder()
          ..apply(
            ShellUpdateSnapshot(
              sessionId: 's1',
              runs: [
                shellRun('r1', 'cargo test', tail: 'line 1', target: target),
              ],
            ),
          ),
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
    final sent = <GuiIntent>[];
    final timeline = timelineOf('hello');
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer(text: 'make')),
      timeline: timeline,
      sent: sent,
    );
    final chip = find.byKey(const Key('shell-condition'));
    expect(
      find.descendant(of: chip, matching: find.text('always')),
      findsOneWidget,
    );
    await tester.tap(chip);
    expect(sent.whereType<GuiIntentCycleCondition>(), hasLength(1));
    // The hub says the condition stepped.
    await pumpSession(
      tester,
      screen: screenWith(
        composer: shellComposer(text: 'make', whenLabel: 'if ok ✓'),
      ),
      timeline: timeline,
      sent: sent,
    );
    expect(
      find.descendant(of: chip, matching: find.text('if ok ✓')),
      findsOneWidget,
    );
    await tester.tap(find.byTooltip('Run'));
    expect(sent.whereType<GuiIntentComposerSubmit>(), hasLength(1));
    // The hub took the run: cleared, condition back to always.
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer(rev: 2)),
      timeline: timeline,
      sent: sent,
    );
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
      screen: screenWith(composer: shellComposer()),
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
        screen: screenWith(composer: shellComposer(mode: mode)),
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
    final sent = <GuiIntent>[];
    await pumpSession(
      tester,
      screen: screenWith(
        composer: shellComposer(cwd: 'a-very-long-directory-name/' * 6),
      ),
      timeline: timelineOf('hello'),
      sent: sent,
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
    expect(sent.whereType<GuiIntentCycleCondition>(), hasLength(1));
  });

  testWidgets('a saved command is put in with a tap and run with a long '
      'press', (tester) async {
    final sent = <GuiIntent>[];
    const build = SnippetView(
      snippetId: 'n1',
      label: 'build',
      detail: 'cargo build',
      name: 'build',
      text: 'cargo build',
    );
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer(), snippets: const [build]),
      timeline: timelineOf('hello'),
      sent: sent,
    );
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('composer-snippets')));
    await tester.pumpAndSettle();
    expect(find.text('Saved commands'), findsOneWidget);
    await tester.longPress(find.text('build'));
    await tester.pumpAndSettle();
    expect(sent.whereType<GuiIntentRunSnippet>().single.snippetId, 'n1');
    expect(sent.whereType<GuiIntentInsertSnippet>(), isEmpty);

    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('composer-snippets')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('build'));
    await tester.pumpAndSettle();
    expect(sent.whereType<GuiIntentInsertSnippet>().single.snippetId, 'n1');
  });

  testWidgets("a run's command saves as a saved command, named or not", (
    tester,
  ) async {
    // A phone: the save button is there at every width.
    tester.view.physicalSize = const Size(400, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final sent = <GuiIntent>[];
    final shell = ShellHolder()
      ..apply(
        ShellUpdateSnapshot(
          sessionId: 's1',
          runs: [
            shellRun('r1', 'cargo test'),
            shellRun(
              'r2',
              'ls -la',
              state: ShellRunKind.succeeded,
              stateLabel: 'exit 0',
              canStop: false,
            ),
          ],
        ),
      );
    await pumpSession(
      tester,
      screen: screenWith(composer: shellComposer()),
      timeline: timelineOf('hello'),
      shell: shell,
      sent: sent,
    );
    await tester.tap(find.byKey(const Key('shell-save-r1')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('snippet-name-field')),
      'tests',
    );
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    final named = sent.whereType<GuiIntentSaveShellCommand>().single;
    expect(named.command, 'cargo test');
    expect(named.name, 'tests');

    // Saved with no name: the dialog's blank name goes through as ''.
    await tester.tap(find.byKey(const Key('shell-save-r1')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    final unnamed = sent.whereType<GuiIntentSaveShellCommand>().last;
    expect(unnamed.command, 'cargo test');
    expect(unnamed.name, '');

    // Cancelled: nothing more is sent.
    await tester.tap(find.byKey(const Key('shell-save-r1')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(sent.whereType<GuiIntentSaveShellCommand>(), hasLength(2));

    // A finished run saves too: the button is there in every state.
    await tester.tap(find.byKey(const Key('shell-save-r2')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    final finished = sent.whereType<GuiIntentSaveShellCommand>().last;
    expect(finished.command, 'ls -la');
    expect(finished.name, '');
    expect(sent.whereType<GuiIntentSaveShellCommand>(), hasLength(3));
  });
}
