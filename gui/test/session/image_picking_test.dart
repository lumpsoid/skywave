import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:image_picker/image_picker.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/image_picking.dart';

import '../channels.dart';

const _imagePicker = 'plugins.flutter.io/image_picker';
const _fileSelector = 'plugins.flutter.io/file_selector';

void main() {
  /// Asks for attachments on [platform], doing [meanwhile] once the picker is
  /// up. The override is reset inside the test: the binding checks foundation
  /// variables before any tearDown runs.
  Future<List<String>> pick(
    WidgetTester tester,
    TargetPlatform platform, {
    Future<void> Function()? meanwhile,
  }) async {
    debugDefaultTargetPlatformOverride = platform;
    try {
      late BuildContext context;
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Builder(
              builder: (built) {
                context = built;
                return const SizedBox.expand();
              },
            ),
          ),
        ),
      );
      final picked = pickAttachments(context);
      await tester.pumpAndSettle();
      await meanwhile?.call();
      await tester.pumpAndSettle();
      return await picked;
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  }

  /// On a phone, with [source] tapped on the sheet.
  Future<List<String>> pickFrom(WidgetTester tester, String source) => pick(
    tester,
    TargetPlatform.android,
    meanwhile: () => tester.tap(find.text(source)),
  );

  testWidgets('a phone offers the gallery, the camera and a file', (
    tester,
  ) async {
    final picked = await pick(
      tester,
      TargetPlatform.android,
      meanwhile: () async {
        for (final source in ['Gallery', 'Camera', 'File']) {
          expect(find.widgetWithText(ListTile, source), findsOneWidget);
        }
        // Beside the sheet: nothing is picked.
        await tester.tapAt(const Offset(10, 10));
      },
    );
    expect(picked, isEmpty);
  });

  testWidgets('the gallery gives every image picked', (tester) async {
    final asked = answerChannel(_imagePicker, (_) => ['/a.png', '/b.jpg']);
    expect(await pickFrom(tester, 'Gallery'), ['/a.png', '/b.jpg']);
    expect(asked.single.method, 'pickMultiImage');
  });

  testWidgets('the camera gives the one image taken', (tester) async {
    final asked = answerChannel(_imagePicker, (_) => '/shot.jpg');
    expect(await pickFrom(tester, 'Camera'), ['/shot.jpg']);
    expect(asked.single.method, 'pickImage');
    expect(
      asked.single.arguments,
      containsPair('source', ImageSource.camera.index),
    );
  });

  testWidgets('a phone\'s File gives every file picked', (tester) async {
    final asked = answerChannel(_fileSelector, (_) => ['/a.pdf', '/b.txt']);
    expect(await pickFrom(tester, 'File'), ['/a.pdf', '/b.txt']);
    expect(asked.single.arguments, containsPair('multiple', true));
  });

  testWidgets('a pick cancelled in the system\'s own screen gives nothing', (
    tester,
  ) async {
    answerChannel(_imagePicker, (_) => null);
    answerChannel(_fileSelector, (_) => null);
    for (final source in ['Gallery', 'Camera', 'File']) {
      expect(await pickFrom(tester, source), isEmpty, reason: source);
    }
  });

  testWidgets('a desktop asks for files at once', (tester) async {
    final asked = answerChannel(_fileSelector, (_) => ['/a.pdf', '/b.png']);
    expect(await pick(tester, TargetPlatform.linux), ['/a.pdf', '/b.png']);
    expect(asked.single.arguments, containsPair('multiple', true));
    answerChannel(_fileSelector, (_) => null);
    expect(await pick(tester, TargetPlatform.linux), isEmpty);
  });

  testWidgets('the clipboard gives its image, or nothing', (tester) async {
    Uint8List? held = Uint8List.fromList([1, 2, 3]);
    answerChannel('pasteboard', (_) => held);
    expect(await readClipboardImage(), [1, 2, 3]);
    held = null;
    expect(await readClipboardImage(), isNull);
  });
}
