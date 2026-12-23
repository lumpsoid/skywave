import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/image_picking.dart';
import 'package:skywave_gui/session/timeline_holder.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import 'rows.dart';

final _originalPicker = pickAttachments;
final _originalClipboard = readClipboardImage;

TimelineHolder _holding() =>
    TimelineHolder()..apply(TimelineUpdateSnapshot(sessionId: 's1', items: []));

ComposerImage _image(String sha, String name) =>
    ComposerImage(sha256: sha, path: '/no/such/$name', sizeLabel: '1 KB');

ComposerScreenView _draft({
  String text = '',
  int rev = 1,
  ComposerModeView mode = ComposerModeView.agent,
}) => composerWith(text: text, rev: rev, mode: mode);

AttachmentsView _attached({
  List<ComposerImage> images = const [],
  int preparing = 0,
  List<String> refusals = const [],
}) => AttachmentsView(
  images: images,
  files: const [],
  preparing: preparing,
  refusals: refusals,
);

Finder _composer() => find.byType(TextField).last;

IconButton _sendButton(WidgetTester tester) => tester.widget<IconButton>(
  find.ancestor(
    of: find.byIcon(Icons.arrow_upward),
    matching: find.byType(IconButton),
  ),
);

/// Ctrl+V, as a key down and up with Ctrl held around it.
Future<void> _pressCtrlV(WidgetTester tester) async {
  await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
  await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
  await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
}

/// Runs [body] as a Linux desktop. The override is reset inside the test:
/// the binding checks foundation variables before any tearDown runs.
Future<void> _asLinux(Future<void> Function() body) async {
  debugDefaultTargetPlatformOverride = TargetPlatform.linux;
  try {
    await body();
  } finally {
    debugDefaultTargetPlatformOverride = null;
  }
}

void main() {
  tearDown(() {
    pickAttachments = _originalPicker;
    readClipboardImage = _originalClipboard;
    TestWidgetsFlutterBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(SystemChannels.platform, null);
  });

  testWidgets('chips show the draft\'s images and ✕ detaches', (tester) async {
    final session = FakeSession(
      attachments: _attached(
        images: [_image('aaa', 'a.png'), _image('bbb', 'b.jpg')],
      ),
    );
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: _holding(),
      sent: [],
      session: session,
    );
    expect(find.byTooltip('Remove image'), findsNWidgets(2));
    expect(find.byKey(const Key('detach-aaa')), findsOneWidget);

    await tester.tap(find.byKey(const Key('detach-bbb')));
    await tester.pump();
    expect(session.asked, [
      const SessionIntentDetachImage(sessionId: 's1', sha256: 'bbb'),
    ]);
  });

  testWidgets('what could not be attached is said over the field', (
    tester,
  ) async {
    const refusal = '“a.pdf” was not attached: the file could not be read.';
    final session = FakeSession(attachments: _attached(refusals: [refusal]));
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: _holding(),
      sent: [],
      session: session,
    );
    expect(find.text(refusal), findsOneWidget);
    expect(_sendButton(tester).onPressed, isNull);

    // As many as a drop can bring leave the field on screen.
    session.show(
      attachments: _attached(
        refusals: [for (var i = 0; i < 60; i++) 'Refusal $i.'],
      ),
    );
    await tester.pumpAndSettle();
    expect(_composer().hitTestable(), findsOneWidget);

    session.show(attachments: noAttachments);
    await tester.pumpAndSettle();
    expect(find.textContaining('Refusal '), findsNothing);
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
    pickAttachments = (_) async => ['/a.png', '/b.jpg'];
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('attach-file')));
    await tester.pumpAndSettle();
    expect(session.asked, [
      const SessionIntentAttachFiles(
        sessionId: 's1',
        paths: ['/a.png', '/b.jpg'],
      ),
    ]);

    // Control: a cancelled pick attaches nothing.
    session.sent.clear();
    pickAttachments = (_) async => [];
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('attach-file')));
    await tester.pumpAndSettle();
    expect(session.asked, isEmpty);
  });

  testWidgets(
    'an image-only draft is sent when Rust says it can be, and Send is off '
    'while Rust says it waits',
    (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        final image = _image('aaa', 'a.png');
        final session = FakeSession(
          attachments: _attached(images: [image]),
          composer: composerWith(canSend: true),
        );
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

        // Enter sends it too.
        session.sent.clear();
        await tester.tap(_composer());
        await tester.sendKeyEvent(LogicalKeyboardKey.enter);
        expect(session.asked.whereType<SessionIntentSend>(), hasLength(1));

        // One still being prepared: off, the spinner shown, and Rust's note.
        // The spinner never settles, so this pumps once rather than settling.
        session.show(
          attachments: _attached(images: [image], preparing: 1),
          composer: composerWith(
            canSend: false,
            sendNote: 'Waiting for an attachment',
          ),
        );
        await tester.pump();
        expect(_sendButton(tester).onPressed, isNull);
        expect(find.byKey(const ValueKey('image-preparing-0')), findsOneWidget);
        expect(find.text('Waiting for an attachment'), findsOneWidget);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    },
  );

  testWidgets('shell mode shows no attach button', (tester) async {
    await pumpSession(
      tester,
      screen: screenWith(),
      composer: _draft(mode: ComposerModeView.shell),
      timeline: _holding(),
      sent: [],
    );
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('attach-file')), findsNothing);

    // Control: the agent composer has it. Close the menu first.
    await tester.tapAt(Offset.zero);
    await tester.pumpAndSettle();
    await pumpSession(
      tester,
      screen: screenWith(),
      composer: _draft(rev: 2),
      timeline: _holding(),
      sent: [],
    );
    await tester.tap(find.byKey(const Key('composer-menu')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('attach-file')), findsOneWidget);
  });

  testWidgets(
    'Ctrl+V with an image in the clipboard attaches it',
    (tester) => _asLinux(() async {
      readClipboardImage = () async => Uint8List.fromList([1, 2, 3]);
      final session = FakeSession(composer: _draft(text: 'look'));
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: _holding(),
        sent: [],
        session: session,
      );
      await tester.tap(_composer());
      await tester.pump();
      await _pressCtrlV(tester);
      await tester.pumpAndSettle();
      expect(session.asked, [
        const SessionIntentAttachImageBytes(
          sessionId: 's1',
          image: PastedImage(bytes: [1, 2, 3]),
        ),
      ]);
      expect(tester.widget<TextField>(_composer()).controller!.text, 'look');
    }),
  );

  testWidgets(
    'Ctrl+V with text only pastes the text',
    (tester) => _asLinux(() async {
      readClipboardImage = () async => null;
      TestWidgetsFlutterBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(SystemChannels.platform, (call) async {
            if (call.method == 'Clipboard.getData') {
              return <String, Object?>{'text': 'hello'};
            }
            return null;
          });
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: _holding(),
        sent: [],
        session: session,
      );
      await tester.tap(_composer());
      await tester.pump();
      await _pressCtrlV(tester);
      await tester.pumpAndSettle();
      expect(tester.widget<TextField>(_composer()).controller!.text, 'hello');
      expect(session.asked, isEmpty);
    }),
  );

  testWidgets(
    'a dropped file is attached, in drop order',
    (tester) => _asLinux(() async {
      final session = FakeSession();
      await pumpSession(
        tester,
        screen: screenWith(),
        timeline: _holding(),
        sent: [],
        session: session,
      );
      tester.widget<DropTarget>(find.byType(DropTarget)).onDragDone!(
        DropDoneDetails(
          files: [DropItemFile('/a.png'), DropItemFile('/b.txt')],
          localPosition: Offset.zero,
          globalPosition: Offset.zero,
        ),
      );
      await tester.pump();
      expect(session.asked, [
        const SessionIntentAttachFiles(
          sessionId: 's1',
          paths: ['/a.png', '/b.txt'],
        ),
      ]);

      // Control: in shell mode the drop target is off.
      await pumpSession(
        tester,
        screen: screenWith(),
        composer: _draft(mode: ComposerModeView.shell),
        timeline: _holding(),
        sent: [],
      );
      expect(
        tester.widget<DropTarget>(find.byType(DropTarget)).enable,
        isFalse,
      );
    }),
  );

  testWidgets('keyboard image insertion attaches it', (tester) async {
    final session = FakeSession();
    await pumpSession(
      tester,
      screen: screenWith(),
      timeline: _holding(),
      sent: [],
      session: session,
    );
    final insertion = tester
        .widget<TextField>(_composer())
        .contentInsertionConfiguration!;
    expect(insertion.allowedMimeTypes, contains('image/png'));
    insertion.onContentInserted(
      KeyboardInsertedContent(
        mimeType: 'image/png',
        uri: 'content://x',
        data: Uint8List.fromList([9]),
      ),
    );
    await tester.pump();
    expect(session.asked, [
      const SessionIntentAttachImageBytes(
        sessionId: 's1',
        image: PastedImage(bytes: [9]),
      ),
    ]);
  });
}
