import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/sessions/create_dialog.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

const _field = Key('create-workdir');

void main() {
  late List<CreatePromptIntent> sent;

  Future<void> pump(
    WidgetTester tester,
    CreatePrompt prompt, {
    VoidCallback? onPickConversation,
    String? failure,
  }) async {
    await tester.pumpWidget(
      MaterialApp(
        home: CreateDialog(
          prompt: prompt,
          send: sent.add,
          onPickConversation: onPickConversation,
          failure: failure,
        ),
      ),
    );
    await tester.pump();
  }

  setUp(() => sent = []);

  testWidgets('typing and the keys send their intents', (tester) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '',
        inputRev: 4,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
      ),
    );
    await tester.enterText(find.byKey(_field), '/srv/');
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    expect(sent, [
      const CreatePromptIntentWorkdirTyped(rev: 4, workdir: '/srv/'),
      const CreatePromptIntentComplete(),
      const CreatePromptIntentAccept(),
      const CreatePromptIntentCancel(),
    ]);
  });

  testWidgets('the id field sends its edits; Enter in it creates', (
    tester,
  ) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '',
        inputRev: 4,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
      ),
    );
    expect(
      find.text('Continue a Claude Code session (paste its id)'),
      findsOneWidget,
    );
    await tester.enterText(find.byKey(const Key('create-conversation')), 'abc');
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    expect(sent, [
      const CreatePromptIntentConversationTyped(rev: 4, conversation: 'abc'),
      const CreatePromptIntentAccept(),
    ]);
  });

  testWidgets('the worktree field sends its edits; Enter in it creates', (
    tester,
  ) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '',
        inputRev: 4,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
      ),
    );
    expect(find.text('New worktree on branch (optional)'), findsOneWidget);
    await tester.enterText(find.byKey(const Key('create-worktree')), 'feat/x');
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    expect(sent, [
      const CreatePromptIntentWorktreeTyped(rev: 4, worktree: 'feat/x'),
      const CreatePromptIntentAccept(),
    ]);
  });

  testWidgets('the popup lists candidates; arrows move, a tap takes one', (
    tester,
  ) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '/srv/',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: 'more not shown · keep typing',
        popup: CompletionPopup(
          candidates: [
            CandidateView(path: '/srv/one', label: '/srv/one', recent: true),
            CandidateView(path: '/srv/two', label: '/srv/two', recent: false),
          ],
          selected: 0,
          stale: false,
          loading: false,
        ),
      ),
    );
    expect(find.text('/srv/one'), findsOneWidget);
    expect(find.text('/srv/two'), findsOneWidget);
    expect(find.text('recent'), findsOneWidget);
    expect(find.text('more not shown · keep typing'), findsOneWidget);
    expect(
      tester.widget<TextField>(find.byKey(_field)).controller!.text,
      '/srv/',
    );

    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.tap(find.text('/srv/two'));
    expect(sent, [
      const CreatePromptIntentMove(up: false),
      const CreatePromptIntentMove(up: true),
      const CreatePromptIntentEnter(path: '/srv/two'),
    ]);
  });

  testWidgets('a new input rev fills the three fields; the same rev does not', (
    tester,
  ) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '',
        inputRev: 0,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
      ),
    );
    await tester.enterText(find.byKey(_field), '/sr');
    await tester.enterText(find.byKey(const Key('create-conversation')), 'abc');
    await tester.enterText(find.byKey(const Key('create-worktree')), 'feat');
    await pump(
      tester,
      const CreatePrompt(
        input: '',
        inputRev: 0,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
      ),
    );
    List<String> texts() => [
      for (final key in [
        _field,
        const Key('create-conversation'),
        const Key('create-worktree'),
      ])
        tester.widget<TextField>(find.byKey(key)).controller!.text,
    ];
    expect(texts(), ['/sr', 'abc', 'feat']);
    await pump(
      tester,
      const CreatePrompt(
        input: '/srv/one/',
        inputRev: 1,
        conversation: 'sess-9',
        worktree: 'feat/x',
        statusLine: '↓ choose · Tab complete · Enter create',
      ),
    );
    expect(texts(), ['/srv/one/', 'sess-9', 'feat/x']);
  });

  testWidgets('an empty listing says so', (tester) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '/nope',
        inputRev: 0,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
        popup: CompletionPopup(
          candidates: [],
          selected: 0,
          stale: false,
          loading: false,
          emptyLabel: 'no matching directories',
        ),
      ),
    );
    expect(find.text('no matching directories'), findsOneWidget);
  });

  testWidgets('the dialog keeps its size while the list changes', (
    tester,
  ) async {
    const input = '/srv/';
    CandidateView row(int i) =>
        CandidateView(path: '/srv/d$i', label: 'd$i', recent: false);
    final sizes = <Size>[];
    Future<void> show(CompletionPopup? popup, {String? problem}) async {
      await pump(
        tester,
        CreatePrompt(
          input: input,
          inputRev: 1,
          conversation: '',
          worktree: '',
          statusLine: '↓ choose · Tab complete · Enter create',
          workdirProblem: problem,
          popup: popup,
        ),
      );
      expect(tester.takeException(), isNull, reason: 'no overflow');
      sizes.add(tester.getSize(find.byType(AlertDialog)));
    }

    await show(null);
    await show(
      const CompletionPopup(candidates: [], stale: false, loading: true),
    );
    await show(
      const CompletionPopup(
        candidates: [],
        stale: false,
        loading: false,
        emptyLabel: 'no matching directories',
      ),
    );
    await show(
      CompletionPopup(
        candidates: [row(0), row(1)],
        stale: false,
        loading: false,
      ),
    );
    await show(
      CompletionPopup(
        candidates: [for (var i = 0; i < 10; i++) row(i)],
        selected: 3,
        stale: false,
        loading: false,
      ),
    );
    await show(
      CompletionPopup(candidates: [row(0), row(1)], stale: true, loading: true),
    );
    await show(
      CompletionPopup(candidates: [row(0)], stale: false, loading: false),
    );
    await show(null, problem: 'Enter a directory.');
    expect(find.text('Enter a directory.'), findsOneWidget);
    expect(sizes, hasLength(8));
    expect(sizes, everyElement(sizes.first));
  });

  testWidgets('the list fits a short window', (tester) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    Future<double> boxHeight(List<CandidateView> candidates) async {
      await pump(
        tester,
        CreatePrompt(
          input: '/srv/',
          inputRev: 1,
          conversation: '',
          worktree: '',
          statusLine: '↓ choose · Tab complete · Enter create',
          popup: CompletionPopup(
            candidates: candidates,
            stale: false,
            loading: false,
          ),
        ),
      );
      expect(tester.takeException(), isNull, reason: 'no overflow');
      return tester.getSize(find.byKey(const Key('completion-popup'))).height;
    }

    final none = await boxHeight(<CandidateView>[]);
    final many = await boxHeight([
      for (var i = 0; i < 10; i++)
        CandidateView(path: '/srv/d$i', label: 'd$i', recent: false),
    ]);
    expect(many, none, reason: 'the height never follows the candidates');
    expect(many, greaterThan(0));
    expect(many, lessThanOrEqualTo(240));
  });

  testWidgets('loading shows a progress bar', (tester) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '/srv/',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
        popup: CompletionPopup(candidates: [], stale: false, loading: true),
      ),
    );
    expect(find.byType(LinearProgressIndicator), findsOneWidget);
    await pump(
      tester,
      const CreatePrompt(
        input: '/srv/',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
        popup: CompletionPopup(candidates: [], stale: false, loading: false),
      ),
    );
    expect(find.byType(LinearProgressIndicator), findsNothing);
  });

  testWidgets('stale rows are dimmed and ignore taps', (tester) async {
    const row = CandidateView(path: '/srv/one', label: 'one', recent: false);
    Finder dimmed() => find.ancestor(
      of: find.text('one'),
      matching: find.byWidgetPredicate(
        (widget) => widget is Opacity && widget.opacity == 0.5,
      ),
    );

    await pump(
      tester,
      const CreatePrompt(
        input: '/srv/',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
        popup: CompletionPopup(candidates: [row], stale: true, loading: true),
      ),
    );
    expect(dimmed(), findsOneWidget);
    // The tap is meant to miss: IgnorePointer lets it through to nothing.
    await tester.tap(find.text('one'), warnIfMissed: false);
    expect(sent, isEmpty, reason: 'a stale row is not taken');

    await pump(
      tester,
      const CreatePrompt(
        input: '/srv/',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
        popup: CompletionPopup(candidates: [row], stale: false, loading: false),
      ),
    );
    expect(dimmed(), findsNothing);
    await tester.tap(find.text('one'));
    expect(sent, [const CreatePromptIntentEnter(path: '/srv/one')]);
  });

  testWidgets('rows show their label', (tester) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '/srv/',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
        popup: CompletionPopup(
          candidates: [
            CandidateView(path: '/srv/api', label: 'api', recent: false),
          ],
          stale: false,
          loading: false,
        ),
      ),
    );
    expect(find.text('api'), findsOneWidget);
    expect(find.text('/srv/api'), findsNothing);
  });

  testWidgets('the line under the box is the one Rust sends', (tester) async {
    const row = CandidateView(path: '/srv/one', label: 'one', recent: false);
    Future<void> showLine(String line) => pump(
      tester,
      CreatePrompt(
        input: '/srv/',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: line,
        popup: const CompletionPopup(
          candidates: [row],
          selected: 0,
          stale: false,
          loading: false,
        ),
      ),
    );

    await showLine('Enter open · Esc unselect');
    expect(find.text('Enter open · Esc unselect'), findsOneWidget);
    await showLine('offline · recent only');
    expect(find.text('offline · recent only'), findsOneWidget);
    expect(find.textContaining('Esc unselect'), findsNothing);
  });

  testWidgets('a conversation is picked only where the page offers it', (
    tester,
  ) async {
    const prompt = CreatePrompt(
      input: '',
      inputRev: 1,
      conversation: '',
      worktree: '',
      statusLine: '↓ choose · Tab complete · Enter create',
    );
    const button = Key('create-pick-conversation');
    await pump(tester, prompt);
    expect(find.byKey(button), findsNothing);

    var picks = 0;
    await pump(tester, prompt, onPickConversation: () => picks++);
    await tester.tap(find.byKey(button));
    expect(picks, 1);
    expect(sent, isEmpty);
  });

  testWidgets('a failure shows in the dialog', (tester) async {
    await pump(
      tester,
      const CreatePrompt(
        input: '/srv',
        inputRev: 1,
        conversation: '',
        worktree: '',
        statusLine: '↓ choose · Tab complete · Enter create',
      ),
      failure: 'The session was not created.',
    );
    expect(tester.takeException(), isNull, reason: 'no overflow');
    expect(find.text('The session was not created.'), findsOneWidget);
  });
}
