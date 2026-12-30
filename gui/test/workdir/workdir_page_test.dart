import 'dart:async';
import 'dart:ui' show PointerDeviceKind;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:skywave_gui/workdir/opening.dart';
import 'package:skywave_gui/workdir/pushing.dart';
import 'package:skywave_gui/workdir/saving.dart';
import 'package:skywave_gui/workdir/workdir_files.dart';
import 'package:skywave_gui/workdir/workdir_page.dart';

import '../fakes.dart';

void main() {
  // What the page asks of the system; each test sets the ones it drives.
  late OpenWorkdirFile opener;
  late OpenTextFile textOpener;
  late SaveWorkdirFile saver;
  late PickPushFile picker;
  setUp(() {
    opener = ({required source, required name}) async {};
    textOpener = (_) async {};
    saver = ({required source, required name}) async => null;
    picker = () async => null;
  });
  final files = WorkdirFiles(
    open: ({required source, required name}) =>
        opener(source: source, name: name),
    openText: (source) => textOpener(source),
    save: ({required source, required name}) =>
        saver(source: source, name: name),
    pick: () => picker(),
  );

  WorkdirScreen screen({
    WorkdirPaneKind pane = WorkdirPaneKind.changes,
    String path = '',
    String header = 'main @ 1a2b3c4 · taken 12:00:00',
    String? fetchLabel,
    bool fetchFailed = false,
    String? wording,
    List<String> notes = const [],
    List<WorkdirChangeRow> changes = const [],
    List<WorkdirCommitRow> commits = const [],
    bool canGoUp = false,
    bool canGoBack = false,
    WorkdirOpenedFile? opened,
    WorkdirPushProposal? pushProposal,
    String sessionId = 's-1',
    List<WorkdirEntryRow> entries = const [],
    WorkdirContent? content,
    List<WorkdirDownloadRow> downloads = const [],
    List<WorkdirPushRow> pushes = const [],
  }) => WorkdirScreen(
    sessionId: sessionId,
    title: 'fix the build',
    workdir: '/srv/work',
    pane: pane,
    path: path,
    lastDir: 'src',
    header: header,
    fetchLabel: fetchLabel,
    fetchFailed: fetchFailed,
    wording: wording,
    notes: notes,
    changes: changes,
    commits: commits,
    canGoUp: canGoUp,
    canGoBack: canGoBack,
    opened: opened,
    pushProposal: pushProposal,
    entries: entries,
    content: content,
    downloads: downloads,
    pushes: pushes,
  );

  late StreamController<WorkdirShown> shown;
  late StreamController<WorkdirTextShown> texts;
  late ValueNotifier<int> epoch;
  late List<bool> inside;
  late int backs;
  setUp(() {
    shown = StreamController.broadcast(sync: true);
    texts = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    inside = [];
    backs = 0;
  });
  tearDown(() {
    unawaited(shown.close());
    unawaited(texts.close());
    epoch.dispose();
  });

  Future<List<WorkdirIntent>> place(WidgetTester tester) async {
    final sent = <WorkdirIntent>[];
    await tester.pumpWidget(
      MaterialApp(
        home: WorkdirPage(
          key: UniqueKey(),
          channel: WorkdirChannel(
            shown: shown.stream,
            send: sent.add,
            epoch: epoch,
          ),
          text: texts.stream,
          link: silentLink(),
          sessionId: 's-1',
          onBack: () => backs++,
          onBackInside: (_, {required active}) => inside.add(active),
          files: files,
        ),
      ),
    );
    return sent;
  }

  WorkdirTextShown textOf(
    String blobId,
    List<WorkdirLine> lines, {
    String? cut,
    String sessionId = 's-1',
  }) => WorkdirTextShown(
    sessionId: sessionId,
    blobId: blobId,
    lines: lines,
    cut: cut,
  );

  /// Shows the page with [s] on it, after the [text] it names, and drops the
  /// `Open` it sends.
  Future<List<WorkdirIntent>> pump(
    WidgetTester tester,
    WorkdirScreen s, {
    WorkdirTextShown? text,
  }) async {
    final sent = await place(tester);
    sent.clear();
    if (text != null) texts.add(text);
    shown.add(WorkdirShownWorkdir(workdir: s));
    await tester.pump();
    return sent;
  }

  testWidgets('it opens on its session with the epoch, again when that '
      'changes, and closes its visit', (tester) async {
    final sent = await place(tester);
    final open = sent.single as WorkdirIntentOpen;
    expect((open.epoch, open.sessionId), (3, 's-1'));
    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [
      open,
      WorkdirIntentOpen(epoch: 4, visit: open.visit, sessionId: 's-1'),
      WorkdirIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('it says whether back stays on it, and ignores another '
      "session's screen", (tester) async {
    await pump(tester, screen(canGoBack: true));
    shown.add(WorkdirShownWorkdir(workdir: screen(sessionId: 's-2')));
    expect(inside.last, isTrue);
    shown.add(WorkdirShownWorkdir(workdir: screen()));
    expect(inside.last, isFalse);
  });

  testWidgets('a failure shows until the next intent', (tester) async {
    await pump(tester, screen());
    shown.add(const WorkdirShownFailed(message: 'No room.'));
    await tester.pump();
    shown.add(WorkdirShownWorkdir(workdir: screen()));
    await tester.pump();
    expect(find.text('No room.'), findsOneWidget);
    await tester.tap(find.byTooltip('Refresh'));
    await tester.pump();
    expect(find.text('No room.'), findsNothing);
  });

  testWidgets('a file Rust opens is opened once, and once more after a '
      'restart of the hub', (tester) async {
    final opens = <(String, String)>[];
    opener = ({required String source, required String name}) async {
      opens.add((source, name));
    };
    final here = screen(
      opened: const WorkdirOpenedFile(
        number: 1,
        path: '/data/blobs/c',
        name: 'page.html',
        staleLabel: 'Opened the copy on this device.',
      ),
    );
    await pump(tester, here);
    expect(find.text('Opened the copy on this device.'), findsOneWidget);
    shown.add(WorkdirShownWorkdir(workdir: here));
    expect(opens, [('/data/blobs/c', 'page.html')]);
    epoch.value = 4;
    shown.add(WorkdirShownWorkdir(workdir: here));
    expect(opens, hasLength(2));
    await tester.pump();
  });

  testWidgets('the changes list their files and open their diffs', (
    tester,
  ) async {
    final sent = await pump(
      tester,
      screen(
        fetchLabel: 'Loading…',
        notes: ['Showing 2 of 3 changed files.'],
        changes: const [
          WorkdirChangeRow(
            change: WorkdirChangeKind.modified,
            mark: 'M',
            changeLabel: 'modified',
            pathLabel: 'src/a.rs',
            path: 'src/a.rs',
            countsLabel: '+1 −1',
            untracked: false,
          ),
          WorkdirChangeRow(
            change: WorkdirChangeKind.untracked,
            mark: '?',
            changeLabel: 'untracked',
            pathLabel: 'new.txt',
            path: 'new.txt',
            untracked: true,
          ),
        ],
      ),
    );
    for (final text in [
      'fix the build',
      '/srv/work',
      'M',
      'src/a.rs',
      '+1 −1',
      '?',
      'new.txt',
      'Showing 2 of 3 changed files.',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    expect(
      find.textContaining(
        'main @ 1a2b3c4 · taken 12:00:00 · Loading…',
        findRichText: true,
      ),
      findsOneWidget,
    );

    await tester.tap(find.text('new.txt'));
    await tester.tap(find.byKey(const Key('workdir-tab-files')));
    await tester.tap(find.byKey(const Key('workdir-tab-changes')));
    await tester.tap(find.byKey(const Key('workdir-tab-commits')));
    await tester.tap(find.byTooltip('Refresh'));
    await tester.tap(find.byType(BackButton));
    expect(sent, [
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.diff,
        path: 'new.txt',
        untracked: true,
      ),
      const WorkdirIntentShowFiles(),
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.changes,
        path: '',
        untracked: false,
      ),
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.commits,
        path: '',
        untracked: false,
      ),
      const WorkdirIntentRefresh(),
    ]);
    expect(backs, 1);
  });

  testWidgets('the commits list their commits', (tester) async {
    final sent = await pump(
      tester,
      screen(
        pane: WorkdirPaneKind.commits,
        header: 'main · taken 12:00:00',
        notes: ['Showing the newest 2 commits.'],
        commits: const [
          WorkdirCommitRow(
            short: 'a1b2c3d',
            subject: 'Add the log',
            author: 'Ada',
            timeLabel: '3 h ago',
          ),
          WorkdirCommitRow(short: 'e4f5a6b', subject: 'First', author: 'Zoë'),
        ],
      ),
    );
    for (final text in [
      'a1b2c3d',
      'Add the log',
      'Ada · 3 h ago',
      'e4f5a6b',
      'First',
      'Zoë',
      'Showing the newest 2 commits.',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    bool selected(String key) =>
        tester.widget<ChoiceChip>(find.byKey(Key(key))).selected;
    expect(selected('workdir-tab-commits'), isTrue);
    expect(selected('workdir-tab-files'), isFalse);
    expect(selected('workdir-tab-changes'), isFalse);

    // A commit opens nothing; the chips move the pane as the others do.
    await tester.tap(find.text('Add the log'));
    await tester.tap(find.byKey(const Key('workdir-tab-commits')));
    await tester.tap(find.byKey(const Key('workdir-tab-changes')));
    await tester.tap(find.byKey(const Key('workdir-tab-files')));
    expect(sent, [
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.commits,
        path: '',
        untracked: false,
      ),
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.changes,
        path: '',
        untracked: false,
      ),
      const WorkdirIntentShowFiles(),
    ]);
  });

  testWidgets('a workdir outside git says so', (tester) async {
    await pump(
      tester,
      screen(
        header: 'Changes',
        wording: 'Not a git repository. Browse the files under Files.',
        fetchLabel: 'Refresh failed: offline',
        fetchFailed: true,
      ),
    );
    expect(
      find.text('Not a git repository. Browse the files under Files.'),
      findsOneWidget,
    );
    expect(
      find.textContaining('Refresh failed: offline', findRichText: true),
      findsOneWidget,
    );
    expect(find.byType(ListTile), findsNothing);
  });

  testWidgets('a diff shows its lines, with Open once downloaded', (
    tester,
  ) async {
    final sent = await pump(
      tester,
      screen(
        pane: WorkdirPaneKind.diff,
        path: 'src/a.rs',
        header: 'M src/a.rs  +1 −1',
        content: const WorkdirContent(
          blob: BlobFacts(
            blobId: 'b-1',
            state: BlobStateKind.available,
            label: 'downloaded',
            canDownload: false,
          ),
          localPath: '/data/blobs/b',
          textBlob: 'b-1',
        ),
      ),
      text: textOf('b-1', const [
        WorkdirLine(kind: WorkdirLineKind.hunk, text: '@@ -1 +1 @@'),
        WorkdirLine(kind: WorkdirLineKind.removed, text: '---x'),
        WorkdirLine(kind: WorkdirLineKind.added, text: '+new'),
      ], cut: 'cut short: 1.0 MiB of 3.0 MiB shown'),
    );
    for (final text in [
      '@@ -1 +1 @@',
      '---x',
      '+new',
      'downloaded',
      'cut short: 1.0 MiB of 3.0 MiB shown',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    // A diff has no line numbers.
    expect(find.textContaining('1  '), findsNothing);
    expect(find.text('Download'), findsNothing);
    final removed = tester.widget<Text>(find.text('---x'));
    final added = tester.widget<Text>(find.text('+new'));
    expect(removed.style?.color, isNot(added.style?.color));

    final texts = <String>[];
    textOpener = (source) async => texts.add(source);
    await tester.tap(find.text('Open'));
    expect(texts, ['/data/blobs/b']);
    expect(sent, isEmpty);
  });

  testWidgets('a failed download offers Download', (tester) async {
    final sent = await pump(
      tester,
      screen(
        pane: WorkdirPaneKind.file,
        path: 'src/a.rs',
        header: 'src/a.rs  812 B',
        content: const WorkdirContent(
          blob: BlobFacts(
            blobId: 'b-2',
            state: BlobStateKind.failed,
            label: 'download failed: offline · 812 B',
            canDownload: true,
          ),
        ),
      ),
    );
    expect(find.text('Open'), findsNothing);
    await tester.tap(find.text('Download'));
    expect(sent, [const WorkdirIntentDownloadBlob(blobId: 'b-2')]);
  });

  testWidgets('a file shows numbered lines', (tester) async {
    await pump(
      tester,
      screen(
        pane: WorkdirPaneKind.file,
        path: 'src/main.rs',
        header: 'src/main.rs  25 B',
        content: const WorkdirContent(
          blob: BlobFacts(
            blobId: 'b-3',
            state: BlobStateKind.available,
            label: 'downloaded',
            canDownload: false,
          ),
          localPath: '/data/blobs/b',
          textBlob: 'b-3',
        ),
      ),
      text: textOf('b-3', const [
        WorkdirLine(kind: WorkdirLineKind.plain, text: 'fn main() {}'),
        WorkdirLine(kind: WorkdirLineKind.plain, text: '-not a diff'),
      ]),
    );
    expect(find.text('fn main() {}'), findsOneWidget);
    expect(find.text('1  '), findsOneWidget);
    expect(find.text('2  '), findsOneWidget);
  });

  testWidgets('only the text the screen names is shown, and it stays for the '
      'next screens', (tester) async {
    WorkdirTextShown line(String blobId, String text, {String? sessionId}) =>
        textOf(blobId, [
          WorkdirLine(kind: WorkdirLineKind.plain, text: text),
        ], sessionId: sessionId ?? 's-1');
    WorkdirShown naming(String? blobId, {String header = 'a.txt'}) =>
        WorkdirShownWorkdir(
          workdir: screen(
            pane: WorkdirPaneKind.file,
            path: 'a.txt',
            header: header,
            content: WorkdirContent(
              blob: const BlobFacts(
                blobId: 'b-1',
                state: BlobStateKind.available,
                label: 'downloaded',
                canDownload: false,
              ),
              textBlob: blobId,
            ),
          ),
        );
    await place(tester);
    texts.add(line('b-1', 'one'));
    shown.add(naming('b-1'));
    await tester.pump();
    expect(find.text('one'), findsOneWidget);

    shown.add(naming('b-1', header: 'a.txt  4 B'));
    await tester.pump();
    expect(find.text('a.txt  4 B', findRichText: true), findsOneWidget);
    expect(find.text('one'), findsOneWidget);

    texts.add(line('b-9', 'of another page', sessionId: 's-2'));
    shown.add(naming('b-1'));
    await tester.pump();
    expect(find.text('one'), findsOneWidget);

    shown.add(naming(null));
    await tester.pump();
    expect(find.text('one'), findsNothing);
    shown.add(naming('b-2'));
    await tester.pump();
    expect(find.text('one'), findsNothing);
    texts.add(line('b-2', 'two'));
    shown.add(naming('b-2'));
    await tester.pump();
    expect(find.text('two'), findsOneWidget);
  });

  // A file of two lines with a blank one between, and the clipboard writes.
  Future<List<String>> pumpThreeLines(WidgetTester tester) async {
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
      screen(
        pane: WorkdirPaneKind.file,
        path: 'src/main.rs',
        header: 'src/main.rs  25 B',
        content: const WorkdirContent(
          blob: BlobFacts(
            blobId: 'b-3',
            state: BlobStateKind.available,
            label: 'downloaded',
            canDownload: false,
          ),
          localPath: '/data/blobs/b',
          textBlob: 'b-3',
        ),
      ),
      text: textOf('b-3', const [
        WorkdirLine(kind: WorkdirLineKind.plain, text: 'fn main() {}'),
        WorkdirLine(kind: WorkdirLineKind.plain, text: ''),
        WorkdirLine(kind: WorkdirLineKind.plain, text: '-not a diff'),
      ]),
    );
    return copied;
  }

  Future<void> copyShortcut(WidgetTester tester, {bool all = false}) async {
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    if (all) {
      await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
    }
    await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pumpAndSettle();
  }

  testWidgets(
    'a file\'s lines are copied one per line, without their numbers',
    (tester) async {
      final copied = await pumpThreeLines(tester);
      await tester.tap(find.text('fn main() {}'));
      await tester.pump();
      await copyShortcut(tester, all: true);
      expect(copied, ['fn main() {}\n\n-not a diff\n']);
      expect(copied.single, isNot(contains('1  ')));
      expect(copied.single, isNot(contains('2  ')));
      expect(copied.single, isNot(contains('3  ')));
      // The lines sit as far apart as plain Text lines do: three lines of the
      // same style, the blank one included, and no extra line per line.
      final first = find.text('fn main() {}');
      final style = tester.widget<Text>(first).style;
      final line = tester.getSize(first).height;
      expect(
        tester.getTopLeft(find.text('-not a diff')).dy -
            tester.getTopLeft(first).dy,
        2 * line,
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Column(
            children: [
              Text('a', style: style),
              Text('b', style: style),
            ],
          ),
        ),
      );
      expect(tester.getSize(find.text('a')).height, line);
      expect(
        tester.getTopLeft(find.text('b')).dy -
            tester.getTopLeft(find.text('a')).dy,
        line,
      );
    },
  );

  testWidgets('part of one line copies only that part', (tester) async {
    final copied = await pumpThreeLines(tester);
    final line = find.text('fn main() {}');
    final from = tester.getTopLeft(line) + const Offset(1, 4);
    // The Text spans the page, so aim a few characters in, not at its centre.
    final to = from + const Offset(30, 0);
    final gesture = await tester.startGesture(
      from,
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump();
    await gesture.moveTo(to);
    await tester.pump();
    await gesture.up();
    await tester.pumpAndSettle();
    await copyShortcut(tester);
    expect(copied, hasLength(1));
    expect(copied.single, isNotEmpty);
    expect(copied.single, isNot(contains('\n')));
    expect('fn main() {}'.startsWith(copied.single), isTrue);
    expect(copied.single.length, lessThan('fn main() {}'.length));
  });

  testWidgets('a file entry offers Open and Download, a directory does not', (
    tester,
  ) async {
    final sent = await pump(
      tester,
      screen(
        pane: WorkdirPaneKind.dir,
        path: 'src',
        entries: const [
          WorkdirEntryRow(
            name: 'a/',
            opens: WorkdirPaneKind.dir,
            path: 'src/a',
          ),
          WorkdirEntryRow(
            name: 'b.rs',
            detail: '812 B',
            opens: WorkdirPaneKind.file,
            path: 'src/b.rs',
          ),
        ],
      ),
    );
    expect(find.byKey(const ValueKey('workdir-download-src/a')), findsNothing);
    expect(find.byKey(const ValueKey('workdir-open-src/a')), findsNothing);
    await tester.tap(find.byKey(const ValueKey('workdir-download-src/b.rs')));
    await tester.tap(find.byKey(const ValueKey('workdir-open-src/b.rs')));
    expect(sent, [
      const WorkdirIntentDownload(path: 'src/b.rs'),
      const WorkdirIntentOpenFile(path: 'src/b.rs'),
    ]);
  });

  testWidgets('the file pane downloads and opens the file it shows', (
    tester,
  ) async {
    await pump(tester, screen());
    expect(find.byTooltip('Download file'), findsNothing);
    expect(find.byKey(const ValueKey('workdir-open-file')), findsNothing);

    final sent = await pump(
      tester,
      screen(pane: WorkdirPaneKind.file, path: 'bin/app', header: 'bin/app'),
    );
    await tester.tap(find.byTooltip('Download file'));
    await tester.tap(find.byKey(const ValueKey('workdir-open-file')));
    expect(sent, [
      const WorkdirIntentDownload(path: 'bin/app'),
      const WorkdirIntentOpenFile(path: 'bin/app'),
    ]);
  });

  testWidgets('the downloads panel shows each download, retries and saves', (
    tester,
  ) async {
    final saves = <(String, String)>[];
    saver = ({required String source, required String name}) async {
      saves.add((source, name));
      return '/home/u/c.zip';
    };
    final sent = await pump(
      tester,
      screen(
        downloads: const [
          WorkdirDownloadRow(
            path: 'a.bin',
            name: 'a.bin',
            label: 'Asking the server…',
            failed: false,
            canCancel: false,
          ),
          WorkdirDownloadRow(
            path: 'b.bin',
            name: 'b.bin',
            label: 'Download failed: timed out',
            failed: true,
            canCancel: false,
          ),
          WorkdirDownloadRow(
            path: 'out/c.zip',
            name: 'c.zip',
            label: 'downloaded',
            failed: false,
            canCancel: false,
            localPath: '/data/blobs/c',
          ),
        ],
      ),
    );
    for (final text in [
      'Asking the server…',
      'Download failed: timed out',
      'downloaded',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    expect(find.text('Retry'), findsOneWidget);
    expect(find.text('Save…'), findsOneWidget);

    await tester.tap(find.text('Retry'));
    expect(sent, [const WorkdirIntentDownload(path: 'b.bin')]);

    // The panel is bounded, so its last row scrolls into view first.
    await tester.ensureVisible(find.text('Save…'));
    await tester.pump();
    await tester.tap(find.text('Save…'));
    await tester.pumpAndSettle();
    expect(saves, [('/data/blobs/c', 'c.zip')]);
    expect(find.byType(SnackBar), findsNothing);
    expect(find.byType(FailureNote), findsNothing);
  });

  testWidgets('a failed save goes to Rust with the reason', (tester) async {
    saver = ({required String source, required String name}) async {
      throw Exception('disk full');
    };
    final sent = await pump(
      tester,
      screen(
        downloads: const [
          WorkdirDownloadRow(
            path: 'out/c.zip',
            name: 'c.zip',
            label: 'downloaded',
            failed: false,
            canCancel: false,
            localPath: '/data/blobs/c',
          ),
        ],
      ),
    );
    await tester.tap(find.text('Save…'));
    await tester.pumpAndSettle();
    expect(sent, [
      const WorkdirIntentSaveFailed(
        file: 'out/c.zip',
        reason: 'Exception: disk full',
      ),
    ]);
  });

  WorkdirScreen downloaded(String path, String name) => screen(
    downloads: [
      WorkdirDownloadRow(
        path: path,
        name: name,
        label: 'downloaded',
        failed: false,
        canCancel: false,
        localPath: '/data/blobs/c',
      ),
    ],
  );

  testWidgets('Open hands the download to the opener under its name', (
    tester,
  ) async {
    final opens = <(String, String)>[];
    opener = ({required String source, required String name}) async {
      opens.add((source, name));
    };
    await pump(tester, downloaded('site/index.html', 'index.html'));
    await tester.tap(
      find.byKey(const ValueKey('download-open-site/index.html')),
    );
    await tester.pumpAndSettle();
    expect(opens, [('/data/blobs/c', 'index.html')]);
    expect(find.byType(SnackBar), findsNothing);
  });

  testWidgets('a failed open goes to Rust with the reason', (tester) async {
    opener = ({required String source, required String name}) async {
      throw Exception('no app for this file');
    };
    final sent = await pump(
      tester,
      downloaded('site/index.html', 'index.html'),
    );
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    expect(sent, [
      const WorkdirIntentOpenFailed(
        file: 'site/index.html',
        reason: 'Exception: no app for this file',
      ),
    ]);
  });

  testWidgets('a picked file goes to Rust, and its proposal is asked once '
      'before the push', (tester) async {
    picker = () async => '/home/u/notes.txt';
    final dir = screen(pane: WorkdirPaneKind.dir, path: 'src');
    final sent = await pump(tester, dir);
    await tester.tap(find.byKey(const ValueKey('workdir-push')));
    await tester.pumpAndSettle();
    expect(sent, [const WorkdirIntentPushPicked(source: '/home/u/notes.txt')]);
    expect(find.byKey(const Key('push-target-field')), findsNothing);

    WorkdirScreen proposing(int number, {String? problem}) => screen(
      pane: WorkdirPaneKind.dir,
      path: 'src',
      pushProposal: WorkdirPushProposal(
        number: number,
        source: '/home/u/notes.txt',
        path: problem == null ? 'src/notes.txt' : '',
        problem: problem,
      ),
    );
    shown.add(WorkdirShownWorkdir(workdir: proposing(1)));
    await tester.pumpAndSettle();
    expect(
      tester.widget<EditableText>(find.byType(EditableText)).controller.text,
      'src/notes.txt',
    );
    await tester.tap(find.byKey(const Key('push-target-ok')));
    await tester.pumpAndSettle();
    expect(
      sent.last,
      const WorkdirIntentPush(
        source: '/home/u/notes.txt',
        path: 'src/notes.txt',
      ),
    );

    // The same proposal sent again asks nothing.
    shown.add(WorkdirShownWorkdir(workdir: proposing(1)));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('push-target-field')), findsNothing);

    shown.add(WorkdirShownWorkdir(workdir: proposing(2)));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('push-target-field')),
      'docs/n.txt',
    );
    await tester.tap(find.byKey(const Key('push-target-ok')));
    await tester.pumpAndSettle();
    expect(
      sent.last,
      const WorkdirIntentPush(source: '/home/u/notes.txt', path: 'docs/n.txt'),
    );

    // A path Rust refused comes back as a proposal, the field marked.
    shown.add(
      WorkdirShownWorkdir(workdir: proposing(3, problem: 'Enter the path.')),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('push-target-field')), findsOneWidget);
    expect(find.text('Enter the path.'), findsOneWidget);
  });

  testWidgets('a cancelled pick or dialog pushes nothing; only the dir pane '
      'offers Push', (tester) async {
    final sent = await pump(
      tester,
      screen(pane: WorkdirPaneKind.dir, path: 'src'),
    );
    expect(find.byKey(const ValueKey('workdir-push')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('workdir-push')));
    await tester.pumpAndSettle();
    expect(sent, isEmpty);

    shown.add(
      WorkdirShownWorkdir(
        workdir: screen(
          pane: WorkdirPaneKind.dir,
          path: 'src',
          pushProposal: const WorkdirPushProposal(
            number: 1,
            source: '/home/u/notes.txt',
            path: 'src/notes.txt',
            problem: null,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('push-target-field')), findsOneWidget);
    await tester.tap(find.byKey(const Key('push-target-cancel')));
    await tester.pumpAndSettle();
    expect(sent, isEmpty);

    await pump(
      tester,
      screen(pane: WorkdirPaneKind.file, path: 'bin/app', header: 'bin/app'),
    );
    expect(find.byKey(const ValueKey('workdir-push')), findsNothing);
  });

  testWidgets('the pushes panel replaces after asking, and retries', (
    tester,
  ) async {
    final sha = List.filled(32, 'ab').join();
    final sent = await pump(
      tester,
      screen(
        pushes: [
          WorkdirPushRow(
            path: 'a.bin',
            source: '/home/u/a.bin',
            name: 'a.bin',
            label: 'Sending…',
            failed: false,
            canCancel: false,
          ),
          WorkdirPushRow(
            path: 'out/c.zip',
            source: '/home/u/c.zip',
            name: 'c.zip',
            label: 'A file is already there (3 B)',
            existingSha256: sha,
            failed: false,
            canCancel: false,
          ),
          WorkdirPushRow(
            path: 'b.bin',
            source: '/home/u/b.bin',
            name: 'b.bin',
            label: 'Push failed: timed out',
            failed: true,
            canCancel: false,
          ),
        ],
      ),
    );
    for (final text in [
      'Sending…',
      'A file is already there (3 B)',
      'Push failed: timed out',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }

    await tester.ensureVisible(find.text('Replace…'));
    await tester.pump();
    await tester.tap(find.text('Replace…'));
    await tester.pumpAndSettle();
    expect(
      find.text('Replace out/c.zip in the workdir with c.zip?'),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('confirm-cancel')));
    await tester.pumpAndSettle();
    expect(sent, isEmpty);

    await tester.tap(find.text('Replace…'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirm-ok')));
    await tester.pumpAndSettle();
    expect(sent, [
      WorkdirIntentPush(
        source: '/home/u/c.zip',
        path: 'out/c.zip',
        replace: sha,
      ),
    ]);

    await tester.ensureVisible(find.text('Retry'));
    await tester.pump();
    await tester.tap(find.text('Retry'));
    expect(sent, hasLength(2));
    expect(
      sent.last,
      const WorkdirIntentPush(source: '/home/u/b.bin', path: 'b.bin'),
    );
  });

  testWidgets(
    'a download or push under way cancels; a stopped download resumes',
    (tester) async {
      final sent = await pump(
        tester,
        screen(
          downloads: const [
            WorkdirDownloadRow(
              path: 'a.bin',
              name: 'a.bin',
              label: 'Asking the server…',
              failed: false,
              canCancel: true,
            ),
            WorkdirDownloadRow(
              path: 'b.bin',
              name: 'b.bin',
              label: 'not downloaded',
              failed: false,
              canCancel: false,
              blob: BlobFacts(
                blobId: 'b-1',
                state: BlobStateKind.notDownloaded,
                label: 'not downloaded',
                canDownload: true,
              ),
            ),
          ],
          pushes: const [
            WorkdirPushRow(
              path: 'c.bin',
              source: '/home/u/c.bin',
              name: 'c.bin',
              label: 'Sending…',
              failed: false,
              canCancel: true,
            ),
          ],
        ),
      );
      await tester.ensureVisible(
        find.byKey(const ValueKey('download-cancel-a.bin')),
      );
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('download-cancel-a.bin')));
      await tester.ensureVisible(
        find.byKey(const ValueKey('download-resume-b.bin')),
      );
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('download-resume-b.bin')));
      await tester.ensureVisible(
        find.byKey(const ValueKey('push-cancel-c.bin')),
      );
      await tester.pump();
      await tester.tap(find.byKey(const ValueKey('push-cancel-c.bin')));
      expect(sent, [
        const WorkdirIntentCancelDownload(path: 'a.bin'),
        const WorkdirIntentDownloadBlob(blobId: 'b-1'),
        const WorkdirIntentCancelPush(path: 'c.bin'),
      ]);
    },
  );

  testWidgets('a file listing opens entries and goes up', (tester) async {
    final sent = await pump(
      tester,
      screen(
        pane: WorkdirPaneKind.dir,
        path: 'src',
        header: './src · taken 12:00:00',
        canGoUp: true,
        notes: ['Showing the first 1,000 entries.'],
        entries: const [
          WorkdirEntryRow(
            name: 'a/',
            opens: WorkdirPaneKind.dir,
            path: 'src/a',
          ),
          WorkdirEntryRow(
            name: 'b.rs',
            detail: '812 B',
            opens: WorkdirPaneKind.file,
            path: 'src/b.rs',
          ),
        ],
      ),
    );
    for (final text in [
      '../',
      'a/',
      'b.rs',
      '812 B',
      'Showing the first 1,000 entries.',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    await tester.tap(find.text('a/'));
    await tester.tap(find.text('b.rs'));
    await tester.tap(find.text('../'));
    await tester.tap(find.byKey(const Key('workdir-tab-files')));
    await tester.tap(find.byKey(const Key('workdir-tab-changes')));
    expect(sent, [
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.dir,
        path: 'src/a',
        untracked: false,
      ),
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.file,
        path: 'src/b.rs',
        untracked: false,
      ),
      const WorkdirIntentBack(),
      const WorkdirIntentShowFiles(),
      const WorkdirIntentShow(
        pane: WorkdirPaneKind.changes,
        path: '',
        untracked: false,
      ),
    ]);
  });

  testWidgets('a new screen builds again only the entries it changed', (
    tester,
  ) async {
    Widget built(String name) => tester.widget(
      find.ancestor(of: find.text(name), matching: find.byType(ListTile)),
    );
    WorkdirScreen dir({required String first, required String progress}) =>
        screen(
          pane: WorkdirPaneKind.dir,
          entries: [
            for (final (name, path) in [('a.rs', first), ('b.rs', 'src/b.rs')])
              WorkdirEntryRow(
                name: name,
                detail: '812 B',
                opens: WorkdirPaneKind.file,
                path: path,
              ),
          ],
          downloads: [
            WorkdirDownloadRow(
              path: 'page.html',
              name: 'page.html',
              label: progress,
              failed: false,
              canCancel: true,
            ),
          ],
        );
    final sent = await pump(tester, dir(first: 'src/a.rs', progress: '1%'));
    final (a, b) = (built('a.rs'), built('b.rs'));

    // A download's count leaves every entry.
    shown.add(
      WorkdirShownWorkdir(
        workdir: dir(first: 'src/a.rs', progress: '2%'),
      ),
    );
    await tester.pump();
    expect(find.text('2%'), findsOneWidget);
    expect(built('a.rs'), same(a));
    expect(built('b.rs'), same(b));

    // The same name in another directory: its tap goes there.
    shown.add(
      WorkdirShownWorkdir(
        workdir: dir(first: 'lib/a.rs', progress: '2%'),
      ),
    );
    await tester.pump();
    expect(built('a.rs'), isNot(same(a)));
    expect(built('b.rs'), same(b));
    await tester.tap(find.byKey(const ValueKey('workdir-download-lib/a.rs')));
    expect(sent, [const WorkdirIntentDownload(path: 'lib/a.rs')]);
  });

  testWidgets("a file's lines are built again only for another text", (
    tester,
  ) async {
    Widget built(String text) => tester.widget(find.text(text));
    WorkdirScreen file(String blobId, {String label = 'here'}) => screen(
      pane: WorkdirPaneKind.file,
      path: 'src/a.rs',
      content: WorkdirContent(
        blob: BlobFacts(
          blobId: blobId,
          state: BlobStateKind.available,
          label: label,
          canDownload: false,
        ),
        textBlob: blobId,
      ),
    );
    const kept = WorkdirLine(kind: WorkdirLineKind.plain, text: 'fn main() {');
    WorkdirTextShown text(String blobId, String second) => textOf(blobId, [
      kept,
      WorkdirLine(kind: WorkdirLineKind.plain, text: second),
    ]);
    await pump(tester, file('t1'), text: text('t1', 'old();'));
    final (first, second) = (built('fn main() {'), built('old();'));

    shown.add(WorkdirShownWorkdir(workdir: file('t1', label: 'moved')));
    await tester.pump();
    expect(find.text('moved'), findsOneWidget);
    expect(built('fn main() {'), same(first));
    expect(built('old();'), same(second));

    texts.add(text('t2', 'new();'));
    shown.add(WorkdirShownWorkdir(workdir: file('t2')));
    await tester.pump();
    expect(built('fn main() {'), same(first));
    expect(find.text('new();'), findsOneWidget);
    expect(find.text('old();'), findsNothing);
  });

  testWidgets('a kept line takes a new theme', (tester) async {
    Color? colorOf(String text) =>
        tester.widget<Text>(find.text(text)).style?.color;
    Future<void> placeIn(Brightness brightness) => tester.pumpWidget(
      MaterialApp(
        theme: ThemeData(brightness: brightness),
        themeAnimationDuration: Duration.zero,
        home: WorkdirPage(
          channel: WorkdirChannel(
            shown: shown.stream,
            send: (_) {},
            epoch: epoch,
          ),
          text: texts.stream,
          link: silentLink(),
          sessionId: 's-1',
          onBack: () {},
          onBackInside: (_, {required active}) {},
          files: files,
        ),
      ),
    );
    await placeIn(Brightness.light);
    texts.add(
      textOf('t1', const [
        WorkdirLine(kind: WorkdirLineKind.plain, text: 'fn main() {}'),
      ]),
    );
    shown.add(
      WorkdirShownWorkdir(
        workdir: screen(
          pane: WorkdirPaneKind.file,
          content: const WorkdirContent(
            blob: BlobFacts(
              blobId: 't1',
              state: BlobStateKind.available,
              label: 'here',
              canDownload: false,
            ),
            textBlob: 't1',
          ),
        ),
      ),
    );
    await tester.pump();
    final light = colorOf('fn main() {}');
    await placeIn(Brightness.dark);
    await tester.pumpAndSettle();
    expect(colorOf('fn main() {}'), isNot(light));
  });
}
