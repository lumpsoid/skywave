import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import '../test/page_cost.dart';

/// Runs the pages' measurements on a device, in profile mode:
/// `flutter drive --profile --no-dds -d <device> --driver=test_driver/integration_test.dart --target=integration_test/page_cost_test.dart`.
/// They are measurements that print, not guards: nothing here asserts on times.
///
/// Semantics is off, as in the app with no accessibility service running.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  for (final page in pageCases) {
    testWidgets(
      '${page.name}: reports its decode and draw time',
      semanticsEnabled: false,
      page.measure,
    );
  }
}
