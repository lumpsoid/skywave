import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/storage/storage_page.dart';

import '../fakes.dart';

const removeQuestion = StorageQuestionView(
  sessionIds: ['b'],
  text: 'Remove 1 session from this device for good?\nwrite docs · 2.0 KiB',
);
const deleteQuestion = StorageQuestionView(
  sessionIds: ['b', 'c'],
  text: 'Delete 2 sessions on the server and every device?',
);

/// The sessions `a`, `b` and `c`, those in [ticked] ticked; `c` is only on
/// the server.
StorageShownStorage sessions({
  Set<String> ticked = const {},
  StorageSelectionView? selection,
}) {
  StorageRowView row(String id, String label, {bool opens = true}) =>
      StorageRowView(
        label: label,
        detail: '12 events',
        size: '2.0 KiB',
        session: StorageSessionView(
          sessionId: id,
          opens: opens,
          ticked: ticked.contains(id),
        ),
      );
  return StorageShownStorage(
    grouping: StorageGroupingView.sessions,
    rows: [
      row('a', 'fix the build'),
      row('b', 'write docs'),
      row('c', 'on the server only', opens: false),
    ],
    selection: selection,
  );
}

/// The blobs list, with [target]'s row on it.
StorageShownStorage blobs(BlobTargetView target) => StorageShownStorage(
  grouping: StorageGroupingView.blobs,
  rows: [
    StorageRowView(
      label: 'fix the build',
      detail: 'tool output · event 7',
      size: '4.0 KiB',
      target: target,
    ),
  ],
);

/// Both disks, each with its own [reclaim].
StorageShownStorage disks(StorageReclaimView reclaim) => StorageShownStorage(
  grouping: StorageGroupingView.sessions,
  rows: const [],
  server: StorageStoreView(
    kinds: const [
      StorageKindView(label: 'Database', bytes: 3000, size: '2.9 KiB'),
      StorageKindView(label: 'Event blobs', bytes: 1000, size: '1000 B'),
    ],
    totals: const [StorageTotalView(label: 'Free', value: '18.6 GiB')],
    reclaim: reclaim,
  ),
  device: StorageStoreView(
    kinds: const [
      StorageKindView(label: 'Database', bytes: 16384, size: '16.0 KiB'),
    ],
    totals: const [StorageTotalView(label: 'Used', value: '17.0 KiB')],
    reclaim: reclaim,
  ),
);

/// Whether the button keyed [key] can be pressed.
bool enabled(WidgetTester tester, String key) =>
    tester.widget<ButtonStyleButton>(find.byKey(Key(key))).onPressed != null;

void main() {
  late StreamController<StorageShown> shown;
  late ValueNotifier<int> epoch;
  late List<StorageIntent> sent;
  late List<String> opened;
  late List<BlobTargetView> cropped;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    opened = [];
    cropped = [];
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Widget page() => StoragePage(
    link: silentLink(),
    channel: StorageChannel(shown: shown.stream, send: sent.add, epoch: epoch),
    onBack: () => opened.add('back'),
    onOpenSession: opened.add,
    onCrop: cropped.add,
  );

  Future<void> place(WidgetTester tester) {
    // Tall enough that every row is built.
    tester.view
      ..physicalSize = const Size(800, 1600)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    return tester.pumpWidget(MaterialApp(home: page()));
  }

  /// Shows the page with [next] on it, and drops the `Open` it sends.
  Future<void> pump(WidgetTester tester, StorageShown next) async {
    await place(tester);
    sent.clear();
    shown.add(next);
    await tester.pump();
  }

  Future<void> tap(WidgetTester tester, String key) async {
    await tester.tap(find.byKey(Key(key)));
    await tester.pumpAndSettle();
  }

  testWidgets('it opens with the epoch, again when that changes, and closes '
      'its visit', (tester) async {
    await place(tester);
    final open = sent.single as StorageIntentOpen;
    expect(open.epoch, 3);

    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent, [
      open,
      StorageIntentOpen(epoch: 4, visit: open.visit),
      StorageIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('shows its status and rows, and which list they are', (
    tester,
  ) async {
    await pump(tester, sessions().copyWith(statusLabel: () => 'Refreshing…'));
    for (final text in ['Refreshing…', 'fix the build', 'write docs']) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    expect(find.text('12 events'), findsNWidgets(3));
    expect(find.text('2.0 KiB'), findsNWidgets(3));
    final picked = [
      for (final chip in tester.widgetList<ChoiceChip>(find.byType(ChoiceChip)))
        if (chip.selected) (chip.label as Text).data,
    ];
    expect(picked, ['By session']);
    expect(find.text('Server'), findsNothing, reason: 'no report yet');
    expect(find.text('This device'), findsNothing);
  });

  testWidgets('refreshes, picks a list and goes back', (tester) async {
    await pump(tester, sessions());
    await tester.tap(find.byTooltip('Refresh'));
    await tester.tap(find.byKey(const Key('storage-grouping-shellRuns')));
    await tester.tap(find.byType(BackButton));
    expect(sent, const [
      StorageIntentRefresh(),
      StorageIntentPickGrouping(grouping: StorageGroupingView.shellRuns),
    ]);
    expect(opened, ['back']);
  });

  testWidgets('an empty list says so', (tester) async {
    await pump(
      tester,
      const StorageShownStorage(
        grouping: StorageGroupingView.shellRuns,
        rows: [],
        emptyLabel: 'No shell runs.',
      ),
    );
    expect(find.text('No shell runs.'), findsOneWidget);
  });

  testWidgets('a failure shows over the list until the next intent', (
    tester,
  ) async {
    await pump(tester, sessions());
    shown.add(const StorageShownFailed(message: 'Not archived.'));
    await tester.pump();
    expect(find.text('Not archived.'), findsOneWidget);
    expect(find.text('fix the build'), findsOneWidget);

    // Storage sent unasked, as after a sync, leaves it.
    shown.add(disks(const StorageReclaimViewNothing()));
    await tester.pump();
    expect(find.text('Server'), findsOneWidget);
    expect(find.text('Not archived.'), findsOneWidget);

    await tester.tap(find.byTooltip('Refresh'));
    await tester.pump();
    expect(find.text('Not archived.'), findsNothing);
  });

  group('the disks', () {
    testWidgets('each show their bar, totals and reclaim', (tester) async {
      await pump(
        tester,
        disks(const StorageReclaimViewOffered(size: '4.0 KiB')),
      );
      for (final text in [
        'Server',
        'This device',
        '18.6 GiB',
        '17.0 KiB',
        'Database 2.9 KiB',
        'Database 16.0 KiB',
      ]) {
        expect(find.text(text), findsOneWidget, reason: text);
      }
      expect(find.text('Reclaim 4.0 KiB'), findsNWidgets(2));

      await tester.tap(find.byKey(const Key('storage-reclaim-server')));
      await tester.tap(find.byKey(const Key('storage-reclaim-device')));
      expect(sent, const [
        StorageIntentReclaimServer(),
        StorageIntentReclaimDevice(),
      ]);
    });

    testWidgets('show a running reclaim instead of its button', (tester) async {
      await pump(tester, disks(const StorageReclaimViewRunning()));
      for (final disk in ['server', 'device']) {
        expect(find.byKey(Key('storage-reclaiming-$disk')), findsOneWidget);
        expect(find.byKey(Key('storage-reclaim-$disk')), findsNothing);
      }
    });

    testWidgets('offer nothing where there is no free space', (tester) async {
      await pump(tester, disks(const StorageReclaimViewNothing()));
      for (final disk in ['server', 'device']) {
        expect(find.byKey(Key('storage-reclaiming-$disk')), findsNothing);
        expect(find.byKey(Key('storage-reclaim-$disk')), findsNothing);
      }
    });

    testWidgets("say why this device's first read failed", (tester) async {
      await pump(
        tester,
        const StorageShownStorage(
          grouping: StorageGroupingView.sessions,
          rows: [],
          deviceStatusLabel: 'Could not read it.',
        ),
      );
      expect(find.text('This device'), findsOneWidget);
      expect(find.text('Could not read it.'), findsOneWidget);
    });
  });

  group('a blob row', () {
    const question = "Delete this output? This can't be undone.";
    const target = BlobTargetView(
      blobId: 'b1',
      canCrop: true,
      deleteQuestion: question,
      title: 'fix the build · tool output',
    );

    testWidgets('deletes only once the question is confirmed', (tester) async {
      await pump(tester, blobs(target));
      expect(find.byType(Checkbox), findsNothing, reason: 'no session');
      await tap(tester, 'blob-menu-b1');
      await tap(tester, 'blob-delete');
      expect(find.text(question), findsOneWidget);
      await tap(tester, 'confirm-cancel');
      expect(sent, isEmpty, reason: 'cancel sends none');

      await tap(tester, 'blob-menu-b1');
      await tap(tester, 'blob-delete');
      await tap(tester, 'confirm-ok');
      expect(sent, const [StorageIntentDeleteBlob(blobId: 'b1')]);
    });

    testWidgets('crop hands its target on', (tester) async {
      await pump(tester, blobs(target));
      await tap(tester, 'blob-menu-b1');
      await tap(tester, 'blob-crop');
      expect(cropped, [target]);
      expect(sent, isEmpty);
    });

    testWidgets('a pending delete shows instead of the menu, and discards', (
      tester,
    ) async {
      await pump(
        tester,
        blobs(
          const BlobTargetView(
            blobId: 'b1',
            canCrop: false,
            pendingNote: 'Delete queued',
            discardId: 'c1',
            title: 'fix the build · tool output',
          ),
        ),
      );
      expect(find.byKey(const Key('blob-menu-b1')), findsNothing);
      expect(find.text('Delete queued'), findsOneWidget);
      await tap(tester, 'blob-discard-b1');
      expect(sent, const [StorageIntentDiscard(commandId: 'c1')]);
    });
  });

  testWidgets('new storage builds again only the rows it changed', (
    tester,
  ) async {
    Widget built(String label) => tester.widget(
      find.ancestor(of: find.text(label), matching: find.byType(ListTile)),
    );
    StorageShownStorage two({required String blobId}) => StorageShownStorage(
      grouping: StorageGroupingView.blobs,
      rows: [
        for (final (label, id) in [('changes', blobId), ('stays', 'b2')])
          StorageRowView(
            label: label,
            detail: 'tool output · event 7',
            size: '4.0 KiB',
            target: BlobTargetView(blobId: id, title: label, canCrop: true),
          ),
      ],
    );
    await pump(tester, two(blobId: 'b1'));
    final (changes, stays) = (built('changes'), built('stays'));

    shown.add(two(blobId: 'b3'));
    await tester.pump();
    expect(built('changes'), isNot(same(changes)));
    expect(built('stays'), same(stays));

    // The changed row's menu is on its new blob.
    await tap(tester, 'blob-menu-b3');
    await tap(tester, 'blob-crop');
    expect(cropped.single.blobId, 'b3');
  });

  testWidgets('a tap opens a session only where Rust says it opens', (
    tester,
  ) async {
    await pump(tester, sessions());
    await tester.tap(find.text('on the server only'));
    await tester.tap(find.text('fix the build'));
    expect(opened, ['a']);
    expect(sent, isEmpty);
  });

  group('the ticks', () {
    const selection = StorageSelectionView(
      count: 3,
      archive: ['a', 'c'],
      remove: removeQuestion,
      deleteEverywhere: deleteQuestion,
    );
    final ticked = sessions(ticked: {'a', 'b', 'c'}, selection: selection);

    bool? value(WidgetTester tester, String id) =>
        tester.widget<Checkbox>(find.byKey(Key('storage-select-$id'))).value;

    testWidgets('are the ones Rust sent', (tester) async {
      await pump(tester, sessions());
      expect(find.byKey(const Key('storage-bulk-clear')), findsNothing);
      await tap(tester, 'storage-select-a');
      expect(sent, const [StorageIntentTick(sessionId: 'a', ticked: true)]);
      expect(value(tester, 'a'), isFalse, reason: 'Rust has not answered');

      shown.add(
        sessions(
          ticked: {'a'},
          selection: const StorageSelectionView(count: 1, archive: ['a']),
        ),
      );
      await tester.pump();
      expect(value(tester, 'a'), isTrue);
      expect(value(tester, 'b'), isFalse);
      expect(find.text('1 selected'), findsOneWidget);

      sent.clear();
      await tap(tester, 'storage-select-a');
      expect(sent, const [StorageIntentTick(sessionId: 'a', ticked: false)]);
    });

    testWidgets('offer only what Rust allows', (tester) async {
      await pump(
        tester,
        sessions(
          ticked: {'a'},
          selection: const StorageSelectionView(count: 1, archive: ['a']),
        ),
      );
      expect(enabled(tester, 'storage-bulk-archive'), isTrue);
      expect(enabled(tester, 'storage-bulk-remove'), isFalse);
      expect(enabled(tester, 'storage-bulk-delete'), isFalse);

      shown.add(
        sessions(
          ticked: {'b'},
          selection: const StorageSelectionView(
            count: 1,
            archive: [],
            remove: removeQuestion,
            deleteEverywhere: deleteQuestion,
          ),
        ),
      );
      await tester.pump();
      expect(enabled(tester, 'storage-bulk-archive'), isFalse);
      expect(enabled(tester, 'storage-bulk-remove'), isTrue);
      expect(enabled(tester, 'storage-bulk-delete'), isTrue);
    });

    testWidgets('archive and clear at once', (tester) async {
      await pump(tester, ticked);
      await tap(tester, 'storage-bulk-archive');
      await tap(tester, 'storage-bulk-clear');
      expect(sent, const [
        StorageIntentArchive(sessionIds: ['a', 'c']),
        StorageIntentClearTicks(),
      ]);
    });

    for (final (key, question, intent) in const [
      (
        'storage-bulk-remove',
        removeQuestion,
        StorageIntentRemove(sessionIds: ['b']),
      ),
      (
        'storage-bulk-delete',
        deleteQuestion,
        StorageIntentDeleteEverywhere(sessionIds: ['b', 'c']),
      ),
    ]) {
      testWidgets('$key sends its sessions only on a yes', (tester) async {
        await pump(tester, ticked);
        await tap(tester, key);
        expect(find.text(question.text), findsOneWidget);
        await tap(tester, 'confirm-cancel');
        expect(find.text(question.text), findsNothing);
        expect(sent, isEmpty, reason: 'cancel sends none');

        await tap(tester, key);
        await tap(tester, 'confirm-ok');
        expect(sent, [intent]);
      });
    }

    testWidgets('a yes after the page went sends nothing', (tester) async {
      final navigator = GlobalKey<NavigatorState>();
      await tester.pumpWidget(
        MaterialApp(
          navigatorKey: navigator,
          home: const SizedBox(),
          routes: {'/storage': (_) => page()},
        ),
      );
      unawaited(navigator.currentState!.pushNamed('/storage'));
      await tester.pumpAndSettle();
      final route = ModalRoute.of(tester.element(find.byType(StoragePage)))!;
      shown.add(ticked);
      await tester.pump();
      await tap(tester, 'storage-bulk-delete');
      navigator.currentState!.removeRoute(route);
      await tester.pumpAndSettle();
      expect(sent.last, isA<StorageIntentClose>());
      final before = sent.length;
      await tap(tester, 'confirm-ok');
      expect(sent, hasLength(before));
    });
  });
}
