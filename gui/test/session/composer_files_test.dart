import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/image_picking.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import 'rows.dart';

final _originalPicker = pickAttachments;

TimelineHolder _holding() =>
    TimelineHolder()..apply(TimelineUpdateSnapshot(sessionId: 's1', items: []));

ComposerFile _file(String name, String size, {bool replaces = false}) =>
    ComposerFile(name: name, sizeLabel: size, replaces: replaces);

FakeSession _carrying(
  List<ComposerFile> files, {
  SessionViewKind view = SessionViewKind.chat,
}) => FakeSession(
  shown: tabsWith(view: view),
  attachments: _attached(files),
);

AttachmentsView _attached(List<ComposerFile> files) => AttachmentsView(
  images: const [],
  files: files,
  preparing: 0,
  refusals: const [],
);

IconButton _sendButton(WidgetTester tester) => tester.widget<IconButton>(
  find.ancestor(
    of: find.byIcon(Icons.arrow_upward),
    matching: find.byType(IconButton),
  ),
);

void main() {
  tearDown(() {
    pickAttachments = _originalPicker;
  });

  testWidgets('file chips show the draft\'s files and ✕ detaches', (
    tester,
  ) async {
    final session = _carrying([_file('a.pdf', '2 KB'), _file('b.txt', '1 KB')]);
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: _holding(),
      sent: [],
      session: session,
    );
    expect(find.byKey(const Key('file-chip-a.pdf')), findsOneWidget);
    expect(find.text('a.pdf · 2 KB'), findsOneWidget);
    expect(find.text('b.txt · 1 KB'), findsOneWidget);

    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('file-chip-a.pdf')),
        matching: find.byIcon(Icons.close),
      ),
    );
    await tester.pump();
    expect(session.asked, [
      const SessionIntentDetachFile(sessionId: 's1', name: 'a.pdf'),
    ]);
  });

  testWidgets('a file that replaces says so', (tester) async {
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: _holding(),
      sent: [],
      session: _carrying([
        _file('a.pdf', '2 KB', replaces: true),
        _file('b.txt', '1 KB'),
      ]),
    );
    expect(find.text('a.pdf · 2 KB · replaces'), findsOneWidget);
    // Control: a file that replaces nothing does not say so.
    expect(find.text('b.txt · 1 KB'), findsOneWidget);
    expect(find.textContaining('replaces'), findsOneWidget);
  });

  testWidgets('a files-only draft is sent when Rust says it can be', (
    tester,
  ) async {
    final session = _carrying([_file('a.pdf', '2 KB')])
      ..composer = composerWith(canSend: true);
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: _holding(),
      sent: [],
      session: session,
    );
    expect(_sendButton(tester).onPressed, isNotNull);
    await tester.tap(find.byTooltip('Send'));
    expect(session.asked.whereType<SessionIntentSend>(), [
      const SessionIntentSend(sessionId: 's1', rev: 1),
    ]);

    // Control: once Rust says it can't, the button is off.
    session.show(attachments: noAttachments, composer: blankComposer);
    await tester.pumpAndSettle();
    expect(_sendButton(tester).onPressed, isNull);
  });

  testWidgets('the attach button sends one intent with every picked file', (
    tester,
  ) async {
    final session = FakeSession();
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: _holding(),
      sent: [],
      session: session,
    );
    pickAttachments = (_) async => ['/notes.pdf', '/a.png'];
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('attach-file')));
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentAttachFiles(
        sessionId: 's1',
        paths: ['/notes.pdf', '/a.png'],
      ),
    ]);
  });
}
