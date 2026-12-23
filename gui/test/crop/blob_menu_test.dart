import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

const target = BlobTargetView(
  blobId: 'b1',
  canCrop: true,
  deleteQuestion: 'Delete this output?',
  sessionId: 's1',
  holds: BlobUseView.toolOutput,
  title: 'make test',
);

/// The menu as the timeline and the shell show it. What the storage page
/// does with the callbacks is in its own test.
void main() {
  late List<Object> done;

  setUp(() => done = []);

  Future<void> pump(WidgetTester tester, BlobTargetView target) =>
      tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: BlobMenu.sending(
              target: target,
              send: done.add,
              beforeCrop: () => done.add('before crop'),
            ),
          ),
        ),
      );

  Future<void> tap(WidgetTester tester, String key) async {
    await tester.tap(find.byKey(Key(key)));
    await tester.pumpAndSettle();
  }

  testWidgets('crop runs beforeCrop, then opens the crop page', (tester) async {
    await pump(tester, target);
    await tap(tester, 'blob-menu-b1');
    await tap(tester, 'blob-crop');
    expect(done, [
      'before crop',
      const GuiIntentAct(
        action: ActionIntentOpenCrop(
          blobId: 'b1',
          sessionId: 's1',
          holds: BlobUseView.toolOutput,
          title: 'make test',
        ),
      ),
    ]);
  });

  testWidgets('delete is sent once its question is confirmed', (tester) async {
    await pump(tester, target);
    await tap(tester, 'blob-menu-b1');
    await tap(tester, 'blob-delete');
    expect(find.text('Delete this output?'), findsOneWidget);
    expect(done, isEmpty);
    await tap(tester, 'confirm-ok');
    expect(done, [
      const GuiIntentAct(action: ActionIntentDeleteBlob(blobId: 'b1')),
    ]);
  });

  testWidgets('a pending delete is discarded by its command', (tester) async {
    await pump(
      tester,
      const BlobTargetView(
        blobId: 'b1',
        canCrop: false,
        pendingNote: 'Delete queued',
        discardId: 'c1',
        sessionId: 's1',
        holds: BlobUseView.toolOutput,
        title: 'make test',
      ),
    );
    await tap(tester, 'blob-discard-b1');
    expect(done, [
      const GuiIntentAct(action: ActionIntentDiscard(commandId: 'c1')),
    ]);
  });
}
