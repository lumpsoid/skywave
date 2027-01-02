import 'dart:async';
import 'dart:io';
import 'dart:ui' show AppExitResponse;

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:path_provider_platform_interface/path_provider_platform_interface.dart';
import 'package:skywave_gui/boot/startup_page.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/main.dart' as app;
import 'package:skywave_gui/pairing/pairing_page.dart';
import 'package:skywave_gui/screen/screen_navigator.dart';

/// How long the hub gets for an answer, a debug build's first boot included.
const _patience = Duration(seconds: 20);

/// The app's real `main()` on the real hub, over an empty data dir and with
/// no server: that the two are wired together, which no other test runs.
/// The command is in `docs/maintaining.md`.
///
/// One test, as `main()` starts Rust once per process.
void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('the app boots, and every page is answered', (tester) async {
    final data = Directory.systemTemp.createTempSync('skywave-main-test');
    addTearDown(() => data.deleteSync(recursive: true));
    final paths = _TestPaths();
    PathProviderPlatform.instance = paths;

    await app.main();
    await tester.pump();
    expect(find.byType(StartupPage), findsOneWidget);

    // `Boot` goes out only now, so the startup page was there to be seen.
    paths.support.complete(data.path);
    await _until(tester, find.byType(PairingPage));
    expect(find.byType(StartupPage), findsNothing);

    // Dimmed until the hub's form comes; its problems are the hub's words.
    final pair = find.widgetWithText(FilledButton, 'Pair');
    await _until(tester, find.byWidgetPredicate(_isEnabledField));
    await tester.enterText(find.byKey(const Key('pair-address')), 'h:p');
    await tester.ensureVisible(pair);
    await tester.tap(pair);
    await _until(tester, find.textContaining('Invalid server address "h:p"'));

    final ScreenNavigator(:routes, :channels) = tester.widget(
      find.byType(ScreenNavigator),
    );
    for (final (route, shown) in _pages(channels)) {
      final answer = shown.first.timeout(
        _patience,
        onTimeout: () => fail('the hub did not answer $route'),
      );
      routes.open(route, from: routes.routes.last);
      await tester.pump();
      await answer;
      await tester.pump();
      routes.close(route);
      await tester.pump();
    }

    // As closing the window does: Rust closes the core before it returns.
    expect(await binding.handleRequestAppExit(), AppExitResponse.exit);
  });
}

/// The pages that open without a session, each with what the hub shows there.
List<(AppRoute, Stream<Object>)> _pages(PageChannels channels) => [
  (const ApprovalsRoute(), channels.approvals.shown),
  (const NotificationsRoute(), channels.notifications.shown),
  (const SearchRoute(), channels.search.shown),
  (const ServerAddressesRoute(), channels.serverAddresses.shown),
  (const SessionListRoute(), channels.sessions.shown),
  (const SettingsRoute(), channels.settings.shown),
  (const StorageRoute(), channels.storage.shown),
  (const UsageRoute(), channels.usage.shown),
  (const UsageLimitsRoute(), channels.usageLimits.shown),
  (const WorktreesRoute(), channels.worktrees.shown),
];

bool _isEnabledField(Widget widget) =>
    widget is TextField &&
    widget.key == const Key('pair-address') &&
    (widget.enabled ?? true);

/// Draws frames until [finder] finds something.
Future<void> _until(WidgetTester tester, Finder finder) async {
  final waited = Stopwatch()..start();
  while (finder.evaluate().isEmpty) {
    if (waited.elapsed > _patience) fail('never on screen: $finder');
    await tester.pump(const Duration(milliseconds: 50));
  }
}

/// The app's directories for the test, never the user's own.
class _TestPaths extends PathProviderPlatform {
  final support = Completer<String>();

  @override
  Future<String?> getApplicationSupportPath() => support.future;
}
