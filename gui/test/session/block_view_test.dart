import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

MarkdownBlock code(String text) => MarkdownBlock(
  kind: MarkdownKindCode(lang: 'rust', text: text),
  depth: 0,
  quote: 0,
);

void main() {
  Future<void> pump(WidgetTester tester, List<MarkdownBlock> blocks) {
    tester.view
      ..physicalSize = const Size(360, 780)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    return tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: MarkdownBody(blocks: blocks, style: const TextStyle()),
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
    final a = await tester.startGesture(c - const Offset(20, 0));
    final b = await tester.startGesture(c + const Offset(20, 0), pointer: 2);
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
}
