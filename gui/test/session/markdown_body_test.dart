import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

import 'rows.dart';

MarkdownSpan span(
  String text, {
  bool bold = false,
  bool code = false,
  String? link,
}) => MarkdownSpan(
  text: text,
  bold: bold,
  italic: false,
  code: code,
  strike: false,
  link: link,
);

MarkdownBlock block(MarkdownKind kind, {int depth = 0, String? marker}) =>
    MarkdownBlock(kind: kind, depth: depth, quote: 0, marker: marker);

MarkdownBlock paragraph(
  List<MarkdownSpan> spans, {
  int depth = 0,
  String? marker,
}) => block(
  MarkdownKindParagraph(spans: spans),
  depth: depth,
  marker: marker,
);

/// A table of [columns] columns: head cells `h1`.., and [rows] rows whose
/// cells are [cell], or `v<row>.<column>` when [cell] is empty.
MarkdownKindTable table(int columns, {int rows = 3, String cell = ''}) =>
    MarkdownKindTable(
      align: List.filled(columns, MarkdownAlign.left),
      head: [
        for (var c = 1; c <= columns; c++) MarkdownCell(spans: [span('h$c')]),
      ],
      rows: [
        for (var r = 1; r <= rows; r++)
          MarkdownRow(
            cells: [
              for (var c = 1; c <= columns; c++)
                MarkdownCell(spans: [span(cell.isEmpty ? 'v$r.$c' : cell)]),
            ],
          ),
      ],
    );

/// Every span of every rich text on screen, with its style.
List<TextSpan> spans(WidgetTester tester) {
  final out = <TextSpan>[];
  for (final text in tester.widgetList<RichText>(find.byType(RichText))) {
    text.text.visitChildren((span) {
      if (span is TextSpan && span.text != null) out.add(span);
      return true;
    });
  }
  return out;
}

void main() {
  Future<void> pump(WidgetTester tester, List<MarkdownBlock> blocks) =>
      tester.pumpWidget(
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

  testWidgets('blocks show styled, list items under their markers', (
    tester,
  ) async {
    await pump(tester, [
      block(MarkdownKindHeading(level: 1, spans: [span('Plan')])),
      paragraph([
        span('run '),
        span('cargo', code: true),
        span(' now', bold: true),
      ]),
      paragraph([span('first')], depth: 1, marker: '1.'),
      paragraph([span('nested')], depth: 2, marker: '•'),
      block(const MarkdownKindRule()),
      block(
        const MarkdownKindTable(
          align: [MarkdownAlign.left, MarkdownAlign.right],
          head: [
            MarkdownCell(
              spans: [
                MarkdownSpan(
                  text: 'a',
                  bold: false,
                  italic: false,
                  code: false,
                  strike: false,
                ),
              ],
            ),
            MarkdownCell(spans: []),
          ],
          rows: [
            MarkdownRow(
              cells: [
                MarkdownCell(
                  spans: [
                    MarkdownSpan(
                      text: '1',
                      bold: false,
                      italic: false,
                      code: false,
                      strike: false,
                    ),
                  ],
                ),
              ],
            ),
          ],
        ),
      ),
    ]);

    final all = spans(tester);
    TextSpan of(String text) => all.firstWhere((s) => s.text == text);
    final heading = tester
        .widgetList<RichText>(find.byType(RichText))
        .firstWhere((t) => t.text.toPlainText() == 'Plan');
    // Text.rich wraps the block's span in one carrying the default style.
    final title = (heading.text as TextSpan).children!.single;
    expect(title.style?.fontWeight, FontWeight.bold);
    // The tint is painted under the paragraph, not by the text, so a
    // selection highlight still shows over it.
    expect(of('cargo').style?.backgroundColor, isNull);
    final tint = Theme.of(tester.element(find.byType(MarkdownBody)))
        .colorScheme
        .surfaceContainerHighest;
    final backdrop = find.byWidgetPredicate(
      (w) => w is CodeBackdrop && w.ranges.isNotEmpty,
    );
    expect(backdrop, findsOneWidget);
    expect(
      tester.renderObject(backdrop),
      paints
        ..rect(color: tint)
        ..paragraph(),
    );
    expect(of(' now').style?.fontWeight, FontWeight.bold);
    expect(find.text('1.'), findsOneWidget);
    expect(find.byType(Divider), findsOneWidget);
    expect(find.byType(Table), findsOneWidget);
    // The nested item sits further right than its parent.
    expect(
      tester.getTopLeft(find.text('•')).dx,
      greaterThan(tester.getTopLeft(find.text('1.')).dx),
    );
  });

  testWidgets('inline code is tinted under its text, in a selection area too', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SelectionArea(
            child: MarkdownBody(
              blocks: [
                paragraph([
                  span('run '),
                  span('bold', bold: true),
                  span(' then '),
                  span('cargo', code: true),
                  span(' and '),
                  span('fmt', code: true),
                ]),
              ],
              style: const TextStyle(),
              links: silentLinks(),
            ),
          ),
        ),
      ),
    );
    final backdrop = find.byType(CodeBackdrop);
    final box = tester.renderObject(backdrop);
    final text = tester.renderObject<RenderParagraph>(
      find.descendant(of: backdrop, matching: find.byType(RichText)),
    );
    // A selection area puts a MouseRegion between the backdrop and the text.
    expect(text.parent, isNot(same(box)));
    List<Rect> boxes(int start, int end) => [
      for (final b in text.getBoxesForSelection(
        TextSelection(baseOffset: start, extentOffset: end),
      ))
        b.toRect(),
    ];
    // "run bold then " is 14 units, so "cargo" is 14-19 and "fmt" 24-27.
    final code = [...boxes(14, 19), ...boxes(24, 27)];
    expect(code, hasLength(2));
    final tint = Theme.of(tester.element(backdrop))
        .colorScheme
        .surfaceContainerHighest;
    final pattern = paints;
    for (final rect in code) {
      pattern.rect(rect: rect, color: tint);
    }
    pattern.paragraph();
    expect(box, pattern);
  });

  testWidgets('a code block copies its text', (tester) async {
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
    await pump(tester, [
      block(const MarkdownKindCode(lang: 'rust', text: 'fn a() {}\nfn b() {}')),
    ]);
    expect(find.text('rust'), findsOneWidget);
    await tester.tap(find.byTooltip('Copy code'));
    await tester.pump();
    expect(copied, ['fn a() {}\nfn b() {}']);
  });

  // [blocks] in a selection area, and the clipboard writes.
  Future<List<String>> pumpSelectable(
    WidgetTester tester,
    List<MarkdownBlock> blocks,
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
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SelectionArea(
            child: MarkdownBody(
              blocks: blocks,
              style: const TextStyle(),
              links: silentLinks(),
            ),
          ),
        ),
      ),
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

  testWidgets('a selection copies as markdown, line breaks and markers kept', (
    tester,
  ) async {
    final copied = await pumpSelectable(tester, [
      block(MarkdownKindHeading(level: 2, spans: [span('Plan')])),
      paragraph([span('run '), span('cargo', code: true)]),
      paragraph([span('one')], depth: 1, marker: '•'),
      paragraph([span('nested')], depth: 2, marker: '2.'),
      paragraph([span('done')], depth: 1, marker: '☑'),
      paragraph([span('todo')], depth: 1, marker: '☐'),
      MarkdownBlock(
        kind: MarkdownKindParagraph(spans: [span('quoted')]),
        depth: 0,
        quote: 1,
      ),
      block(const MarkdownKindCode(lang: 'sh', text: 'ls\npwd')),
      paragraph([span('end')]),
    ]);
    await tester.tap(find.text('Plan'));
    await tester.pump();
    await copyShortcut(tester, all: true);
    expect(copied, [
      '## Plan\n'
          '\n'
          'run cargo\n'
          '\n'
          '- one\n'
          '    2. nested\n'
          '- [x] done\n'
          '- [ ] todo\n'
          '\n'
          '> quoted\n'
          '\n'
          '```sh\n'
          'ls\n'
          'pwd\n'
          '```\n'
          '\n'
          'end',
    ]);
  });

  testWidgets('a few words of a list item copy as just those words', (
    tester,
  ) async {
    final copied = await pumpSelectable(tester, [
      paragraph([span('first item here')], depth: 1, marker: '•'),
      paragraph([span('second')], depth: 1, marker: '•'),
    ]);
    final item = find.text('first item here');
    // A few characters in: a drag from the first one takes the marker too.
    final from = tester.getTopLeft(item) + const Offset(20, 4);
    final gesture = await tester.startGesture(
      from,
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump();
    await gesture.moveTo(from + const Offset(30, 0));
    await tester.pump();
    await gesture.up();
    await tester.pumpAndSettle();
    await copyShortcut(tester);
    expect(copied, hasLength(1));
    expect(copied.single, isNotEmpty);
    expect(copied.single, isNot(contains('-')));
    expect(copied.single, isNot(contains('\n')));
    expect('first item here'.contains(copied.single), isTrue);
  });

  group('a drag selects across blocks', () {
    // `- bullet text⏎  new line⏎    1. line⏎    2. line⏎    3. line`: the
    // soft break is a space, the ordered list nested under the bullet.
    final nested = [
      paragraph([span('bullet text new line')], depth: 1, marker: '•'),
      paragraph([span('first')], depth: 2, marker: '1.'),
      paragraph([span('second')], depth: 2, marker: '2.'),
      paragraph([span('third')], depth: 2, marker: '3.'),
    ];
    const whole =
        '- bullet text new line\n'
        '    1. first\n'
        '    2. second\n'
        '    3. third';

    /// Drags with [kind] from the first character of the bullet to past
    /// the end of the last item; a touch holds first, to start selecting.
    Future<void> dragAcross(WidgetTester tester, PointerDeviceKind kind) async {
      final from =
          tester.getTopLeft(find.text('bullet text new line')) +
          const Offset(1, 4);
      final to = tester.getTopRight(find.text('third')) + const Offset(-1, 4);
      final gesture = await tester.startGesture(from, kind: kind);
      await tester.pump();
      if (kind == PointerDeviceKind.touch) {
        await tester.pump(kLongPressTimeout + const Duration(milliseconds: 50));
      }
      // In steps, through each block, as a hand moves.
      for (var step = 1; step <= 8; step++) {
        await gesture.moveTo(Offset.lerp(from, to, step / 8)!);
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();
    }

    testWidgets('with a mouse, and copies every block in order', (
      tester,
    ) async {
      final copied = await pumpSelectable(tester, nested);
      await dragAcross(tester, PointerDeviceKind.mouse);
      await copyShortcut(tester);
      expect(copied, [whole]);
    });

    testWidgets('with a long press then a drag on touch', (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      try {
        final copied = await pumpSelectable(tester, nested);
        await dragAcross(tester, PointerDeviceKind.touch);
        await copyShortcut(tester);
        // The long press selects the word it lands on first, so the
        // selection starts at the bullet's first word.
        expect(copied, hasLength(1));
        expect(copied.single, endsWith('    3. third'));
        for (final text in ['bullet text new line', '1. first', '2. second']) {
          expect(copied.single, contains(text), reason: text);
        }
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  });

  testWidgets('a link asks before it opens, showing where it goes', (
    tester,
  ) async {
    await pump(tester, [
      paragraph([span('the docs', link: 'https://example.org/docs')]),
    ]);
    final link = spans(tester).firstWhere((s) => s.text == 'the docs');
    expect(link.recognizer, isNotNull);
    // Tapping the span runs its recogniser.
    (link.recognizer! as TapGestureRecognizer).onTap!();
    await tester.pumpAndSettle();
    expect(find.text('Open link?'), findsOneWidget);
    expect(find.text('https://example.org/docs'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.text('Open link?'), findsNothing);
  });

  testWidgets('a link that does not open is told to the page, whose answer '
      'shows in its dialog, which stays', (tester) async {
    const bad = 'https://[not-a-url';
    final reasons = <String?>[];
    final failure = ValueNotifier<String?>('an older failure');
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: MarkdownBody(
            blocks: [
              paragraph([span('broken', link: bad)]),
            ],
            style: const TextStyle(),
            links: LinkFailures(report: reasons.add, failure: failure),
          ),
        ),
      ),
    );
    final link = spans(tester).firstWhere((s) => s.text == 'broken');
    (link.recognizer! as TapGestureRecognizer).onTap!();
    await tester.pumpAndSettle();
    expect(
      find.text('an older failure'),
      findsNothing,
      reason: 'not an answer to this dialog',
    );
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    expect(reasons, hasLength(1));
    expect(reasons.single, isNotNull);

    const message = 'The link did not open on this device: bad. Copy it.';
    failure.value = message;
    await tester.pump();
    expect(find.text('Open link?'), findsOneWidget);
    expect(find.text(message), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
  });

  testWidgets(
    'an agent message shows its markdown, raw while search marks it',
    (tester) async {
      final session = await pumpSession(
        tester,
        sessionId: 's1',
        timeline: [
          anyRow(
            's:1',
            RowKind.agentMessage,
            '**Done** here',
            author: 'agent',
            markdown: [
              paragraph([span('Done', bold: true), span(' here')]),
            ],
          ),
        ],
      );
      expect(spans(tester).any((s) => s.text == 'Done'), isTrue);
      expect(
        spans(tester).any((s) => s.text?.contains('**') ?? false),
        isFalse,
      );

      session.search = const TimelineSearchView(
        query: 'here',
        countLabel: '1 of 1',
        wrapped: false,
        currentKey: 's:1',
        hits: [
          TimelineHit(
            key: 's:1',
            text: [Utf16Range(start: 9, end: 13)],
            title: [],
            detail: [],
            lines: [],
          ),
        ],
      );
      session.show();
      await tester.pumpAndSettle();
      expect(spans(tester).any((s) => s.text == '**Done** '), isTrue);
      expect(
        spans(tester)
            .firstWhere((s) => s.text == 'here')
            .style
            ?.backgroundColor,
        isNotNull,
      );
    },
  );

  Future<void> pumpAt(
    WidgetTester tester,
    double width,
    List<MarkdownBlock> blocks,
  ) => tester.pumpWidget(
    MaterialApp(
      home: Scaffold(
        // Scrolls down, so a tall table does not overflow the test screen.
        body: SingleChildScrollView(
          child: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: width,
              child: MarkdownBody(
                blocks: blocks,
                style: const TextStyle(),
                links: silentLinks(),
              ),
            ),
          ),
        ),
      ),
    ),
  );
  final prose = List.filled(30, 'word').join(' ');
  Finder inBody(Type type) => find.descendant(
    of: find.byType(MarkdownBody),
    matching: find.byType(type),
  );

  testWidgets('a table of long prose fits a phone-width bubble, wrapping', (
    tester,
  ) async {
    for (final columns in [3, 5]) {
      await pumpAt(tester, 300, [block(table(columns, cell: prose))]);
      expect(inBody(Scrollable), findsNothing);
      expect(tester.getSize(find.byType(Table)).width, lessThanOrEqualTo(300));
      // The prose wraps onto many lines.
      expect(tester.getSize(find.byType(Table)).height, greaterThan(200));
    }
  });

  testWidgets('a table of many short columns fits without scrolling', (
    tester,
  ) async {
    await pumpAt(tester, 300, [
      block(
        MarkdownKindTable(
          align: List.filled(7, MarkdownAlign.left),
          head: [
            for (final name in 'abcdefg'.split(''))
              MarkdownCell(spans: [span(name)]),
          ],
          rows: [
            for (var r = 0; r < 3; r++)
              MarkdownRow(
                cells: [
                  for (var c = 0; c < 7; c++) MarkdownCell(spans: [span('x')]),
                ],
              ),
          ],
        ),
      ),
    ]);
    expect(inBody(Scrollable), findsNothing);
    expect(tester.getSize(find.byType(Table)).width, lessThanOrEqualTo(300));
  });

  testWidgets('a short table keeps its own width on a wide bubble', (
    tester,
  ) async {
    await pumpAt(tester, 800, [block(table(2))]);
    expect(tester.getSize(find.byType(Table)).width, lessThan(300));
    expect(inBody(Scrollable), findsNothing);
  });

  testWidgets('long prose fills a desktop-width bubble and no more', (
    tester,
  ) async {
    await pumpAt(tester, 780, [block(table(4, cell: prose))]);
    expect(tester.getSize(find.byType(Table)).width, closeTo(780, 1));
    expect(inBody(Scrollable), findsNothing);
  });

  testWidgets(
    'a table with too many columns scrolls sideways and shows it does',
    (tester) async {
      await pumpAt(tester, 300, [block(table(12, cell: prose))]);
      expect(inBody(Scrollbar), findsOneWidget);
      expect(
        tester.widget<Scrollbar>(inBody(Scrollbar)).thumbVisibility,
        isTrue,
      );
      expect(
        tester
            .state<ScrollableState>(inBody(Scrollable))
            .position
            .maxScrollExtent,
        greaterThan(0),
      );
    },
  );
}
