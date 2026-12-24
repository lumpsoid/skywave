import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/search/search_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const _login = SearchHitRow(
  sessionId: 's1',
  at: 's:4',
  sessionTitle: 'Fix login',
  kindLabel: 'Message',
  timeLabel: '10:02',
  snippet: 'Fixed the login bug',
  matched: [Utf16Range(start: 10, end: 15)],
);

const _docs = SearchHitRow(
  sessionId: 's2',
  sessionTitle: 'Docs',
  kindLabel: 'Session',
  timeLabel: '09:40',
  snippet: '/srv/login',
  matched: [Utf16Range(start: 5, end: 10)],
);

const _scope = SearchScopeView(sessionId: 's1', title: 'Fix login');

SearchShownHits _hits({SearchScopeView? scope, String query = 'login'}) =>
    SearchShownHits(
      scope: scope,
      query: query,
      status: '2 matches',
      foundQuery: 'login',
      hits: const [_login, _docs],
    );

/// The snippet's title, found by its plain text.
Finder _snippet(String text) => find.byWidgetPredicate(
  (widget) => widget is Text && widget.textSpan?.toPlainText() == text,
);

void main() {
  late StreamController<SearchShown> shown;
  late ValueNotifier<int> epoch;
  late List<SearchIntent> sent;
  late List<(SearchHitRow, String)> opened;

  setUp(() {
    shown = StreamController.broadcast(sync: true);
    epoch = ValueNotifier(3);
    sent = [];
    opened = [];
  });
  tearDown(() {
    unawaited(shown.close());
    epoch.dispose();
  });

  Widget page({String? sessionId, bool onTop = true}) => MaterialApp(
    home: SearchPage(
      channel: SearchChannel(shown: shown.stream, send: sent.add, epoch: epoch),
      link: silentLink(),
      sessionId: sessionId,
      onTop: onTop,
      onBack: () {},
      onOpenHit: (hit, query) => opened.add((hit, query)),
    ),
  );

  /// Shows the page with [screen] on it, and drops the `Open` it sends.
  Future<void> pump(WidgetTester tester, SearchShownHits screen) async {
    await tester.pumpWidget(page(sessionId: screen.scope?.sessionId));
    sent.clear();
    shown.add(screen);
    await tester.pump();
  }

  String typed(WidgetTester tester) =>
      tester.widget<TextField>(find.byType(TextField)).controller!.text;

  testWidgets('it opens on its session, after a hub restart on what it '
      'shows, and closes its visit', (tester) async {
    await tester.pumpWidget(page(sessionId: 's1'));
    final open = sent.single as SearchIntentOpen;
    expect(
      open,
      SearchIntentOpen(epoch: 3, visit: open.visit, sessionId: 's1'),
    );
    shown.add(_hits());
    epoch.value = 4;
    await tester.pumpWidget(const SizedBox.shrink());
    expect(sent.skip(1), [
      SearchIntentOpen(epoch: 4, visit: open.visit, query: 'login'),
      SearchIntentClose(visit: open.visit),
    ]);
  });

  testWidgets('a hit shows its snippet, marked, and its session, and opens '
      'with the query it matches', (tester) async {
    await pump(tester, _hits(query: 'logins'));
    expect(find.text('2 matches'), findsOneWidget);
    expect(find.text('Message · Fix login · 10:02'), findsOneWidget);
    expect(find.text('Session · Docs · 09:40'), findsOneWidget);
    final title = tester.widget<Text>(_snippet('Fixed the login bug'));
    final spans = (title.textSpan! as TextSpan).children!.cast<TextSpan>();
    expect(
      [for (final span in spans) span.text],
      ['Fixed the ', 'login', ' bug'],
    );
    expect(spans[1].style?.backgroundColor, isNotNull);

    await tester.tap(_snippet('Fixed the login bug'));
    expect(opened, [(_login, 'login')]);
  });

  testWidgets('it searches once typing pauses, and at once when emptied', (
    tester,
  ) async {
    await pump(tester, _hits());
    await tester.enterText(find.byType(TextField), 'lo');
    await tester.pump(searchAfter ~/ 2);
    await tester.enterText(find.byType(TextField), 'log');
    await tester.pump(searchAfter ~/ 2);
    expect(sent, isEmpty);
    await tester.pump(searchAfter ~/ 2);
    expect(sent, [const SearchIntentSearch(query: 'log')]);
    await tester.enterText(find.byType(TextField), '');
    expect(sent.last, const SearchIntentSearch(query: ''));
  });

  testWidgets("Rust's query fills the field once, never over typed text", (
    tester,
  ) async {
    await pump(tester, _hits());
    expect(typed(tester), 'login');
    shown.add(_hits(query: 'older'));
    await tester.pump();
    expect(typed(tester), 'login');

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(page());
    await tester.enterText(find.byType(TextField), 'mine');
    shown.add(_hits());
    await tester.pump(searchAfter);
    expect(typed(tester), 'mine');
  });

  testWidgets('a scoped page names its session, and its chip drops the '
      'scope', (tester) async {
    await pump(tester, _hits(scope: _scope));
    expect(find.text('In: Fix login'), findsOneWidget);
    expect(find.text('Message · 10:02'), findsOneWidget);
    await tester.tap(find.byTooltip('Search all sessions'));
    expect(sent, [const SearchIntentSearchEverywhere()]);
  });

  testWidgets('it searches again once nothing covers it', (tester) async {
    await pump(tester, _hits());
    await tester.pumpWidget(page(onTop: false));
    expect(sent, isEmpty);
    await tester.pumpWidget(page());
    expect(sent, [const SearchIntentSearch(query: 'login')]);
  });

  testWidgets('a failure shows in place until the next intent', (tester) async {
    await pump(tester, _hits(scope: _scope));
    shown.add(const SearchShownFailed(message: 'It went wrong.'));
    await tester.pump();
    shown.add(_hits(scope: _scope));
    await tester.pump();
    expect(find.text('It went wrong.'), findsOneWidget);
    await tester.tap(find.byTooltip('Search all sessions'));
    await tester.pump();
    expect(find.text('It went wrong.'), findsNothing);
  });
}
