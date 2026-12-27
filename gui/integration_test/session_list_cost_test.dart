import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/sessions/session_list_cost.dart';

/// Runs the session list's measurements on a device, in profile mode:
/// `flutter drive --profile --no-dds -d <device> --driver=test_driver/integration_test.dart --target=integration_test/session_list_cost_test.dart`.
/// They are measurements that print, not guards: nothing here asserts on times.
///
/// Semantics is off, as in the app with no accessibility service running.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  // The session counts the hub's probe measures its side at.
  group('session list per change on device', () {
    for (final covered in [false, true]) {
      for (final sessions in [50, 330, 1000]) {
        testWidgets(
          'a session list of $sessions sessions '
          '${covered ? 'under a page' : 'on top'} reports its decode and draw time',
          semanticsEnabled: false,
          (tester) =>
              measureListDecodeAndDraw(tester, sessions, covered: covered),
        );
      }
    }
  });
}
