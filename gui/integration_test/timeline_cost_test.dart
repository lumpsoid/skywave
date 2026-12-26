import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/session/timeline_cost.dart';

/// Runs the timeline measurements on a device, in profile mode:
/// `flutter drive --profile --no-dds -d <device> --driver=test_driver/integration_test.dart --target=integration_test/timeline_cost_test.dart`.
/// They are measurements that print, not guards: nothing here asserts on times.
///
/// Semantics is off, as in the app with no accessibility service running:
/// `testWidgets` turns it on by default, which adds about 6 ms of its own to
/// every frame on the OnePlus 6.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  group('estimate cost on device', () {
    for (final rows in [500, 5000, 20000]) {
      testWidgets(
        'scrolling $rows rows reports per-frame layout time',
        semanticsEnabled: false,
        (tester) => measureScroll(tester, rows),
      );
    }
    // 400 px a frame is 24,000 px/s at 60 Hz, past a hard fling: slower
    // steps build fewer new rows a frame.
    for (final step in [100.0, 200.0]) {
      testWidgets(
        'scrolling 5000 rows ${step.round()} px a frame reports its time',
        semanticsEnabled: false,
        (tester) => measureScroll(tester, 5000, step: step),
      );
    }
  });

  // The session lengths the hub's probe measures its side at.
  group('session page per event on device', () {
    for (final events in [500, 2000, 10000]) {
      testWidgets(
        'a session page of $events events reports its decode and draw time',
        semanticsEnabled: false,
        (tester) => measureDecodeAndDraw(tester, events),
      );
    }
  });
}
