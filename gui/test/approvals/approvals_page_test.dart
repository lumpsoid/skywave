import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

/// An approval of the session `s-<id>` to answer here.
WaitingApprovalView waiting(
  String id, {
  String title = 'fix the build',
  List<String> preview = const [],
  String? previewNote,
  List<String> rules = const [],
  List<List<String>> commands = const [],
  GivenAnswerView? answer,
}) => WaitingApprovalView(
  sessionId: 's-$id',
  sessionTitle: title,
  approvalId: id,
  ask: ApprovalAskHere(
    prompt: ApprovalPromptView(
      approvalId: id,
      tool: 'Bash',
      title: r'$ rm -rf build',
      preview: preview.isEmpty && previewNote == null
          ? null
          : SectionView(
              format: SectionFormat.text,
              numbered: false,
              firstLine: 1,
              input: false,
              lines: [
                for (final text in preview)
                  SectionLine(text: text, style: LineStyle.plain),
              ],
              markdown: const [],
              note: previewNote,
              cutShort: false,
            ),
      canAnswer: true,
      rules: rules,
      always: switch (rules) {
        [] => null,
        [final rule] => AlwaysAllowView(
          label: 'Always allow $rule',
          rule: AlwaysRule.one,
        ),
        _ => const AlwaysAllowView(
          label: 'Always allow…',
          rule: AlwaysRule.pick,
        ),
      },
      commands: commands,
      answer: answer,
    ),
  ),
);

ApprovalsIntent resolve(String id, DecisionView decision, [int? rule]) =>
    ApprovalsIntentResolve(approvalId: id, decision: decision, rule: rule);

void main() {
  late StreamController<ApprovalsShown> shown;
  late ValueNotifier<int> epoch;
  late List<ApprovalsIntent> sent;
  late List<String> went;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    went = [];
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Widget page() => ApprovalsPage(
    channel: ApprovalsChannel(
      shown: shown.stream,
      send: sent.add,
      epoch: epoch,
    ),
    link: silentLink(),
    onBack: () => went.add('back'),
    onOpenSession: (sessionId) => went.add('open $sessionId'),
  );

  /// Shows the page with [items] on it, and drops the `Open` it sends.
  Future<void> pump(
    WidgetTester tester,
    List<WaitingApprovalView> items,
  ) async {
    await tester.pumpWidget(MaterialApp(home: page()));
    sent.clear();
    shown.add(ApprovalsShownList(items: items));
    await tester.pump();
  }

  /// [text] on the panel of [id].
  Finder onPanel(String id, String text) => find.descendant(
    of: find.byKey(ValueKey('panel-$id')),
    matching: find.text(text),
  );

  testWidgets('it opens with the epoch, again when that changes, and closes '
      'its visit', (tester) async {
    await tester.pumpWidget(MaterialApp(home: page()));
    final open = sent.single as ApprovalsIntentOpen;
    expect(open.epoch, 3);
    expect(
      find.byKey(const Key('approvals-empty')),
      findsNothing,
      reason: 'Rust has not said yet',
    );

    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [
      open,
      ApprovalsIntentOpen(epoch: 4, visit: open.visit),
      ApprovalsIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('each waiting approval answers in place', (tester) async {
    await pump(tester, [
      waiting('a1'),
      const WaitingApprovalView(
        sessionId: 's2',
        sessionTitle: 'docs',
        approvalId: 'q2',
        ask: ApprovalAskInSession(
          note: 'a question · answer it in its session',
        ),
      ),
    ]);
    expect(find.text('fix the build'), findsOneWidget);
    expect(find.text('docs'), findsOneWidget);
    expect(find.text('a question · answer it in its session'), findsOneWidget);
    expect(find.byKey(const ValueKey('panel-q2')), findsNothing);

    await tester.tap(onPanel('a1', 'Approve'));
    await tester.tap(onPanel('a1', 'Deny'));
    expect(sent, [
      resolve('a1', DecisionView.approve),
      resolve('a1', DecisionView.deny),
    ]);
    await tester.tap(find.byKey(const Key('approvals-open-q2')));
    await tester.tap(find.byType(BackButton));
    expect(went, ['open s2', 'back']);
    expect(sent, hasLength(2));
  });

  testWidgets('a failure shows in place and stays when a new list comes, '
      'until the next answer', (tester) async {
    await pump(tester, [waiting('a1'), waiting('a2', title: 'docs')]);
    shown.add(const ApprovalsShownFailed(message: 'It went wrong.'));
    await tester.pump();
    expect(find.text('It went wrong.'), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
    expect(find.text('fix the build'), findsOneWidget);

    shown.add(ApprovalsShownList(items: [waiting('a1')]));
    await tester.pump();
    expect(find.text('docs'), findsNothing);
    expect(find.text('It went wrong.'), findsOneWidget);

    await tester.tap(onPanel('a1', 'Approve'));
    await tester.pump();
    expect(find.text('It went wrong.'), findsNothing);
  });

  testWidgets('trust sends the words kept and approves, in one intent', (
    tester,
  ) async {
    await pump(tester, [
      waiting(
        'a7',
        commands: const [
          ['git', 'status'],
          ['ls'],
        ],
      ),
    ]);
    await tester.tap(find.byKey(const Key('approval-trust')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('trust-word-0-0')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('trust-confirm')));
    await tester.pumpAndSettle();
    expect(sent, [
      const ApprovalsIntentTrustAndApprove(
        approvalId: 'a7',
        rules: [
          ['git'],
          ['ls'],
        ],
      ),
    ]);
  });

  testWidgets('always allow grants its one rule', (tester) async {
    await pump(tester, [
      waiting('a1', rules: const ['Bash(rm:*)']),
    ]);
    await tester.tap(find.text('Always allow'));
    await tester.pumpAndSettle();
    expect(sent, [resolve('a1', DecisionView.approve, 0)]);
  });

  // The panel's line above names the offer in Rust's words, which for several
  // rules are the button's own: tap the button.
  final alwaysButton = find.widgetWithText(TextButton, 'Always allow…');

  testWidgets('always allow asks which of several rules, and dismissed grants '
      'none', (tester) async {
    await pump(tester, [
      waiting('a1', rules: const ['Bash(rm:*)', 'Bash(*)']),
    ]);
    await tester.tap(alwaysButton);
    await tester.pumpAndSettle();
    expect(find.text('Always allow which rule?'), findsOneWidget);
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();
    expect(find.text('Always allow which rule?'), findsNothing);
    expect(sent, isEmpty);

    await tester.tap(alwaysButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Bash(*)'));
    await tester.pumpAndSettle();
    expect(sent, [resolve('a1', DecisionView.approve, 1)]);
  });

  testWidgets('a rule picked once the page is gone sends nothing', (
    tester,
  ) async {
    final open = ValueNotifier(true);
    addTearDown(open.dispose);
    await tester.pumpWidget(
      MaterialApp(
        home: ValueListenableBuilder(
          valueListenable: open,
          builder: (context, open, _) => open ? page() : const SizedBox(),
        ),
      ),
    );
    shown.add(
      ApprovalsShownList(
        items: [
          waiting('a1', rules: const ['Bash(rm:*)', 'Bash(*)']),
        ],
      ),
    );
    await tester.pump();
    await tester.tap(alwaysButton);
    await tester.pumpAndSettle();
    open.value = false;
    await tester.pump();
    expect(sent.last, isA<ApprovalsIntentClose>());
    await tester.tap(find.text('Bash(*)'));
    await tester.pumpAndSettle();
    expect(sent.last, isA<ApprovalsIntentClose>());
    expect(tester.takeException(), isNull);
  });

  testWidgets('the panel shows every preview line, then what is left out', (
    tester,
  ) async {
    await pump(tester, [
      waiting(
        'a1',
        preview: [for (var i = 1; i <= 10; i++) 'line $i'],
        previewNote: '… +12 lines',
      ),
    ]);
    for (var i = 1; i <= 10; i++) {
      expect(find.text('line $i'), findsOneWidget);
    }
    expect(find.text('… +12 lines'), findsOneWidget);
    expect(find.textContaining('Show'), findsNothing);
  });

  testWidgets('an answer that was refused shows, and the approval still '
      'answers', (tester) async {
    await pump(tester, [
      waiting(
        'a1',
        answer: const GivenAnswerView(
          label: 'you approved · refused',
          outgoing: OutgoingView(state: OutgoingState.failed, label: 'refused'),
        ),
      ),
    ]);
    expect(find.text('you approved · refused'), findsOneWidget);
    await tester.tap(onPanel('a1', 'Deny'));
    expect(sent, [resolve('a1', DecisionView.deny)]);
  });

  testWidgets("nothing waiting says so in Rust's words", (tester) async {
    await tester.pumpWidget(MaterialApp(home: page()));
    shown.add(
      const ApprovalsShownList(items: [], emptyLabel: 'Nothing waits for you'),
    );
    await tester.pump();
    expect(find.byKey(const Key('approvals-empty')), findsOneWidget);
    expect(find.text('Nothing waits for you'), findsOneWidget);
  });

  testWidgets('two panels lay out at a phone width', (tester) async {
    tester.view.physicalSize = const Size(360 * 3, 760 * 3);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await pump(tester, [
      waiting('a1', title: 'one'),
      waiting('a2', title: 'two'),
    ]);
    expect(tester.takeException(), isNull);
    expect(find.byKey(const ValueKey('panel-a1')), findsOneWidget);
    expect(find.byKey(const ValueKey('panel-a2')), findsOneWidget);
  });
}
