import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/rendering.dart';
import 'package:skywave_gui/session/look.dart' show AgentStateIcon;
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/sessions/session_row.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

SessionRowView sessionRow(
  String id, {
  bool archived = false,
  bool deletable = false,
  bool deletableEverywhere = false,
  String? blocked,
  String? title,
  bool hasWorkdir = true,
  String? branch,
  bool removable = false,
  bool worktreeRemoved = false,
}) => SessionRowView(
  sessionId: id,
  title: title ?? 'title $id',
  renameInitial: 'name $id',
  rename: const NoteView(label: 'queued', failed: false),
  renameSpoken: 'rename queued',
  workdir: hasWorkdir ? '/srv/proj-$id' : null,
  workdirName: hasWorkdir ? 'proj-$id' : null,
  branch: branch,
  state: AgentState.awaitingApproval,
  marksState: true,
  unread: 3,
  approvalsLabel: '1 approval pending',
  hasDraft: true,
  costLabel: r'$1.27',
  lastActivityLabel: '5 min ago',
  delete: switch ((blocked, deletable)) {
    (final why?, _) => DeleteOfferViewBlocked(reason: why),
    (null, true) => DeleteOfferViewOffered(everywhere: deletableEverywhere),
    (null, false) => const DeleteOfferViewNone(),
  },
  removable: removable,
  worktreeRemoved: worktreeRemoved,
  archived: archived,
);

/// The list [kind], its rows grouped by workdir unless [groups] says how.
SessionsShownList list({
  ListKindView kind = ListKindView.active,
  bool plain = false,
  List<SessionRowView> rows = const [],
  List<SessionGroupView>? groups,
  List<CreatingView> creating = const [],
  NewSessionView? newSession,
  String? openedId,
}) => SessionsShownList(
  list: kind,
  canGoBack: kind != ListKindView.active,
  plain: plain,
  rows: rows,
  groups: groups ?? _byWorkdir(rows),
  creating: creating,
  canCreate: kind == ListKindView.active,
  marksArchived: kind == ListKindView.all,
  newSession: newSession,
  openedId: openedId,
  nextSessionId: 'n1',
);

List<SessionGroupView> _byWorkdir(List<SessionRowView> rows) {
  final groups = <String, List<int>>{};
  for (final (at, row) in rows.indexed) {
    (groups[row.workdir ?? ''] ??= []).add(at);
  }
  return [
    for (final MapEntry(:key, :value) in groups.entries)
      SessionGroupView(
        key: key,
        name: key.isEmpty ? 'no directory' : key.split('/').last,
        rows: value,
      ),
  ];
}

const _emptyPrompt = CreatePrompt(
  input: '',
  inputRev: 0,
  conversation: '',
  worktree: '',
  statusLine: '↓ choose · Tab complete · Enter create',
);

/// Text inside a session row, not a group header with the same words.
Finder rowText(String text) =>
    find.descendant(of: find.byType(SessionRow), matching: find.text(text));

void main() {
  late StreamController<SessionsShown> shown;
  late ValueNotifier<int> epoch;

  /// What went to Rust's screens, and what went on the page's own channel.
  /// The sessions the page opened.
  late List<String> opened;
  late List<SessionsIntent> asked;

  /// What back on the page does while Rust's list offers it.
  VoidCallback? backInside;
  late int searchOpened;
  late int settingsOpened;
  late int worktreesOpened;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    opened = [];
    asked = [];
    backInside = null;
    searchOpened = 0;
    settingsOpened = 0;
    worktreesOpened = 0;
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  /// Shows the page, before Rust answers.
  Future<void> place(WidgetTester tester, {bool onTop = true}) =>
      tester.pumpWidget(
        MaterialApp(
          home: SessionListPage(
            link: silentLink(),
            channel: SessionsChannel(
              shown: shown.stream,
              send: asked.add,
              epoch: epoch,
            ),
            onBackInside: (back, {required active}) =>
                backInside = active ? back : null,
            onTop: onTop,
            onOpenSession: opened.add,
            onSearch: () => searchOpened++,
            onSettings: () => settingsOpened++,
            onWorktrees: () => worktreesOpened++,
          ),
        ),
      );

  Future<void> show(WidgetTester tester, SessionsShown next) async {
    shown.add(next);
    // The new-session button scales in and out.
    await tester.pumpAndSettle();
  }

  /// Shows the page with [next] on it, and drops the `Open` it sends for
  /// that.
  Future<void> pump(WidgetTester tester, SessionsShownList next) async {
    final before = asked.length;
    await place(tester);
    asked.length = before;
    await show(tester, next);
  }

  /// Opens the rename dialog from the menu of the row [id].
  Future<void> openRename(WidgetTester tester, String id) async {
    await tester.tap(find.byKey(Key('row-menu-$id')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Rename'));
    await tester.pumpAndSettle();
  }

  final renameField = find.byKey(const Key('rename-field'));

  testWidgets('a session Rust names to open is opened once', (tester) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    expect(opened, isEmpty);

    await show(tester, list(rows: [sessionRow('a')], openedId: 'new'));
    // The same list again, as when a row changes, opens nothing more.
    await show(tester, list(rows: [sessionRow('b')], openedId: 'new'));
    expect(opened, ['new']);

    await show(tester, list(rows: [sessionRow('b')], openedId: 'newer'));
    expect(opened.last, 'newer');
  });

  testWidgets('it opens with the epoch, and again when that changes', (
    tester,
  ) async {
    await place(tester);
    final open = asked.single as SessionsIntentOpen;
    expect(open.epoch, 3);

    epoch.value = 4;
    expect(asked, [open, SessionsIntentOpen(epoch: 4, visit: open.visit)]);
  });

  testWidgets('it closes the visit it opened, and each visit is another', (
    tester,
  ) async {
    await place(tester);
    final first = asked.single as SessionsIntentOpen;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(asked, [first, SessionsIntentClose(visit: first.visit)]);
    epoch.value = 4;
    expect(asked, hasLength(2), reason: 'a closed page opens nothing');

    asked.clear();
    await place(tester);
    final second = asked.single as SessionsIntentOpen;
    expect(second.visit, isNot(first.visit));
  });

  testWidgets('covered, it asks for nothing until it is back on top', (
    tester,
  ) async {
    await place(tester);
    final open = asked.single as SessionsIntentOpen;
    asked.clear();
    await place(tester, onTop: false);
    await place(tester, onTop: false);
    epoch.value = 4;
    expect(asked, [SessionsIntentCover(visit: open.visit)]);

    asked.clear();
    await place(tester);
    expect(asked, [SessionsIntentOpen(epoch: 4, visit: open.visit)]);
  });

  testWidgets('a page that starts covered opens once it is on top', (
    tester,
  ) async {
    await place(tester, onTop: false);
    expect(asked, isEmpty);
    await place(tester);
    expect(asked.single, isA<SessionsIntentOpen>());
  });

  testWidgets('a failure from before it was covered still shows once back', (
    tester,
  ) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await show(tester, const SessionsShownFailed(message: 'It broke.'));
    await place(tester, onTop: false);
    await place(tester);
    await show(tester, list(rows: [sessionRow('a')]));
    expect(find.text('It broke.'), findsOneWidget);
  });

  testWidgets('a new list builds again only the rows it changed', (
    tester,
  ) async {
    SessionRow built(String id) => tester.widget<SessionRow>(
      find.descendant(
        of: find.byKey(ValueKey(id)),
        matching: find.byType(SessionRow),
      ),
    );
    await pump(tester, list(rows: [sessionRow('a'), sessionRow('b')]));
    final (a, b) = (built('a'), built('b'));
    final frame = tester.widget(find.byType(Scaffold));

    final rows = [sessionRow('a', title: 'renamed'), sessionRow('b')];
    await show(tester, list(rows: rows));
    expect(built('a'), isNot(same(a)));
    expect(built('a').row.title, 'renamed');
    expect(built('b'), same(b));
    expect(tester.widget(find.byType(Scaffold)), same(frame));

    // What a row reads of the list beside its own data.
    await show(tester, list(kind: ListKindView.all, rows: rows));
    expect(built('b').markArchived, isTrue);
  });

  testWidgets('it shows the tab of the list Rust sent, and a tap on another '
      'asks for it', (tester) async {
    await pump(tester, list(kind: ListKindView.archived));
    final scope = find.byType(SegmentedButton<ListKindView>);
    expect(tester.widget<SegmentedButton<ListKindView>>(scope).selected, {
      ListKindView.archived,
    });
    await tester.tap(find.text('All'));
    expect(asked, [const SessionsIntentShow(list: ListKindView.all)]);
  });

  testWidgets('a failure shows above the list until the next intent', (
    tester,
  ) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await show(tester, const SessionsShownFailed(message: 'It broke.'));
    final failure = find.text('It broke.');
    expect(failure, findsOneWidget);
    expect(find.byKey(const ValueKey('a')), findsOneWidget);
    expect(
      tester.getBottomLeft(failure).dy,
      lessThanOrEqualTo(tester.getTopLeft(find.byType(CustomScrollView)).dy),
    );

    // A list Rust sends by itself.
    await show(tester, list(rows: [sessionRow('a'), sessionRow('b')]));
    expect(find.byKey(const ValueKey('b')), findsOneWidget);
    expect(failure, findsOneWidget);

    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    expect(failure, findsOneWidget, reason: 'an open menu asks nothing yet');
    await tester.tap(find.text('Archive'));
    await tester.pumpAndSettle();
    expect(failure, findsNothing);
  });

  testWidgets('a failure goes when the tab changes', (tester) async {
    await pump(tester, list());
    await show(tester, const SessionsShownFailed(message: 'It broke.'));
    expect(find.text('It broke.'), findsOneWidget);
    await tester.tap(find.text('Archived'));
    await tester.pump();
    expect(find.text('It broke.'), findsNothing);
  });

  testWidgets('back is offered where Rust offers it, and asks Rust to go '
      'back', (tester) async {
    await pump(tester, list());
    expect(find.byType(BackButton), findsNothing);
    expect(backInside, isNull);
    for (final tab in [ListKindView.archived, ListKindView.all]) {
      asked.clear();
      await show(tester, list(kind: tab));
      await tester.tap(find.byType(BackButton));
      backInside!();
      expect(asked, [
        const SessionsIntentBack(),
        const SessionsIntentBack(),
      ], reason: '$tab');
    }
    await show(tester, list());
    expect(backInside, isNull);
    expect(opened, isEmpty);
  });

  testWidgets('a covered page shows no prompt and leaves Ctrl+F alone', (
    tester,
  ) async {
    final prompts = list(
      newSession: const NewSessionView(
        prompt: _emptyPrompt,
        conversations: ConversationsView(rows: [], unavailable: false),
      ),
    );
    final create = find.byKey(const Key('create-workdir'));
    final picker = find.byKey(const Key('conversation-picker'));
    await place(tester, onTop: false);
    await show(tester, prompts);
    expect(create, findsNothing);
    expect(picker, findsNothing);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyF);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(opened, isEmpty);

    // The same prompts once nothing covers it.
    await place(tester);
    expect(create, findsOneWidget);
    expect(picker, findsOneWidget);
  });

  testWidgets('the prompt sends what the user did, and goes with the list '
      'that has none', (tester) async {
    final prompted = list(
      newSession: const NewSessionView(prompt: _emptyPrompt),
    );
    await pump(tester, prompted);
    await tester.tap(find.text('Create'));
    await tester.tap(find.byKey(const Key('create-pick-conversation')));
    expect(asked, [
      const SessionsIntentCreate(intent: CreatePromptIntentAccept()),
      const SessionsIntentConversationsOpen(),
    ]);
    expect(opened, isEmpty);

    await show(tester, list());
    expect(find.byKey(const Key('create-workdir')), findsNothing);
  });

  testWidgets('a failure shows in the topmost of picker, prompt and page', (
    tester,
  ) async {
    const failed = SessionsShownFailed(message: 'It broke.');
    final failure = find.text('It broke.');
    Finder within(Finder parent) =>
        find.descendant(of: parent, matching: failure);
    await pump(
      tester,
      list(newSession: const NewSessionView(prompt: _emptyPrompt)),
    );
    await show(tester, failed);
    expect(failure, findsOneWidget);
    expect(within(find.byType(AlertDialog)), findsOneWidget);

    await show(
      tester,
      list(
        newSession: const NewSessionView(
          prompt: _emptyPrompt,
          conversations: ConversationsView(rows: [], unavailable: false),
        ),
      ),
    );
    expect(failure, findsOneWidget);
    expect(
      within(find.byKey(const Key('conversation-picker'))),
      findsOneWidget,
    );

    await tester.tap(find.byTooltip('Close'));
    await tester.pump();
    expect(failure, findsNothing, reason: 'the next intent clears it');
  });

  testWidgets('a row shows its labels and a tap opens it', (tester) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    for (final text in [
      '/srv/proj-a',
      '3',
      '1 approval pending',
      'draft',
      r'$1.27 · 5 min ago',
      'Active',
      'Archived',
      'New session',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    expect(find.text('approval'), findsNothing);
    expect(
      tester.widget<AgentStateIcon>(find.byKey(const Key('row-state-a'))).state,
      AgentState.awaitingApproval,
    );
    expect(find.textContaining('title a'), findsOneWidget);
    expect(find.textContaining('queued'), findsOneWidget);

    await tester.tap(find.textContaining('title a'));
    expect(opened, ['a']);
  });

  testWidgets('rows are grouped under a header per repo', (tester) async {
    await pump(
      tester,
      list(
        rows: [sessionRow('a'), sessionRow('c'), sessionRow('b')],
        // Positions in the rows, which mix the repos.
        groups: const [
          SessionGroupView(key: '/srv/app', name: 'app', rows: [0, 2]),
          SessionGroupView(key: '/srv/other', name: 'other', rows: [1]),
        ],
      ),
    );
    final appHeader = find.byKey(const ValueKey('group:/srv/app'));
    final otherHeader = find.byKey(const ValueKey('group:/srv/other'));
    expect(appHeader, findsOneWidget);
    expect(otherHeader, findsOneWidget);
    expect(find.text('app'), findsOneWidget);
    expect(find.text('other'), findsOneWidget);

    double top(Finder finder) => tester.getTopLeft(finder).dy;
    final a = find.byKey(const ValueKey('a'));
    final b = find.byKey(const ValueKey('b'));
    final c = find.byKey(const ValueKey('c'));
    expect(top(appHeader), lessThan(top(a)));
    expect(top(a), lessThan(top(b)));
    expect(top(b), lessThan(top(otherHeader)));
    expect(top(otherHeader), lessThan(top(c)));
  });

  testWidgets('the layout toggle switches to a plain list and back', (
    tester,
  ) async {
    final rows = [sessionRow('a')];
    await pump(tester, list(rows: rows));
    expect(find.byTooltip('Group by project'), findsOneWidget);
    expect(
      tester
          .widget<IconButton>(find.byKey(const Key('list-grouped')))
          .isSelected,
      isTrue,
    );
    await tester.tap(find.byKey(const Key('list-grouped')));
    expect(asked, [const SessionsIntentSetPlain(on: true)]);

    await pump(tester, list(rows: rows, plain: true));
    expect(
      tester
          .widget<IconButton>(find.byKey(const Key('list-grouped')))
          .isSelected,
      isFalse,
    );
    await tester.tap(find.byKey(const Key('list-grouped')));
    expect(asked.last, const SessionsIntentSetPlain(on: false));
  });

  testWidgets('a plain list has no group headers', (tester) async {
    // No workdir: they are grouped under 'no directory'.
    final rows = [
      sessionRow('a', hasWorkdir: false),
      sessionRow('b', hasWorkdir: false),
    ];
    await pump(tester, list(rows: rows, plain: true));
    expect(find.byKey(const ValueKey('group:')), findsNothing);
    expect(find.text('no directory'), findsNothing);
    double top(Finder finder) => tester.getTopLeft(finder).dy;
    expect(
      top(find.byKey(const ValueKey('a'))),
      lessThan(top(find.byKey(const ValueKey('b')))),
    );

    // The same rows grouped: the finders above can match a header.
    await pump(tester, list(rows: rows));
    expect(find.byKey(const ValueKey('group:')), findsOneWidget);
    expect(find.text('no directory'), findsOneWidget);
  });

  testWidgets('only the all list marks archived rows', (tester) async {
    final rows = [sessionRow('a', archived: true), sessionRow('b')];
    await pump(tester, list(kind: ListKindView.all, rows: rows));
    expect(find.byKey(const Key('row-archived')), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey('a')),
        matching: find.byKey(const Key('row-archived')),
      ),
      findsOneWidget,
    );

    await pump(tester, list(kind: ListKindView.archived, rows: rows));
    expect(find.byKey(const Key('row-archived')), findsNothing);
    await pump(tester, list(kind: ListKindView.active, rows: rows));
    expect(find.byKey(const Key('row-archived')), findsNothing);
  });

  testWidgets('the menu archives and unarchives', (tester) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    expect(find.text('Delete…'), findsNothing);
    await tester.tap(find.text('Archive'));
    await tester.pumpAndSettle();

    await pump(
      tester,
      list(
        kind: ListKindView.archived,
        rows: [sessionRow('a', archived: true)],
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('New session'), findsNothing);
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Unarchive'));
    await tester.pumpAndSettle();
    expect(asked, [
      const SessionsIntentSetArchived(sessionId: 'a', archived: true),
      const SessionsIntentSetArchived(sessionId: 'a', archived: false),
    ]);
  });

  testWidgets('the menu starts a new session in the row\'s workdir', (
    tester,
  ) async {
    await pump(
      tester,
      list(rows: [sessionRow('a'), sessionRow('b', hasWorkdir: false)]),
    );
    await tester.tap(find.byKey(const Key('row-menu-b')));
    await tester.pumpAndSettle();
    expect(find.text('New session here'), findsNothing, reason: 'no workdir');
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('New session here'));
    await tester.pumpAndSettle();
    expect(asked, [
      const SessionsIntentCreateLike(sessionId: 'a', newSessionId: 'n1'),
    ]);
  });

  testWidgets('delete asks first, then deletes from this device', (
    tester,
  ) async {
    await pump(
      tester,
      list(
        kind: ListKindView.archived,
        rows: [sessionRow('a', archived: true, deletable: true)],
      ),
    );
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete…'));
    await tester.pumpAndSettle();
    expect(find.textContaining('It stays on the server'), findsOneWidget);
    await tester.tap(find.text('Keep'));
    await tester.pumpAndSettle();
    expect(asked, isEmpty);

    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete…'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    expect(asked, [
      const SessionsIntentDelete(
        sessionId: 'a',
        from: DeleteFromView.thisDevice,
      ),
    ]);
  });

  testWidgets('delete everywhere is picked in the dialog', (tester) async {
    await pump(
      tester,
      list(
        kind: ListKindView.archived,
        rows: [
          sessionRow(
            'a',
            archived: true,
            deletable: true,
            deletableEverywhere: true,
          ),
        ],
      ),
    );
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete…'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('delete-everywhere')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    expect(asked, [
      const SessionsIntentDelete(
        sessionId: 'a',
        from: DeleteFromView.everywhere,
      ),
    ]);
  });

  testWidgets('delete everywhere is off while the worktree is on disk', (
    tester,
  ) async {
    await pump(
      tester,
      list(
        kind: ListKindView.archived,
        rows: [sessionRow('a', archived: true, deletable: true)],
      ),
    );
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete…'));
    await tester.pumpAndSettle();
    expect(find.textContaining('Remove its worktree first'), findsOneWidget);
    await tester.tap(find.byKey(const Key('delete-everywhere')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    expect(asked, [
      const SessionsIntentDelete(
        sessionId: 'a',
        from: DeleteFromView.thisDevice,
      ),
    ]);
  });

  testWidgets('remove worktree asks first, then removes', (tester) async {
    await pump(
      tester,
      list(
        kind: ListKindView.archived,
        rows: [
          sessionRow('a', archived: true, removable: true, branch: 'feat-x'),
        ],
      ),
    );
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Remove worktree'));
    await tester.pumpAndSettle();
    expect(find.textContaining('feat-x'), findsOneWidget);
    expect(find.textContaining('not merged'), findsOneWidget);
    await tester.tap(find.text('Keep'));
    await tester.pumpAndSettle();
    expect(asked, isEmpty);

    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Remove worktree'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Remove'));
    await tester.pumpAndSettle();
    expect(asked, [const SessionsIntentRemoveWorktree(sessionId: 'a')]);
  });

  testWidgets('remove worktree is offered only when removable', (tester) async {
    await pump(
      tester,
      list(
        kind: ListKindView.archived,
        rows: [sessionRow('a', archived: true)],
      ),
    );
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    // The menu is open: its archive entry is there.
    expect(find.text('Unarchive'), findsOneWidget);
    expect(find.text('Remove worktree'), findsNothing);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    // An active row that is removable offers it too.
    await pump(tester, list(rows: [sessionRow('b', removable: true)]));
    await tester.tap(find.byKey(const Key('row-menu-b')));
    await tester.pumpAndSettle();
    expect(find.text('Archive'), findsOneWidget);
    expect(find.text('Remove worktree'), findsOneWidget);
  });

  testWidgets('the app bar opens the worktrees page', (tester) async {
    await pump(tester, list());
    await tester.tap(find.byTooltip('Worktrees'));
    expect(worktreesOpened, 1);
    expect(opened, isEmpty);
  });

  testWidgets('Ctrl+F opens the search over every session', (tester) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyF);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    expect(searchOpened, 1);
  });

  testWidgets('the search button opens the search', (tester) async {
    await pump(tester, list());
    await tester.tap(find.byTooltip('Search (Ctrl+F)'));
    expect(searchOpened, 1);
  });

  testWidgets('a removed worktree shows a marker', (tester) async {
    final semantics = tester.ensureSemantics();
    await pump(tester, list(rows: [sessionRow('a', worktreeRemoved: true)]));
    expect(find.byKey(const Key('row-worktree-removed')), findsOneWidget);
    expect(find.text('worktree removed'), findsOneWidget);
    expect(
      find.bySemanticsLabel(RegExp(', worktree removed, ')),
      findsOneWidget,
    );

    await pump(tester, list(rows: [sessionRow('a')]));
    expect(find.byKey(const Key('row-worktree-removed')), findsNothing);
    semantics.dispose();
  });

  testWidgets('a blocked delete is dimmed with why under it and sends '
      'nothing', (tester) async {
    const why = 'cannot delete title a yet: answer or cancel first';
    await pump(
      tester,
      list(
        kind: ListKindView.archived,
        rows: [sessionRow('a', archived: true, blocked: why)],
      ),
    );
    await tester.tap(find.byKey(const Key('row-menu-a')));
    await tester.pumpAndSettle();
    expect(find.text(why), findsOneWidget);
    final item = find.ancestor(
      of: find.text('Delete…'),
      matching: find.byType(PopupMenuItem<VoidCallback>),
    );
    expect(tester.widget<PopupMenuItem<VoidCallback>>(item).enabled, isFalse);
    await tester.tap(find.text('Delete…'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(asked, isEmpty);
  });

  testWidgets(
    'the scope shows three plain choices and asks for the picked one',
    (tester) async {
      await pump(
        tester,
        list(kind: ListKindView.all, rows: [sessionRow('a', archived: true)]),
      );
      for (final text in ['Active', 'Archived', 'All']) {
        expect(find.text(text), findsOneWidget, reason: text);
      }
      final scope = find.byType(SegmentedButton<ListKindView>);
      expect(
        find.descendant(of: scope, matching: find.textContaining('(')),
        findsNothing,
      );
      expect(tester.widget<SegmentedButton<ListKindView>>(scope).selected, {
        ListKindView.all,
      });
      expect(find.text('New session'), findsNothing);

      await tester.tap(find.text('Active'));
      expect(asked, [const SessionsIntentShow(list: ListKindView.active)]);

      await show(tester, list(rows: [sessionRow('a')]));
      await tester.tap(find.text('All'));
      expect(asked, [
        const SessionsIntentShow(list: ListKindView.active),
        const SessionsIntentShow(list: ListKindView.all),
      ]);
      expect(opened, isEmpty);
    },
  );

  testWidgets('the scope, new session, rename and settings each go their way', (
    tester,
  ) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await tester.tap(find.text('Archived'));
    await tester.tap(find.text('New session'));
    await tester.tap(find.byTooltip('Settings'));
    await openRename(tester, 'a');
    expect(renameField, findsOneWidget);
    expect(asked, [
      const SessionsIntentShow(list: ListKindView.archived),
      const SessionsIntentCreateOpen(),
    ]);
    expect(settingsOpened, 1);
    expect(opened, isEmpty);
  });

  testWidgets('the creating section dismisses only the dismissable one', (
    tester,
  ) async {
    await pump(
      tester,
      list(
        creating: const [
          CreatingView(
            sessionId: 's1',
            commandId: 'c1',
            workdir: '/srv/one',
            note: NoteView(label: 'waits for the server', failed: false),
            dismissable: false,
          ),
          CreatingView(
            sessionId: 's2',
            commandId: 'c2',
            workdir: '/srv/two',
            note: NoteView(label: 'refused', failed: true),
            dismissable: true,
          ),
        ],
      ),
    );
    expect(find.text('Creating'), findsOneWidget);
    expect(find.text('waits for the server'), findsOneWidget);
    // Both are drawn with the pending icon, not a spinner: the queued one
    // shows its state icon and the refused one its error icon.
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(find.byType(AgentStateIcon), findsOneWidget);
    expect(find.text('Dismiss'), findsOneWidget);
    await tester.tap(find.text('Dismiss'));
    expect(asked, [const SessionsIntentDismiss(commandId: 'c2')]);
  });

  testWidgets('tapping a creating row opens its page', (tester) async {
    await pump(
      tester,
      list(
        creating: const [
          CreatingView(
            sessionId: 's7',
            commandId: 'c7',
            workdir: '/srv/seven',
            note: NoteView(label: 'waits for the server', failed: false),
            dismissable: false,
          ),
        ],
      ),
    );
    await tester.tap(find.text('/srv/seven'));
    expect(opened, ['s7']);
  });

  testWidgets('the rename dialog starts from the name and submits', (
    tester,
  ) async {
    await pump(tester, list(rows: [sessionRow('a'), sessionRow('b')]));
    await openRename(tester, 'b');
    expect(tester.widget<TextField>(renameField).controller!.text, 'name b');
    await tester.enterText(renameField, 'new name');
    expect(asked, isEmpty);
    await tester.tap(find.widgetWithText(FilledButton, 'Rename'));
    await tester.pump();
    expect(asked, [
      const SessionsIntentRename(sessionId: 'b', name: 'new name'),
    ]);
    expect(renameField, findsNothing);
    expect(opened, isEmpty);
  });

  testWidgets('cancelling the rename sends nothing', (tester) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await openRename(tester, 'a');
    await tester.enterText(renameField, 'new name');
    await tester.tap(find.text('Cancel'));
    await tester.pump();
    expect(renameField, findsNothing);

    await openRename(tester, 'a');
    expect(
      tester.widget<TextField>(renameField).controller!.text,
      'name a',
      reason: 'it starts over',
    );
    // Typing puts the focus in the field, where Escape is heard.
    await tester.enterText(renameField, 'new name');
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    expect(renameField, findsNothing);
    expect(asked, isEmpty);
    expect(opened, isEmpty);
  });

  testWidgets('the rename dialog goes when the tab changes', (tester) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await openRename(tester, 'a');
    expect(renameField, findsOneWidget);
    await show(tester, list(kind: ListKindView.archived));
    expect(renameField, findsNothing);
  });

  testWidgets('the rename dialog goes when the page is covered', (
    tester,
  ) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    await openRename(tester, 'a');
    expect(renameField, findsOneWidget);
    await place(tester, onTop: false);
    expect(renameField, findsNothing);
    await place(tester);
    expect(renameField, findsNothing, reason: 'it does not come back');
    expect(asked.whereType<SessionsIntentRename>(), isEmpty);
  });

  testWidgets('a phone-width list lays out without overflow', (tester) async {
    tester.view.physicalSize = const Size(320, 640);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await pump(
      tester,
      list(
        rows: [sessionRow('a'), sessionRow('b-with-a-much-longer-id-here')],
        newSession: const NewSessionView(
          prompt: CreatePrompt(
            input: '/srv/',
            inputRev: 1,
            workdirProblem:
                'Enter a directory on the server, or choose one below.',
            conversation: '',
            worktree: '',
            statusLine: 'offline · recent only',
            popup: CompletionPopup(
              candidates: [
                CandidateView(
                  path: '/srv/one',
                  label: '/srv/one',
                  recent: true,
                ),
              ],
              selected: 0,
              stale: false,
              loading: false,
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });
  testWidgets('a row whose history is importing says so', (tester) async {
    final semantics = tester.ensureSemantics();
    final plain = sessionRow('a');
    final importing = SessionRowView(
      sessionId: 'b',
      title: 'adopted',
      renameInitial: '',
      state: AgentState.idle,
      unread: 0,
      hasDraft: false,
      lastActivityLabel: plain.lastActivityLabel,
      importingLabel: 'importing history…',
      marksState: false,
      delete: const DeleteOfferViewNone(),
      removable: false,
      worktreeRemoved: false,
      archived: false,
    );
    await pump(tester, list(rows: [plain, importing]));
    expect(find.byKey(const Key('row-importing')), findsOneWidget);
    expect(find.text('importing history…'), findsOneWidget);
    expect(
      find.bySemanticsLabel(RegExp('^adopted, idle, importing history…, ')),
      findsOneWidget,
    );
    semantics.dispose();
  });

  testWidgets('a row reads as one sentence, its markers named', (tester) async {
    final semantics = tester.ensureSemantics();
    await pump(tester, list(rows: [sessionRow('a')]));
    expect(
      tester.getSemantics(find.byType(ListTile)),
      matchesSemantics(
        label:
            r'title a, rename queued, 3 unread, needs approval, '
            r'1 approval pending, draft saved, /srv/proj-a, $1.27, '
            'last active 5 min ago',
        isButton: true,
        isFocusable: true,
        hasEnabledState: true,
        isEnabled: true,
        hasSelectedState: true,
        hasTapAction: true,
        hasFocusAction: true,
        // The menu keeps its own node, with its name.
        children: [
          matchesSemantics(
            tooltip: 'Session actions',
            isButton: true,
            isFocusable: true,
            hasEnabledState: true,
            isEnabled: true,
            hasExpandedState: true,
            hasTapAction: true,
            hasFocusAction: true,
          ),
        ],
      ),
    );
    // No fragment is read on its own: not the bare count, not the badge.
    expect(find.bySemanticsLabel('3'), findsNothing);
    expect(find.bySemanticsLabel('approval'), findsNothing);
    semantics.dispose();
  });

  testWidgets('an archived row on the all list says so', (tester) async {
    final semantics = tester.ensureSemantics();
    await pump(
      tester,
      list(kind: ListKindView.all, rows: [sessionRow('a', archived: true)]),
    );
    expect(
      tester.getSemantics(find.byType(ListTile)),
      matchesSemantics(
        label:
            r'title a, rename queued, archived, 3 unread, needs approval, '
            r'1 approval pending, draft saved, /srv/proj-a, $1.27, '
            'last active 5 min ago',
        isButton: true,
        isFocusable: true,
        hasEnabledState: true,
        isEnabled: true,
        hasSelectedState: true,
        hasTapAction: true,
        hasFocusAction: true,
        // The menu keeps its own node, with its name.
        children: [
          matchesSemantics(
            tooltip: 'Session actions',
            isButton: true,
            isFocusable: true,
            hasEnabledState: true,
            isEnabled: true,
            hasExpandedState: true,
            hasTapAction: true,
            hasFocusAction: true,
          ),
        ],
      ),
    );
    semantics.dispose();
  });

  testWidgets('an errored row says the agent errored and why', (tester) async {
    final semantics = tester.ensureSemantics();
    final row = sessionRow('a');
    await pump(
      tester,
      list(
        rows: [
          SessionRowView(
            sessionId: 'e',
            title: 'broken',
            renameInitial: '',
            state: AgentState.errored,
            unread: 0,
            error: 'crashed',
            hasDraft: false,
            lastActivityLabel: row.lastActivityLabel,
            marksState: true,
            delete: const DeleteOfferViewNone(),
            removable: false,
            worktreeRemoved: false,
            archived: false,
          ),
        ],
      ),
    );
    expect(
      find.bySemanticsLabel(
        'broken, agent error: crashed, last active 5 min ago',
      ),
      findsOneWidget,
    );
    semantics.dispose();
  });

  testWidgets('a wide row shows the state icon, one title line and the path', (
    tester,
  ) async {
    await pump(tester, list(rows: [sessionRow('a')]));
    expect(find.byKey(const Key('row-state-a')), findsOneWidget);
    expect(find.text('approval'), findsNothing);
    expect(find.text('/srv/proj-a'), findsOneWidget);
    // The group header says `proj-a` too; only the row must not.
    expect(rowText('proj-a'), findsNothing);
    expect(tester.widget<Text>(find.textContaining('title a')).maxLines, 1);
  });

  group('on a phone', () {
    Future<void> phone(WidgetTester tester, SessionsShownList next) async {
      tester.view
        ..physicalSize = const Size(360, 780)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await pump(tester, next);
    }

    Future<void> openSheet(WidgetTester tester) async {
      await tester.tap(find.byKey(const Key('row-menu-a')));
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsOneWidget);
    }

    Future<void> tapInSheet(WidgetTester tester, String text) async {
      await tester.tap(
        find.descendant(
          of: find.byType(BottomSheet),
          matching: find.text(text),
        ),
      );
      await tester.pumpAndSettle();
    }

    testWidgets('a row shows a state icon, two title lines and the folder '
        'name, with nothing clipped', (tester) async {
      final semantics = tester.ensureSemantics();
      // Wider than the title's room on a phone, not twice as wide.
      const long = 'too long for one';
      await phone(tester, list(rows: [sessionRow('a', title: long)]));
      expect(tester.takeException(), isNull);
      expect(
        tester
            .widget<AgentStateIcon>(find.byKey(const Key('row-state-a')))
            .state,
        AgentState.awaitingApproval,
      );
      expect(find.text('approval'), findsNothing);
      expect(rowText('proj-a'), findsOneWidget);
      expect(find.text('/srv/proj-a'), findsNothing);
      for (final text in [
        '3',
        '1 approval pending',
        'draft',
        r'$1.27 · 5 min ago',
      ]) {
        expect(find.text(text), findsOneWidget, reason: text);
      }
      final title = find.textContaining(long);
      expect(tester.widget<Text>(title).maxLines, 2);
      expect(tester.getSize(title).height, greaterThan(30));
      expect(
        tester
            .renderObject<RenderParagraph>(
              find.descendant(of: title, matching: find.byType(RichText)),
            )
            .didExceedMaxLines,
        isFalse,
      );
      // The screen reader still hears the state and the whole path.
      expect(
        find.bySemanticsLabel(RegExp('^$long, rename queued, .*/srv/proj-a, ')),
        findsOneWidget,
      );
      semantics.dispose();
    });

    testWidgets('a first prompt longer than two lines ends in an ellipsis', (
      tester,
    ) async {
      // Rust sends the first prompt whole; the row fits it to its room.
      final long = 'word ' * 40;
      await phone(tester, list(rows: [sessionRow('a', title: long)]));
      expect(tester.takeException(), isNull);
      final title = find.textContaining(long);
      expect(tester.widget<Text>(title).overflow, TextOverflow.ellipsis);
      expect(
        tester
            .renderObject<RenderParagraph>(
              find.descendant(of: title, matching: find.byType(RichText)),
            )
            .didExceedMaxLines,
        isTrue,
      );
    });

    testWidgets('the menu is a sheet with the full name and path; a tap '
        'closes it and runs the action', (tester) async {
      await phone(tester, list(rows: [sessionRow('a')]));
      await openSheet(tester);
      expect(find.widgetWithText(SelectableText, 'title a'), findsOneWidget);
      expect(
        find.widgetWithText(SelectableText, '/srv/proj-a'),
        findsOneWidget,
      );
      expect(find.text('Delete…'), findsNothing);
      await tapInSheet(tester, 'Rename');
      expect(find.byType(BottomSheet), findsNothing);
      expect(renameField, findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();

      await openSheet(tester);
      await tapInSheet(tester, 'Archive');
      expect(find.byType(BottomSheet), findsNothing);

      await pump(
        tester,
        list(
          kind: ListKindView.archived,
          rows: [sessionRow('a', archived: true)],
        ),
      );
      await openSheet(tester);
      await tapInSheet(tester, 'Unarchive');
      expect(asked, [
        const SessionsIntentSetArchived(sessionId: 'a', archived: true),
        const SessionsIntentSetArchived(sessionId: 'a', archived: false),
      ]);
    });

    testWidgets('delete from the sheet asks first, then deletes', (
      tester,
    ) async {
      await phone(
        tester,
        list(
          kind: ListKindView.archived,
          rows: [sessionRow('a', archived: true, deletable: true)],
        ),
      );
      await openSheet(tester);
      final delete = tester.widget<Text>(
        find.descendant(
          of: find.byType(BottomSheet),
          matching: find.text('Delete…'),
        ),
      );
      expect(
        delete.style?.color,
        Theme.of(tester.element(find.byType(BottomSheet))).colorScheme.error,
      );
      await tapInSheet(tester, 'Delete…');
      expect(find.byType(BottomSheet), findsNothing);
      expect(find.textContaining('It stays on the server'), findsOneWidget);
      await tester.tap(find.text('Delete'));
      await tester.pumpAndSettle();
      expect(asked, [
        const SessionsIntentDelete(
          sessionId: 'a',
          from: DeleteFromView.thisDevice,
        ),
      ]);
    });

    testWidgets('remove worktree from the sheet asks first, then removes', (
      tester,
    ) async {
      await phone(
        tester,
        list(
          kind: ListKindView.archived,
          rows: [
            sessionRow('a', archived: true, removable: true, branch: 'feat-x'),
          ],
        ),
      );
      await openSheet(tester);
      final remove = tester.widget<Text>(
        find.descendant(
          of: find.byType(BottomSheet),
          matching: find.text('Remove worktree'),
        ),
      );
      expect(
        remove.style?.color,
        Theme.of(tester.element(find.byType(BottomSheet))).colorScheme.error,
      );
      await tapInSheet(tester, 'Remove worktree');
      expect(find.byType(BottomSheet), findsNothing);
      expect(find.textContaining('not merged'), findsOneWidget);
      await tester.tap(find.text('Remove'));
      await tester.pumpAndSettle();
      expect(asked, [const SessionsIntentRemoveWorktree(sessionId: 'a')]);
    });

    testWidgets('a blocked delete in the sheet is dimmed with why under it', (
      tester,
    ) async {
      const why = 'cannot delete title a yet: answer or cancel first';
      await phone(
        tester,
        list(
          kind: ListKindView.archived,
          rows: [sessionRow('a', archived: true, blocked: why)],
        ),
      );
      await openSheet(tester);
      expect(find.text(why), findsOneWidget);
      final tile = find.ancestor(
        of: find.text('Delete…'),
        matching: find.byType(ListTile),
      );
      expect(tester.widget<ListTile>(tile).enabled, isFalse);
      expect(asked, isEmpty);
    });
  });
}
