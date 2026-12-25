import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/block_view.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

MarkdownBlock code(String text) => MarkdownBlock(
  kind: MarkdownKindCode(lang: 'rust', text: text),
  depth: 0,
  quote: 0,
);

MarkdownCell cell(String text) => MarkdownCell(
  spans: [
    MarkdownSpan(
      text: text,
      bold: false,
      italic: false,
      code: false,
      strike: false,
    ),
  ],
);

/// A table of [columns] columns and [rows] body rows: head `h1`.., cells
/// `r1 c1`...
MarkdownKindTable wide(int columns, int rows) => MarkdownKindTable(
  align: List.filled(columns, MarkdownAlign.left),
  head: [for (var c = 1; c <= columns; c++) cell('h$c')],
  rows: [
    for (var r = 1; r <= rows; r++)
      MarkdownRow(cells: [for (var c = 1; c <= columns; c++) cell('r$r c$c')]),
  ],
);

/// Pumps [wide] 12 by [rows] in a phone-sized view and opens its table.
Future<void> openWideTable(WidgetTester tester, {int rows = 40}) async {
  tester.view
    ..physicalSize = const Size(360, 780)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(
        body: SingleChildScrollView(
          child: MarkdownBody(
            blocks: [MarkdownBlock(kind: wide(12, rows), depth: 0, quote: 0)],
            style: const TextStyle(),
            links: silentLinks(),
          ),
        ),
      ),
    ),
  );
  await tester.tap(find.byTooltip('Open table'));
  await tester.pumpAndSettle();
}

/// Pinches the open fullscreen view in, as the pinch test does.
Future<void> zoomIn(WidgetTester tester) async {
  final c = tester.getCenter(find.byType(InteractiveViewer));
  final a = await tester.createGesture();
  await a.down(c - const Offset(20, 0));
  final b = await tester.createGesture();
  await b.down(c + const Offset(20, 0));
  await tester.pump();
  await a.moveTo(c - const Offset(120, 0));
  await b.moveTo(c + const Offset(120, 0));
  await tester.pump();
  await a.up();
  await b.up();
  await tester.pumpAndSettle();
}

void main() {
  Future<void> pump(WidgetTester tester, List<MarkdownBlock> blocks) {
    tester.view
      ..physicalSize = const Size(360, 780)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    return tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: MarkdownBody(
            blocks: blocks,
            style: const TextStyle(),
            links: silentLinks(),
          ),
        ),
      ),
    );
  }

  testWidgets('a code block opens fullscreen, fit to the screen width', (
    tester,
  ) async {
    final line = List.filled(60, 'token').join('_');
    await pump(tester, [code(line)]);
    await tester.tap(find.byTooltip('Open code'));
    await tester.pumpAndSettle();

    expect(find.byType(InteractiveViewer), findsOneWidget);
    expect(find.text('rust'), findsWidgets);
    final shown = find.descendant(
      of: find.byType(InteractiveViewer),
      matching: find.text(line),
    );
    expect(tester.getRect(shown).right, lessThanOrEqualTo(360 + 0.5));
    expect(tester.getRect(shown).width, greaterThan(100));

    await tester.tap(find.byType(CloseButton));
    await tester.pumpAndSettle();
    expect(find.byType(InteractiveViewer), findsNothing);
    expect(find.text(line), findsOneWidget);
  });

  testWidgets('a pinch zooms the fullscreen view in', (tester) async {
    final line = List.filled(60, 'token').join('_');
    await pump(tester, [code(line)]);
    await tester.tap(find.byTooltip('Open code'));
    await tester.pumpAndSettle();

    final viewer = tester.widget<InteractiveViewer>(
      find.byType(InteractiveViewer),
    );
    final before = viewer.transformationController!.value.getMaxScaleOnAxis();

    final c = tester.getCenter(find.byType(InteractiveViewer));
    final a = await tester.createGesture();
    await a.down(c - const Offset(20, 0));
    final b = await tester.createGesture();
    await b.down(c + const Offset(20, 0));
    await tester.pump();
    await a.moveTo(c - const Offset(120, 0));
    await b.moveTo(c + const Offset(120, 0));
    await tester.pump();
    await a.up();
    await b.up();
    await tester.pumpAndSettle();

    expect(
      viewer.transformationController!.value.getMaxScaleOnAxis(),
      greaterThan(before),
    );
  });

  testWidgets('a 12-column table opens whole on a phone', (tester) async {
    await openWideTable(tester);
    final viewer = find.byType(InteractiveViewer);

    final last = find.descendant(
      of: viewer,
      matching: find.text('h12', findRichText: true),
    );
    expect(last, findsOneWidget);
    expect(tester.getRect(last).right, lessThanOrEqualTo(360 + 0.5));

    final first = find.descendant(
      of: viewer,
      matching: find.text('h1', findRichText: true),
    );
    expect(tester.getRect(first).left, greaterThanOrEqualTo(-0.5));
  });

  testWidgets('the header stays in view while the rows scroll', (tester) async {
    await openWideTable(tester);
    await zoomIn(tester);
    await tester.dragFrom(
      tester.getCenter(find.byType(InteractiveViewer)),
      const Offset(0, -500),
    );
    await tester.pumpAndSettle();

    final viewer = find.byType(InteractiveViewer);
    final top = tester.getRect(viewer).top;
    final scale = tester
        .widget<InteractiveViewer>(viewer)
        .transformationController!
        .value
        .getMaxScaleOnAxis();

    // The pinned header's text sits in its cell's padding, which the zoom
    // scales too: 4 px at 1x, so 4 * scale below the viewer's top.
    final heads = find.text('h2', findRichText: true);
    var pinned = false;
    for (var i = 0; i < heads.evaluate().length; i++) {
      final y = tester.getRect(heads.at(i)).top;
      if (y >= top - 0.5 && y <= top + 4 * scale + 0.5) pinned = true;
    }
    expect(pinned, isTrue);

    final scrolled = find.descendant(
      of: viewer,
      matching: find.text('r1 c2', findRichText: true),
    );
    expect(scrolled, findsOneWidget);
    expect(tester.getRect(scrolled).top, lessThan(top));
  });

  testWidgets('the first column stays in view while the columns scroll', (
    tester,
  ) async {
    await openWideTable(tester);
    await zoomIn(tester);
    await tester.dragFrom(
      tester.getCenter(find.byType(InteractiveViewer)),
      const Offset(-300, 0),
    );
    await tester.pumpAndSettle();

    final viewer = find.byType(InteractiveViewer);
    final viewerRect = tester.getRect(viewer);
    final left = viewerRect.left;
    final scale = tester
        .widget<InteractiveViewer>(viewer)
        .transformationController!
        .value
        .getMaxScaleOnAxis();

    // A visible row's pinned first cell sits 8 px in from the viewer's left,
    // which the zoom scales.
    int? pinnedRow;
    for (var r = 1; r <= 40; r++) {
      final cell = find.text('r$r c1', findRichText: true);
      for (var i = 0; i < cell.evaluate().length; i++) {
        final rect = tester.getRect(cell.at(i));
        final visible =
            rect.top >= viewerRect.top && rect.bottom <= viewerRect.bottom;
        if (visible &&
            rect.left >= left - 0.5 &&
            rect.left <= left + 8 * scale + 0.5) {
          pinnedRow ??= r;
        }
      }
    }
    expect(pinnedRow, isNotNull);

    // The grid's own copy of that cell has scrolled off to the left.
    final grid = find.descendant(
      of: viewer,
      matching: find.text('r$pinnedRow c1', findRichText: true),
    );
    expect(grid, findsOneWidget);
    expect(tester.getRect(grid).left, lessThan(left));
  });

  testWidgets('the wheel scrolls the table; it does not zoom', (tester) async {
    await openWideTable(tester);
    await zoomIn(tester);
    final viewer = find.byType(InteractiveViewer);
    final controller = tester
        .widget<InteractiveViewer>(viewer)
        .transformationController!;
    final s0 = controller.value.getMaxScaleOnAxis();
    final y0 = controller.value.getTranslation().y;

    final wheel = TestPointer(9, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(wheel.hover(tester.getCenter(viewer)));
    await tester.pump();
    await tester.sendEventToBinding(wheel.scroll(const Offset(0, 200)));
    await tester.pump();

    expect(controller.value.getMaxScaleOnAxis(), closeTo(s0, 1e-9));
    expect(controller.value.getTranslation().y, lessThan(y0));

    // With ctrl held the wheel zooms. The scale is at its 4x maximum, so the
    // zoom goes out (a scroll up would clamp at 4x and change nothing).
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    await tester.sendEventToBinding(wheel.scroll(const Offset(0, 200)));
    await tester.pump();
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();

    expect(controller.value.getMaxScaleOnAxis(), lessThan(s0));
  });

  testWidgets('a table shorter than the screen zooms in a step and back out', (
    tester,
  ) async {
    await openWideTable(tester, rows: 3);
    final viewer = find.byType(InteractiveViewer);
    final controller = tester
        .widget<InteractiveViewer>(viewer)
        .transformationController!;
    final fit = controller.value.getMaxScaleOnAxis();
    expect(fit, lessThan(1));
    // Every axis, z too: InteractiveViewer reads the scale as the largest.
    expect(controller.value.entry(2, 2), closeTo(fit, 1e-9));

    final wheel = TestPointer(9, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(wheel.hover(tester.getCenter(viewer)));
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();

    // One notch in is one step, not a jump to cover the screen's height.
    await tester.sendEventToBinding(wheel.scroll(const Offset(0, -100)));
    await tester.pump();
    final zoomed = controller.value.getMaxScaleOnAxis();
    expect(zoomed, closeTo(fit * math.exp(0.5), 1e-6));

    // And a notch out zooms back.
    await tester.sendEventToBinding(wheel.scroll(const Offset(0, 100)));
    await tester.pump();
    expect(controller.value.getMaxScaleOnAxis(), closeTo(fit, 1e-6));

    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
  });

  testWidgets('Copy table puts it on the clipboard as tab-separated lines', (
    tester,
  ) async {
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
    await openWideTable(tester);
    await tester.tap(find.byTooltip('Copy table'));
    await tester.pumpAndSettle();

    expect(copied, hasLength(1));
    expect(copied.single, startsWith('h1\th2\t'));
    expect(copied.single.split('\n'), hasLength(41));
  });

  test('a table copies as tab-separated lines', () {
    expect(
      tableTsv(
        [cell('a'), cell('b')],
        [
          MarkdownRow(cells: [cell('1'), cell('x\ty')]),
          MarkdownRow(cells: [cell('2')]),
        ],
      ),
      'a\tb\n1\tx y\n2\t',
    );
  });
}
