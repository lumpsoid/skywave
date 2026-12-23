import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/worktrees/worktrees_page.dart';

import '../fakes.dart';

const _fix = WorktreeView(
  path: '/srv/app-fix',
  branch: 'fix-login',
  tags: [WorktreeTagView.uncommittedChanges, WorktreeTagView.notMerged],
  sessions: [WorktreeSessionView(sessionId: 'a', title: 'Fix login')],
  archived: [WorktreeSessionView(sessionId: 'b', title: 'Old spike')],
  remove: WorktreeSessionView(sessionId: 'a', title: 'Fix login'),
  removalLabel: 'queued',
);

WorktreesShownList _list({String? status}) => WorktreesShownList(
  statusLabel: status,
  repos: const [
    WorktreeRepoView(
      repo: '/srv/gone',
      note: 'Not a repository any more.',
      worktrees: [],
    ),
    WorktreeRepoView(repo: '/srv/app', worktrees: [_fix]),
  ],
);

void main() {
  late StreamController<WorktreesShown> shown;
  late ValueNotifier<int> epoch;
  late List<WorktreesIntent> sent;
  late List<String> opened;
  late int backs;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    opened = [];
    backs = 0;
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  /// Shows the page, and drops the `Open` it sends, which it returns.
  Future<WorktreesIntentOpen> pump(WidgetTester tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: WorktreesPage(
          link: silentLink(),
          channel: WorktreesChannel(
            shown: shown.stream,
            send: sent.add,
            epoch: epoch,
          ),
          onBack: () => backs++,
          onOpenSession: opened.add,
        ),
      ),
    );
    final open = sent.single as WorktreesIntentOpen;
    sent.clear();
    return open;
  }

  Future<void> show(WidgetTester tester, WorktreesShown next) async {
    shown.add(next);
    await tester.pump();
  }

  testWidgets('an answer that comes with the Open is shown', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: WorktreesPage(
          link: silentLink(),
          channel: WorktreesChannel(
            shown: shown.stream,
            send: (intent) {
              if (intent is WorktreesIntentOpen) {
                scheduleMicrotask(() => shown.add(_list()));
              }
            },
            epoch: epoch,
          ),
          onBack: () {},
          onOpenSession: (_) {},
        ),
      ),
    );
    await tester.pump();
    expect(find.text('fix-login'), findsOneWidget);
  });

  testWidgets('it opens with the epoch, and again when that changes', (
    tester,
  ) async {
    final open = await pump(tester);
    expect(open.epoch, 3);

    epoch.value = 4;
    expect(sent, [WorktreesIntentOpen(epoch: 4, visit: open.visit)]);
  });

  testWidgets('it closes the visit it opened, and each visit is another', (
    tester,
  ) async {
    final first = await pump(tester);
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [WorktreesIntentClose(visit: first.visit)]);
    epoch.value = 4;
    expect(sent, hasLength(1), reason: 'a closed page opens nothing');

    sent.clear();
    final second = await pump(tester);
    expect(second.visit, isNot(first.visit));
  });

  testWidgets('a worktree shows its repo, branch, tags and sessions', (
    tester,
  ) async {
    await pump(tester);
    await show(tester, _list(status: 'Refreshing…'));
    for (final text in [
      'Refreshing…',
      '/srv/gone',
      'Not a repository any more.',
      '/srv/app',
      '/srv/app-fix',
      'fix-login',
      'uncommitted changes',
      'not merged',
      'Fix login',
      '1 archived',
      'queued',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    // The archived session is folded until the fold is opened.
    expect(find.text('Old spike'), findsNothing);
    await tester.tap(find.byKey(const Key('archived-/srv/app-fix')));
    await tester.pump();
    expect(find.text('Old spike'), findsOneWidget);
    // Only the worktree that can go has the button, keyed by its session.
    expect(find.byKey(const Key('remove-worktree-a')), findsOneWidget);
    expect(find.byKey(const Key('remove-worktree-b')), findsNothing);
    expect(find.byTooltip('Remove worktree'), findsOneWidget);

    // The fold stays open when the status line above it goes.
    await show(tester, _list());
    expect(find.text('Refreshing…'), findsNothing);
    expect(find.text('Old spike'), findsOneWidget);
  });

  testWidgets('an empty list says so', (tester) async {
    await pump(tester);
    await show(
      tester,
      const WorktreesShownList(repos: [], emptyLabel: 'Nothing here.'),
    );
    expect(find.text('Nothing here.'), findsOneWidget);
  });

  testWidgets('a session line opens its session', (tester) async {
    await pump(tester);
    await show(tester, _list());
    await tester.tap(find.byKey(const Key('worktree-session-a')));
    await tester.tap(find.byKey(const Key('archived-/srv/app-fix')));
    await tester.pump();
    await tester.tap(find.byKey(const Key('worktree-session-b')));
    expect(opened, ['a', 'b']);
    expect(sent, isEmpty);
  });

  testWidgets('refresh asks Rust, back asks the parent', (tester) async {
    await pump(tester);
    await tester.tap(find.byTooltip('Refresh'));
    expect(sent, [const WorktreesIntentRefresh()]);
    expect(backs, 0);
    await tester.tap(find.byType(BackButton));
    expect(backs, 1);
    expect(sent, hasLength(1));
  });

  testWidgets('a failure stays with the list until the next intent', (
    tester,
  ) async {
    await pump(tester);
    await show(tester, _list());
    await show(tester, const WorktreesShownFailed(message: 'It broke.'));
    expect(find.text('It broke.'), findsOneWidget);
    expect(find.text('fix-login'), findsOneWidget);

    // A list Rust sends by itself.
    await show(tester, _list(status: 'Refreshing…'));
    expect(find.text('Refreshing…'), findsOneWidget);
    expect(find.text('It broke.'), findsOneWidget);

    await tester.tap(find.byTooltip('Refresh'));
    await tester.pump();
    expect(find.text('It broke.'), findsNothing);
  });

  testWidgets('remove worktree asks first, then removes', (tester) async {
    await pump(tester);
    await show(tester, _list());
    await tester.tap(find.byKey(const Key('remove-worktree-a')));
    await tester.pumpAndSettle();
    expect(find.text('Remove worktree?'), findsOneWidget);
    expect(find.textContaining('delete its branch fix-login?'), findsOneWidget);
    await tester.tap(find.text('Keep'));
    await tester.pumpAndSettle();
    expect(sent, isEmpty);

    await tester.tap(find.byKey(const Key('remove-worktree-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Remove'));
    await tester.pumpAndSettle();
    expect(sent, [const WorktreesIntentRemoveWorktree(sessionId: 'a')]);
  });
}
