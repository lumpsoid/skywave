import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const _question =
    "Keep 50 of 120 lines? Every device keeps only these. This can't be undone.";

const _first50 = LineSpanView(first: 0, count: 50);

/// An output of 120 lines, keeping [keep]; Crop is offered once something is
/// kept.
CropScreen _ready({
  String blobId = 'b1',
  List<LineSpanView> keep = const [],
  CropWindow? window,
}) => CropScreen(
  blobId: blobId,
  title: 'make test',
  content: CropContentReady(
    lines: 120,
    keep: keep,
    presets: const [
      CropPresetView(label: 'First 50', keep: [_first50]),
      CropPresetView(
        label: 'Last 50',
        keep: [LineSpanView(first: 70, count: 50)],
      ),
    ],
    keepsLabel: 'keeps ${keep.isEmpty ? 0 : 50} of 120 lines',
    confirmation: keep.isEmpty ? null : _question,
    window: window,
  ),
);

const _window = CropWindow(
  from: 0,
  lines: [
    CropLine(text: 'line 1', kept: true),
    CropLine(text: 'line 2', kept: false),
    CropLine(text: 'line 3', kept: false),
  ],
);

const _showFirst = CropIntentShowLines(from: 0, count: CropPage.window);

void main() {
  late StreamController<CropShown> shown;
  late ValueNotifier<int> epoch;
  late List<CropIntent> sent;
  late int queued;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    queued = 0;
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  /// The page on `b1`, before Rust answered.
  Future<void> place(WidgetTester tester) => tester.pumpWidget(
    MaterialApp(
      home: CropPage(
        channel: CropChannel(shown: shown.stream, send: sent.add, epoch: epoch),
        link: silentLink(),
        blobId: 'b1',
        title: 'make test',
        onBack: () {},
        onSent: () => queued++,
      ),
    ),
  );

  Future<void> show(WidgetTester tester, CropScreen screen) async {
    shown.add(CropShownCrop(crop: screen));
    await tester.pump();
  }

  /// The page with [screen] on it; drops what it sent so far.
  Future<void> pump(WidgetTester tester, CropScreen screen) async {
    await place(tester);
    await show(tester, screen);
    sent.clear();
  }

  testWidgets('opens on its output, and closes the same visit', (tester) async {
    await place(tester);
    expect(find.text('make test'), findsOneWidget, reason: 'before the answer');
    final open = sent.single as CropIntentOpen;
    expect((open.epoch, open.blobId, open.title), (3, 'b1', 'make test'));

    sent.clear();
    await tester.pumpWidget(const SizedBox());
    expect(sent, [CropIntentClose(visit: open.visit)]);
  });

  testWidgets('a preset, then the confirmed crop sends its spans; cancel '
      'sends nothing', (tester) async {
    await pump(tester, _ready(window: _window));
    expect(find.text('keeps 0 of 120 lines'), findsOneWidget);

    // Nothing kept: Crop does nothing.
    await tester.tap(find.byKey(const Key('crop-send')));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(sent, isEmpty);

    await tester.tap(find.byKey(const Key('crop-preset-0')));
    expect(sent, [
      const CropIntentSetKeep(keep: [_first50]),
    ]);
    sent.clear();

    // Rust's view of it: the selection kept, Crop offered.
    await show(tester, _ready(keep: const [_first50], window: _window));
    expect(find.text('keeps 50 of 120 lines'), findsOneWidget);

    await tester.tap(find.byKey(const Key('crop-send')));
    await tester.pumpAndSettle();
    expect(find.text(_question), findsOneWidget);
    expect(sent, isEmpty, reason: 'nothing before the answer');
    await tester.tap(find.byKey(const Key('confirm-cancel')));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(sent, isEmpty, reason: 'cancel sends none');

    await tester.tap(find.byKey(const Key('crop-send')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('confirm-ok')));
    await tester.pumpAndSettle();
    expect(sent, [
      const CropIntentCrop(keep: [_first50]),
    ]);
  });

  testWidgets('it is done once its own crop is queued', (tester) async {
    await pump(tester, _ready());
    shown.add(const CropShownSent(blobId: 'other'));
    expect(queued, 0);
    shown.add(const CropShownSent(blobId: 'b1'));
    expect(queued, 1);
  });

  testWidgets('the lines come a window at a time and the gutter toggles '
      'them', (tester) async {
    await place(tester);
    sent.clear();
    await show(tester, _ready());
    expect(sent, [_showFirst]);

    await show(tester, _ready(window: _window));
    expect(find.text('line 1'), findsOneWidget);
    expect(find.text('line 3'), findsOneWidget);
    // A kept line is marked.
    expect(
      tester
          .widget<Icon>(
            find.descendant(
              of: find.byKey(const Key('crop-line-0')),
              matching: find.byType(Icon),
            ),
          )
          .icon,
      Icons.check_box,
    );

    sent.clear();
    await tester.tap(find.byKey(const Key('crop-line-1')));
    await tester.longPress(find.byKey(const Key('crop-line-2')));
    expect(sent, [
      const CropIntentToggle(first: 1, last: 1),
      const CropIntentToggle(first: 1, last: 2),
    ]);
  });

  testWidgets('a new screen builds again only the lines it changed', (
    tester,
  ) async {
    Widget built(int line) => tester.widget(
      find.descendant(
        of: find.byKey(Key('crop-line-$line')),
        matching: find.byType(InkWell),
      ),
    );
    IconData? icon(int line) => tester
        .widget<Icon>(
          find.descendant(
            of: find.byKey(Key('crop-line-$line')),
            matching: find.byType(Icon),
          ),
        )
        .icon;
    await pump(tester, _ready(window: _window));
    final before = [for (var line = 0; line < 3; line++) built(line)];

    await show(
      tester,
      _ready(
        window: CropWindow(
          from: 0,
          lines: [
            _window.lines[0],
            const CropLine(text: 'line 2', kept: true),
            // Equal, but decoded again.
            CropLine(text: 'line ${1 + 2}', kept: false),
          ],
        ),
      ),
    );
    expect(built(0), same(before[0]));
    expect(built(1), isNot(same(before[1])));
    expect(icon(1), Icons.check_box);
    expect(built(2), same(before[2]));

    // The line tapped last is marked: it and the one before it build again.
    await tester.tap(find.byKey(const Key('crop-line-2')));
    await tester.pump();
    final marked = built(2);
    expect(marked, isNot(same(before[2])));
    expect(built(0), same(before[0]));
    await tester.tap(find.byKey(const Key('crop-line-0')));
    await tester.pump();
    expect(built(0), isNot(same(before[0])));
    expect(built(2), isNot(same(marked)));
    expect(sent, [
      const CropIntentToggle(first: 2, last: 2),
      const CropIntentToggle(first: 0, last: 0),
    ]);
  });

  testWidgets('a new hub is asked for the page and its window again', (
    tester,
  ) async {
    await pump(tester, _ready(window: _window));
    epoch.value = 4;
    expect((sent.single as CropIntentOpen).epoch, 4);
    sent.clear();
    await show(tester, _ready());
    expect(sent, [_showFirst]);
  });

  testWidgets('another output\'s screen is not shown', (tester) async {
    await pump(tester, _ready(window: _window));
    await show(
      tester,
      _ready(
        blobId: 'other',
        window: const CropWindow(
          from: 0,
          lines: [CropLine(text: 'not mine', kept: false)],
        ),
      ),
    );
    expect(find.text('not mine'), findsNothing);
    expect(find.text('line 1'), findsOneWidget);
  });

  testWidgets('a failure stays on the page until the next intent', (
    tester,
  ) async {
    await pump(tester, _ready(window: _window));
    shown.add(const CropShownFailed(message: 'not cropped'));
    await tester.pump();
    expect(find.text('not cropped'), findsOneWidget);
    await show(tester, _ready(window: _window));
    expect(find.text('not cropped'), findsOneWidget);
    expect(find.text('line 1'), findsOneWidget);
    await tester.tap(find.byKey(const Key('crop-preset-0')));
    await tester.pump();
    expect(find.text('not cropped'), findsNothing);
  });

  testWidgets('a pending crop shows, and is discarded by its command', (
    tester,
  ) async {
    await pump(
      tester,
      const CropScreen(
        blobId: 'b1',
        title: 'make test',
        pendingNote: 'Crop queued',
        discardId: 'c1',
        content: CropContentUnready(message: 'Counting its lines…'),
      ),
    );
    expect(find.text('Crop queued'), findsOneWidget);
    await tester.tap(find.byKey(const Key('crop-discard')));
    expect(sent, [const CropIntentDiscard(commandId: 'c1')]);
  });

  testWidgets('content not here says so and offers one Download', (
    tester,
  ) async {
    await pump(
      tester,
      const CropScreen(
        blobId: 'b1',
        title: 'make test',
        content: CropContentUnready(
          message:
              "This output isn't on this device. Download 4.0 KiB to choose "
              'lines.',
          download: BlobFacts(
            blobId: 'b1',
            state: BlobStateKind.notDownloaded,
            label: 'not downloaded · 4.0 KiB',
            canDownload: true,
          ),
        ),
      ),
    );
    expect(find.textContaining("isn't on this device"), findsOneWidget);
    expect(find.text('Download'), findsOneWidget);
    await tester.tap(find.byKey(const Key('crop-download')));
    expect(sent, [const CropIntentDownload()]);
    expect(find.byKey(const Key('crop-lines')), findsNothing);
  });
}
