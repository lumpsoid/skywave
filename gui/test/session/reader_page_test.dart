import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/reader_page.dart';
import 'package:skywave_gui/session/timeline_rows.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';
import 'rows.dart';

List<TimelineRow> holding(List<TimelineRow> rows) => rows;

MarkdownBlock paragraphBlock(String text) => MarkdownBlock(
  kind: MarkdownKindParagraph(
    spans: [
      MarkdownSpan(
        text: text,
        bold: false,
        italic: false,
        code: false,
        strike: false,
      ),
    ],
  ),
  depth: 0,
  quote: 0,
);

MarkdownBlock headingBlock(int level, String text) => MarkdownBlock(
  kind: MarkdownKindHeading(
    level: level,
    spans: [
      MarkdownSpan(
        text: text,
        bold: false,
        italic: false,
        code: false,
        strike: false,
      ),
    ],
  ),
  depth: 0,
  quote: 0,
);

Finder timelineScrollable() => find
    .descendant(of: find.byType(ListView), matching: find.byType(Scrollable))
    .first;

double timelineOffset(WidgetTester tester) =>
    tester.state<ScrollableState>(timelineScrollable()).position.pixels;

/// Opens the reader on the row keyed `s:1` of the session page [shown]
/// from a button, recording what it sends in [sent]; [links] carries the
/// page's failure.
Future<void> pumpOpenReader(
  WidgetTester tester, {
  required ValueNotifier<SessionShownPage?> shown,
  required TimelineRows timeline,
  required List<SessionIntent> sent,
  LinkFailures? links,
}) async {
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(
        body: Builder(
          builder: (context) => TextButton(
            onPressed: () => showReader(
              context,
              shown: shown,
              timeline: timeline,
              rowKey: 's:1',
              sendSession: sent.add,
              links: links ?? silentLinks(),
            ),
            child: const Text('open'),
          ),
        ),
      ),
    ),
  );
  await tester.tap(find.text('open'));
  await tester.pumpAndSettle();
}

/// A point on a message's author label, which belongs to the row (its tap
/// and menu), not to the text's selection.
Offset authorOf(WidgetTester tester, Finder bubble) =>
    tester.getTopLeft(bubble) + const Offset(16, 12);

/// The labels of the open popup menu's entries.
List<String> menuLabels(WidgetTester tester) => [
  for (final tile in tester.widgetList<ListTile>(
    find.descendant(
      of: find.byWidgetPredicate((w) => w is PopupMenuItem),
      matching: find.byType(ListTile),
    ),
  ))
    (tile.title! as Text).data!,
];

void main() {
  testWidgets(
    'Read in the menu opens the reader; closing it keeps the timeline where it was',
    (tester) async {
      tester.view
        ..physicalSize = const Size(800, 900)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final timeline = holding([
        for (var n = 1; n <= 40; n++)
          if (n == 20)
            anyRow(
              's:20',
              RowKind.agentMessage,
              '# Plan',
              author: 'agent',
              readable: true,
              markdown: [headingBlock(1, 'Plan'), paragraphBlock('the body')],
            )
          else
            anyRow('s:$n', RowKind.agentMessage, 'row $n', author: 'agent'),
      ]);
      await pumpSession(tester, sessionId: 's1', timeline: timeline);

      final corner = find.byKey(const Key('readable-corner'));
      await tester.scrollUntilVisible(
        corner,
        100,
        scrollable: timelineScrollable(),
      );
      await tester.pumpAndSettle();
      final before = timelineOffset(tester);
      expect(before, greaterThan(0));
      expect(find.text('Read'), findsNothing);

      await tester.longPressAt(authorOf(tester, corner));
      await tester.pumpAndSettle();
      expect(menuLabels(tester).first, 'Read');
      await tester.tap(find.text('Read'));
      await tester.pumpAndSettle();
      expect(find.byType(ReaderView), findsOneWidget);
      expect(
        find.descendant(
          of: find.byType(ReaderView),
          matching: find.text('the body', findRichText: true),
        ),
        findsOneWidget,
      );

      await tester.tap(
        find.descendant(
          of: find.byType(ReaderView),
          matching: find.byType(CloseButton),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(ReaderView), findsNothing);
      expect(timelineOffset(tester), before);
      expect(corner, findsOneWidget);
    },
  );

  testWidgets('a right click on a readable message offers Read too', (
    tester,
  ) async {
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.agentMessage,
        '# Plan',
        author: 'agent',
        readable: true,
        markdown: [headingBlock(1, 'Plan'), paragraphBlock('the body')],
      ),
    ]);
    await pumpSession(tester, sessionId: 's1', timeline: timeline);

    await tester.tapAt(
      authorOf(tester, find.byKey(const Key('readable-corner'))),
      buttons: kSecondaryButton,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Read'));
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: find.byType(ReaderView),
        matching: find.text('the body', findRichText: true),
      ),
      findsOneWidget,
    );
  });

  testWidgets('a short message has no folded corner and no Read', (
    tester,
  ) async {
    final timeline = holding([
      anyRow('s:1', RowKind.agentMessage, 'short', author: 'agent'),
    ]);
    await pumpSession(tester, sessionId: 's1', timeline: timeline);
    expect(find.byKey(const Key('readable-corner')), findsNothing);

    await tester.tapAt(
      tester.getTopLeft(find.text('agent')) + const Offset(4, 4),
      buttons: kSecondaryButton,
    );
    await tester.pumpAndSettle();
    expect(menuLabels(tester), contains('Copy'));
    expect(menuLabels(tester), isNot(contains('Read')));
  });

  testWidgets('the outline jumps to a heading; copy goes through the hub', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(800, 900)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.agentMessage,
        'long',
        author: 'agent',
        readable: true,
        markdown: [
          headingBlock(1, 'Alpha'),
          for (var i = 1; i <= 60; i++) paragraphBlock('line $i'),
          headingBlock(1, 'Omega'),
          paragraphBlock('the end'),
        ],
      ),
    ]);
    final sent = <SessionIntent>[];
    await pumpOpenReader(
      tester,
      shown: ValueNotifier(FakeSession(rows: timeline).page()),
      timeline: FakeSession(rows: timeline).rowsHeld(),
      sent: sent,
    );

    await tester.tap(find.byTooltip('Outline'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Omega').last);
    await tester.pumpAndSettle();
    expect(
      tester.getRect(find.text('Omega', findRichText: true).first).top,
      inInclusiveRange(0, 900),
    );

    await tester.tap(find.byTooltip('Copy message'));
    await tester.pumpAndSettle();
    expect(
      sent.last,
      const SessionIntentCopy(sessionId: 's1', key: 's:1', what: CopyWhat.main),
    );
  });

  testWidgets('the page\'s failure shows over the message it covers', (
    tester,
  ) async {
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.agentMessage,
        'hello',
        author: 'agent',
        readable: true,
        markdown: [paragraphBlock('hello')],
      ),
    ]);
    final failure = ValueNotifier<String?>(null);
    await pumpOpenReader(
      tester,
      shown: ValueNotifier(FakeSession(rows: timeline).page()),
      timeline: FakeSession(rows: timeline).rowsHeld(),
      sent: <SessionIntent>[],
      links: LinkFailures(report: (_) {}, failure: failure),
    );
    const message = 'The link did not open on this device: denied.';
    expect(find.text(message), findsNothing);
    failure.value = message;
    await tester.pump();
    expect(find.text(message), findsOneWidget);
    failure.value = null;
    await tester.pump();
    expect(find.text(message), findsNothing);
  });

  testWidgets('a long message shows its start until the hub sends it whole', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(800, 900)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final timeline = holding([
      anyRow(
        's:1',
        RowKind.agentMessage,
        'the start',
        author: 'agent',
        readable: true,
        expandable: true,
        markdown: [paragraphBlock('the start')],
      ),
    ]);
    final session = FakeSession(rows: timeline);
    final shown = ValueNotifier<SessionShownPage?>(session.page());
    final sent = <SessionIntent>[];
    await pumpOpenReader(
      tester,
      shown: shown,
      timeline: session.rowsHeld(),
      sent: sent,
    );

    expect(find.text('the start', findRichText: true), findsOneWidget);
    expect(find.byKey(const Key('reader-read-all')), findsOneWidget);
    await tester.tap(find.byKey(const Key('reader-read-all')));
    await tester.pumpAndSettle();
    expect(
      sent.last,
      const SessionIntentExpandItem(sessionId: 's1', key: 's:1'),
    );

    session.rows = [
      anyRow(
        's:1',
        RowKind.agentMessage,
        'the whole',
        author: 'agent',
        readable: true,
        expandable: true,
        expanded: true,
        readerSection: 0,
        sections: [
          SectionView(
            format: SectionFormat.text,
            numbered: false,
            firstLine: 1,
            input: false,
            lines: const [],
            markdown: [paragraphBlock('the whole')],
            cutShort: false,
          ),
        ],
      ),
    ];
    // Rust sends the row's change, then the page.
    session.show();
    shown.value = session.page();
    await tester.pumpAndSettle();

    final reader = find.byType(ReaderView);
    expect(
      find.descendant(
        of: reader,
        matching: find.text('the whole', findRichText: true),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: reader,
        matching: find.text('the start', findRichText: true),
      ),
      findsNothing,
    );
    expect(find.byKey(const Key('reader-read-all')), findsNothing);
  });
}
