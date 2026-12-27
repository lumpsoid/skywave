import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/sessions/session_list_cost.dart';

/// Runs the frames after a boot on a device, in profile mode:
/// `flutter drive --profile --no-dds -d <device> --driver=test_driver/integration_test.dart --target=integration_test/boot_cost_test.dart`.
/// A measurement that prints, not a guard: nothing here asserts on times.
/// One sample a run, alone in its file: a boot finds the process cold.
///
/// Semantics is off, as in the app with no accessibility service running.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'the first list after a boot reports its frames',
    semanticsEnabled: false,
    (tester) => measureFirstList(tester, 330),
  );
}
