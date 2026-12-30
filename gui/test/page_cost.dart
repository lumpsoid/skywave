import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/search/search_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/storage/storage_page.dart';
import 'package:skywave_gui/usage/usage_page.dart';
import 'package:skywave_gui/workdir/workdir_files.dart';
import 'package:skywave_gui/workdir/workdir_page.dart';
import 'package:skywave_gui/worktrees/worktrees_page.dart';

import 'fakes.dart';

/// One page at one size: the screens Rust sends it, and what shows them.
class PageCase<S, I> {
  const PageCase(
    this.name, {
    required this.page,
    required this.screen,
    required this.encode,
    required this.decode,
    this.ahead,
  });

  final String name;

  final Widget Function(PageChannel<S, I> channel) page;

  /// Screen [n]: the next one differs from it as one small change would have
  /// it, and the same [n] makes an equal screen.
  final S Function(int n) screen;

  final Uint8List Function(S shown) encode;
  final S Function(Uint8List bytes) decode;

  /// Encodes what Rust sends the page once, ahead of its first screen, on a
  /// second way out. What it gives decodes that and hands it to the page,
  /// counted in the first screen's decoding.
  final void Function() Function()? ahead;

  /// Measures the page ([_measure]).
  Future<void> measure(WidgetTester tester) => _measure(tester, this);
}

/// The sessions of the maintainer's replica, and about three times as many.
const _sessions = [332, 1000];

/// Every page but the session's and the session list, which have probes of
/// their own (`session/timeline_cost.dart`, `sessions/session_list_cost.dart`),
/// at the most Rust sends it: the caps are Rust's, the session counts are
/// [_sessions].
final pageCases = <PageCase<dynamic, dynamic>>[
  // `SHOW_LINES` and `SHOW_BYTES` of the page's `text.rs` at once: 20,000
  // lines, 1 MiB. Then a file as long as most.
  _workdir('file of 20,000 lines', _text(20000, _fileLine)),
  _workdir('file of 1,000 lines', _text(1000, _fileLine)),
  _workdir('diff of 20,000 lines', _text(20000, _diffLine), diff: true),
  // A minified file: no line is cut.
  _workdir('file, one line of 100 KB', _text(1, _longLine)),
  // `WORKDIR_CHANGES_MAX`, `WORKDIR_LIST_MAX`.
  _workdir('500 changes', null, changes: _changes(500)),
  _workdir('directory of 1,000', null, entries: _entries(1000)),
  for (final sessions in _sessions) _storageSessions(sessions),
  // `STORAGE_TOP_MAX`.
  _storageBlobs(50),
  for (final sessions in _sessions) _usage(sessions),
  // `CropPage.window` lines, as wide as most and at the replica's `TEXT_MAX`.
  _crop(120),
  _crop(1000),
  // `SEARCH_HITS_MAX`.
  _search(200),
  // The hub's `open_page_cost` probe.
  _worktrees(repos: 20, each: 10, sessions: 332),
];

String _id(int n) => '00000000-0000-4000-8000-${'$n'.padLeft(12, '0')}';

const _title = 'Look at the failing sync test and fix the cause, not the test.';

/// A download's label, its count moved by [n].
String _progress(int n) => 'downloading · $n.0 KiB of 4.0 MiB (1%)';

WorkdirLine _fileLine(int i) => WorkdirLine(
  kind: WorkdirLineKind.plain,
  text: '    let value_$i = rows.at($i)?;'.padRight(51),
);

WorkdirLine _longLine(int i) => WorkdirLine(
  kind: WorkdirLineKind.plain,
  text: 'function(a,b){return a.c(b)};' * 3450,
);

/// A hunk every 40 lines, one line in four added and one removed.
WorkdirLine _diffLine(int i) {
  final (kind, text) = switch (i % 40) {
    0 => (WorkdirLineKind.hunk, '@@ -$i,39 +$i,39 @@ fn rows_$i() {'),
    final at => switch (at % 4) {
      1 => (WorkdirLineKind.removed, '-    let value_$i = rows.get($i);'),
      2 => (WorkdirLineKind.added, '+    let value_$i = rows.at($i)?;'),
      _ => (WorkdirLineKind.context, '     check(value_$i, rows.len());'),
    },
  };
  return WorkdirLine(kind: kind, text: text.padRight(51));
}

WorkdirTextShown _text(int lines, WorkdirLine Function(int i) line) =>
    WorkdirTextShown(
      sessionId: _id(0),
      blobId: _id(1),
      lines: [for (var i = 0; i < lines; i++) line(i)],
    );

/// The diff or file whose text is [_text]'s.
final _content = WorkdirContent(
  blob: BlobFacts(
    blobId: _id(1),
    state: BlobStateKind.available,
    label: 'downloaded · 1.0 MiB',
    canDownload: false,
  ),
  localPath: '/data/user/0/skywave/blobs/${_id(1)}',
  textBlob: _id(1),
);

List<WorkdirChangeRow> _changes(int files) => [
  for (var i = 0; i < files; i++)
    WorkdirChangeRow(
      change: WorkdirChangeKind.modified,
      mark: 'M',
      changeLabel: 'modified',
      pathLabel: 'crates/skywave-pages/src/pages/file_$i.rs',
      path: 'crates/skywave-pages/src/pages/file_$i.rs',
      countsLabel: '+$i −3',
      untracked: false,
    ),
];

List<WorkdirEntryRow> _entries(int files) => [
  for (var i = 0; i < files; i++)
    WorkdirEntryRow(
      name: 'file_$i.rs',
      detail: '$i.0 KiB',
      opens: WorkdirPaneKind.file,
      path: 'crates/skywave-pages/src/pages/file_$i.rs',
    ),
];

/// The workdir page on [text], or on its lists. What changes is the count of a
/// file downloading below the pane, sent once a second with all the rest but
/// the text.
PageCase<WorkdirShown, WorkdirIntent> _workdir(
  String name,
  WorkdirTextShown? text, {
  bool diff = false,
  List<WorkdirChangeRow> changes = const [],
  List<WorkdirEntryRow> entries = const [],
}) {
  final content = text == null ? null : _content;
  final texts = StreamController<WorkdirTextShown>.broadcast(sync: true);
  final pane = switch ((text, diff)) {
    (_?, true) => WorkdirPaneKind.diff,
    (_?, false) => WorkdirPaneKind.file,
    (null, _) when entries.isNotEmpty => WorkdirPaneKind.dir,
    (null, _) => WorkdirPaneKind.changes,
  };
  return PageCase(
    'workdir, $name',
    page: (channel) => WorkdirPage(
      channel: channel,
      text: texts.stream,
      link: silentLink(),
      sessionId: _id(0),
      onBack: () {},
      onBackInside: (_, {required active}) {},
      files: WorkdirFiles(
        open: ({required source, required name}) async {},
        openText: (_) async {},
        save: ({required source, required name}) async => null,
        pick: () async => null,
      ),
    ),
    screen: (n) => WorkdirShownWorkdir(
      workdir: WorkdirScreen(
        sessionId: _id(0),
        title: _title,
        workdir: '/srv/project0',
        pane: pane,
        path: 'crates/skywave-pages/src/pages',
        lastDir: 'crates/skywave-pages/src/pages',
        canGoBack: content != null,
        header: 'main @ 1a2b3c4 · taken 12:00:00',
        fetchFailed: false,
        notes: const [],
        changes: changes,
        commits: const [],
        canGoUp: false,
        entries: entries,
        content: content,
        downloads: [
          WorkdirDownloadRow(
            path: 'site/page.html',
            name: 'page.html',
            label: _progress(n),
            failed: false,
            canCancel: true,
          ),
        ],
        pushes: const [],
      ),
    ),
    encode: (shown) => shown.bincodeSerialize(),
    decode: WorkdirShown.bincodeDeserialize,
    ahead: text == null
        ? null
        : () {
            final bytes = text.bincodeSerialize();
            return () => texts.add(WorkdirTextShown.bincodeDeserialize(bytes));
          },
  );
}

const _store = StorageStoreView(
  kinds: [
    StorageKindView(label: 'Database', bytes: 180000000, size: '171.7 MiB'),
    StorageKindView(label: 'Event blobs', bytes: 600000000, size: '572.2 MiB'),
    StorageKindView(label: 'Workdir blobs', bytes: 5000000, size: '4.8 MiB'),
  ],
  totals: [
    StorageTotalView(label: 'Free', value: '46.6 GiB'),
    StorageTotalView(label: 'Used', value: '748.6 MiB'),
    StorageTotalView(label: 'Log file', value: '976.6 KiB'),
  ],
  reclaim: StorageReclaimViewNothing(),
);

PageCase<StorageShown, StorageIntent> _storage(
  String name,
  StorageGroupingView grouping,
  List<StorageRowView> Function(int n) rows,
) => PageCase(
  'storage, $name',
  page: (channel) => StoragePage(
    link: silentLink(),
    channel: channel,
    onBack: () {},
    onOpenSession: (_) {},
    onCrop: (_) {},
  ),
  screen: (n) => StorageShownStorage(
    server: _store,
    device: _store,
    grouping: grouping,
    rows: rows(n),
  ),
  encode: (shown) => shown.bincodeSerialize(),
  decode: StorageShown.bincodeDeserialize,
);

/// What changes is the first session's size.
PageCase<StorageShown, StorageIntent> _storageSessions(int sessions) =>
    _storage(
      '$sessions sessions',
      StorageGroupingView.sessions,
      (n) => [
        for (var i = 0; i < sessions; i++)
          StorageRowView(
            label: _title,
            detail: '${i == 0 ? n : 400} events · 90 blobs · here 1.2 MiB',
            size: '2.0 MiB',
            session: StorageSessionView(
              sessionId: _id(i),
              opens: true,
              ticked: false,
            ),
          ),
      ],
    );

/// What changes is the first blob's row.
PageCase<StorageShown, StorageIntent> _storageBlobs(int blobs) => _storage(
  '$blobs blobs',
  StorageGroupingView.blobs,
  (n) => [
    for (var i = 0; i < blobs; i++)
      StorageRowView(
        label: _title,
        detail: 'tool output · event ${i == 0 ? n : i}',
        size: '8.6 MiB',
        target: BlobTargetView(
          blobId: _id(i),
          title: _title,
          canCrop: true,
          deleteQuestion:
              "Delete this output (8.6 MiB) everywhere? This can't be "
              'undone.',
        ),
      ),
  ],
);

/// Every turn by session. What changes is a turn's end: the total and the
/// first row.
PageCase<UsageShown, UsageIntent> _usage(int sessions) {
  UsageRowView row(String label, int turns) => UsageRowView(
    label: label,
    archived: false,
    costLabel: r'$1.27 + 2 unpriced',
    tokensLabel: '3.1k in · 812 out',
    turnsLabel: '$turns turns',
  );
  return PageCase(
    'usage, $sessions sessions',
    page: (channel) => UsagePage(
      channel: channel,
      link: silentLink(),
      onBack: () {},
      onLimits: () {},
    ),
    screen: (n) => UsageShownUsage(
      span: UsageSpanView.all,
      grouping: UsageGroupingView.session,
      total: row('Total', 2300 + n),
      rows: [row(_title, n), for (var i = 1; i < sessions; i++) row(_title, 7)],
      note: 'Sessions deleted from this device are not counted.',
    ),
    encode: (shown) => shown.bincodeSerialize(),
    decode: UsageShown.bincodeDeserialize,
  );
}

/// One window of an output of 100,000 lines, each [width] characters. What
/// changes is the third line, kept and dropped by a tap.
PageCase<CropShown, CropIntent> _crop(int width) => PageCase(
  'crop, ${CropPage.window} lines of $width',
  page: (channel) => CropPage(
    channel: channel,
    link: silentLink(),
    blobId: _id(0),
    title: 'cargo test',
    onBack: () {},
    onSent: () {},
  ),
  screen: (n) => CropShownCrop(
    crop: CropScreen(
      blobId: _id(0),
      title: 'cargo test',
      content: CropContentReady(
        lines: 100000,
        keep: [LineSpanView(first: n.isEven ? 2 : 3, count: 40)],
        presets: const [
          CropPresetView(
            label: 'First 50',
            keep: [LineSpanView(first: 0, count: 50)],
          ),
          CropPresetView(
            label: 'Last 200',
            keep: [LineSpanView(first: 99800, count: 200)],
          ),
        ],
        keepsLabel: 'keeps ${n.isEven ? 40 : 39} of 100,000 lines',
        confirmation: "Keep these lines? This can't be undone.",
        window: CropWindow(
          from: 0,
          lines: [
            for (var i = 0; i < CropPage.window; i++)
              CropLine(
                text: 'test pages::file_$i::it_holds ... ok '.padRight(
                  width,
                  'x',
                ),
                kept: i > 2 && i < 42 || i == 2 && n.isEven,
              ),
          ],
        ),
      ),
    ),
  ),
  encode: (shown) => shown.bincodeSerialize(),
  decode: CropShown.bincodeDeserialize,
);

/// Hits in every session, their snippets at `SNIPPET_CHARS` (160), two matches
/// each. What changes is the status, as when a search starts over.
PageCase<SearchShown, SearchIntent> _search(int hits) => PageCase(
  'search, $hits hits',
  page: (channel) => SearchPage(
    channel: channel,
    link: silentLink(),
    sessionId: null,
    onTop: true,
    onBack: () {},
    onOpenHit: (_, _) {},
  ),
  screen: (n) => SearchShownHits(
    query: 'login',
    status: n.isEven ? 'searching…' : 'first $hits matches',
    foundQuery: 'login',
    hits: [
      for (var i = 0; i < hits; i++)
        SearchHitRow(
          sessionId: _id(i),
          at: 's:$i',
          sessionTitle: _title,
          kindLabel: 'Bash output',
          timeLabel: '3 h ago',
          snippet: 'Fixed the login bug: the login page kept '
              .padRight(160, 'the old token ')
              .substring(0, 160),
          matched: const [
            Utf16Range(start: 10, end: 15),
            Utf16Range(start: 25, end: 30),
          ],
        ),
    ],
  ),
  encode: (shown) => shown.bincodeSerialize(),
  decode: SearchShown.bincodeDeserialize,
);

/// [repos] repositories of [each] worktrees, their main ones holding every
/// session. What changes is the first worktree's removal.
PageCase<WorktreesShown, WorktreesIntent> _worktrees({
  required int repos,
  required int each,
  required int sessions,
}) => PageCase(
  'worktrees, ${repos * each} with $sessions sessions',
  page: (channel) => WorktreesPage(
    link: silentLink(),
    channel: channel,
    onBack: () {},
    onOpenSession: (_) {},
  ),
  screen: (n) => WorktreesShownList(
    repos: [
      for (var repo = 0; repo < repos; repo++)
        WorktreeRepoView(
          repo: '/srv/project$repo',
          worktrees: [
            for (var i = 0; i < each; i++)
              WorktreeView(
                path: i == 0
                    ? '/srv/project$repo'
                    : '/srv/project$repo.worktrees/feat-$i',
                branch: i == 0 ? 'main' : 'feat-$i',
                tags: i == 0
                    ? const [WorktreeTagView.main]
                    : const [
                        WorktreeTagView.uncommittedChanges,
                        WorktreeTagView.notMerged,
                      ],
                sessions: [
                  if (i == 0)
                    for (var s = repo; s < sessions; s += repos)
                      WorktreeSessionView(sessionId: _id(s), title: _title),
                ],
                archived: const [],
                removalLabel: repo == 0 && i == 0 ? 'try $n' : null,
              ),
          ],
        ),
    ],
  ),
  encode: (shown) => shown.bincodeSerialize(),
  decode: WorktreesShown.bincodeDeserialize,
);

/// What a step sends the page.
enum _Sends {
  /// Its first screen, to a page just built.
  first,

  /// The next screen, one small change on.
  changed,

  /// The same screen again.
  equal,
}

/// One step's times, in µs: decoding the bytes, `==` with the screen shown
/// (timed beside the page, which does not compare), the page's listener up to
/// its `setState`, the frame's build and layout phases (a row built lazily is
/// built inside layout, so counted in both), and the frame's whole UI-thread
/// work.
typedef _Step = ({
  int decode,
  int equal,
  int take,
  int build,
  int layout,
  int frame,
});

/// Sends [page] 20 screens of each of [_Sends], one a frame, and prints each
/// step's times. Decoding, taking and drawing all run on the UI isolate, as
/// rinf's handler does in the app. Asserts nothing about the times: they
/// depend on the machine.
Future<void> _measure<S, I>(WidgetTester tester, PageCase<S, I> page) async {
  tester.view
    ..physicalSize = const Size(400, 800)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final shown = StreamController<S>.broadcast(sync: true);
  final epoch = ValueNotifier(0);
  addTearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });
  final channel = PageChannel<S, I>(
    shown: shown.stream,
    send: (_) {},
    epoch: epoch,
  );
  FlutterTimeline.debugCollectionEnabled = true;
  addTearDown(() => FlutterTimeline.debugCollectionEnabled = false);

  var n = 0;
  late S last;

  Future<_Step> step(_Sends sends) async {
    if (sends == _Sends.first) {
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpWidget(MaterialApp(home: page.page(channel)));
      await tester.pump(const Duration(milliseconds: 50));
    }
    if (sends == _Sends.changed) n++;
    final bytes = page.encode(page.screen(n));
    final ahead = sends == _Sends.first ? page.ahead?.call() : null;
    final decodeWatch = Stopwatch()..start();
    ahead?.call();
    final screen = page.decode(bytes);
    decodeWatch.stop();
    final equalWatch = Stopwatch();
    if (sends != _Sends.first) {
      equalWatch.start();
      final same = screen == last;
      equalWatch.stop();
      expect(same, sends == _Sends.equal);
    }
    last = screen;
    FlutterTimeline.debugReset();
    final takeWatch = Stopwatch()..start();
    shown.add(screen);
    takeWatch.stop();
    // From the frame's first callback to its last, both on the UI thread, so
    // waiting for the vsync is left out.
    final frameWatch = Stopwatch();
    SchedulerBinding.instance
      ..scheduleFrameCallback((_) => frameWatch.start())
      ..addPostFrameCallback((_) => frameWatch.stop());
    await tester.pump();
    final timings = FlutterTimeline.debugCollect();
    int phase(String name) => timings.getAggregated(name).duration.round();
    return (
      decode: decodeWatch.elapsedMicroseconds,
      equal: equalWatch.elapsedMicroseconds,
      take: takeWatch.elapsedMicroseconds,
      build: phase('BUILD'),
      layout: phase('LAYOUT (root)'),
      frame: frameWatch.elapsedMicroseconds,
    );
  }

  for (final sends in _Sends.values) {
    final steps = <_Step>[];
    for (var i = 0; i < 20; i++) {
      steps.add(await step(sends));
    }
    // The first 2 are warm-up, dropped before the summary.
    String summary(int Function(_Step) of) {
      final timed = steps.sublist(2).map(of).toList()..sort();
      final p50 = timed[(timed.length * 0.5).ceil() - 1];
      final p90 = timed[(timed.length * 0.9).ceil() - 1];
      return '$p50/$p90/${timed.last}';
    }

    debugPrint(
      'page cost: ${page.name}; ${sends.name}; '
      '${page.encode(last).length} B; µs p50/p90/max: '
      'decode ${summary((s) => s.decode)}; == ${summary((s) => s.equal)}; '
      'take ${summary((s) => s.take)}; build ${summary((s) => s.build)}; '
      'layout ${summary((s) => s.layout)}; frame ${summary((s) => s.frame)}',
    );
  }
}
