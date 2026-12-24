import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

const target = BlobTargetView(
  blobId: 'b1',
  canCrop: true,
  deleteQuestion: 'Delete this output?',
  title: 'make test',
);

/// The menu as the timeline, the shell and the storage page show it. What
/// each does with the callbacks is in its own test.
void main() {
  late List<Object> done;

  setUp(() => done = []);

  Future<void> pump(WidgetTester tester, BlobTargetView target) =>
      tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: BlobMenu(
              target: target,
              onCrop: done.add,
              onDelete: (blobId) => done.add('delete $blobId'),
              onDiscard: (commandId) => done.add('discard $commandId'),
            ),
          ),
        ),
      );

  Future<void> tap(WidgetTester tester, String key) async {
    await tester.tap(find.byKey(Key(key)));
    await tester.pumpAndSettle();
  }

  testWidgets('crop hands its target on', (tester) async {
    await pump(tester, target);
    await tap(tester, 'blob-menu-b1');
    await tap(tester, 'blob-crop');
    expect(done, [target]);
  });

  testWidgets('delete is sent once its question is confirmed', (tester) async {
    await pump(tester, target);
    await tap(tester, 'blob-menu-b1');
    await tap(tester, 'blob-delete');
    expect(find.text('Delete this output?'), findsOneWidget);
    expect(done, isEmpty);
    await tap(tester, 'confirm-ok');
    expect(done, ['delete b1']);
  });

  testWidgets('a pending delete is discarded by its command', (tester) async {
    await pump(
      tester,
      const BlobTargetView(
        blobId: 'b1',
        canCrop: false,
        pendingNote: 'Delete queued',
        discardId: 'c1',
        title: 'make test',
      ),
    );
    await tap(tester, 'blob-discard-b1');
    expect(done, ['discard c1']);
  });
}
