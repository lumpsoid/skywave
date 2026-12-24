import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/session/app_screen_view.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import 'rows.dart';

/// A phone's capture: 1080x2400 pixels, its file missing (so the image shows
/// its error stand-in).
const phoneCapture = ScreenCaptureView(
  captureId: 'c1',
  path: '/nonexistent/skywave-screen.png',
  width: 1080,
  height: 2400,
);

ScreenPaneView paneWith({
  ScreenCaptureView? capture,
  List<ScreenRequestView> requests = const [],
  List<ScreenDeviceView> devices = const [],
  String? device,
  int textRev = 1,
}) => ScreenPaneView(
  devices: devices,
  device: device,
  capture: capture,
  requests: requests,
  textRev: textRev,
);

ScreenRequestView request(
  String key,
  String label,
  String stateLabel, {
  bool stale = false,
  bool refused = false,
  bool discardable = false,
}) => ScreenRequestView(
  key: key,
  label: label,
  stateLabel: stateLabel,
  waiting: false,
  stale: stale,
  refused: refused,
  discardable: discardable,
);

/// The session page on its Screen tab, Rust answering with [pane]; returns
/// Rust's side. A tall window, so the capture has room.
Future<FakeSession> pumpScreen(WidgetTester tester, ScreenPaneView? pane) {
  tester.view.physicalSize = const Size(540, 1600);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  return pumpSession(
    tester,
    screen: screenWith(),
    session: FakeSession(
      shown: tabsWith(view: SessionViewKind.screen, screen: true),
      appScreen: pane,
    ),
    sent: [],
  );
}

IconButton iconButton(WidgetTester tester, String key) =>
    tester.widget<IconButton>(find.byKey(Key(key)));

/// What the app screen's text field holds.
String _fieldText(WidgetTester tester) => tester
    .widget<TextField>(find.byKey(const Key('app-screen-text')))
    .controller!
    .text;

void main() {
  testWidgets('a tap on the image goes out in capture pixels', (tester) async {
    final session = await pumpScreen(tester, paneWith(capture: phoneCapture));

    await tester.tap(find.byKey(const Key('app-screen-image')));
    await tester.pump();

    final tap = session.asked.single as SessionIntentTapScreen;
    expect(tap.sessionId, 's1');
    expect(tap.captureId, 'c1');
    expect((tap.x - 1080 ~/ 2).abs(), lessThanOrEqualTo(1));
    expect((tap.y - 2400 ~/ 2).abs(), lessThanOrEqualTo(1));
  });

  testWidgets('a drag goes out as a swipe', (tester) async {
    final session = await pumpScreen(tester, paneWith(capture: phoneCapture));

    final image = find.byKey(const Key('app-screen-image'));
    final down = tester.getCenter(image);
    await tester.drag(image, const Offset(0, -200));
    await tester.pump();

    final swipe = session.asked.single as SessionIntentSwipeScreen;
    expect(swipe.captureId, 'c1');
    expect(swipe.fromY, greaterThan(swipe.toY));
    // It starts where the finger went down, within 2 capture pixels.
    final box = tester.getRect(image);
    final downY = ((down.dy - box.top) / box.height * 2400).floor();
    expect((swipe.fromY - downY).abs(), lessThanOrEqualTo(2));
  });

  testWidgets('the keys, the device list, a pick and a capture each send '
      'their intent', (tester) async {
    final session = await pumpScreen(
      tester,
      paneWith(
        capture: phoneCapture,
        devices: const [
          ScreenDeviceView(serial: 'a', label: 'Pixel a', ready: true),
          ScreenDeviceView(serial: 'b', label: 'Pixel b', ready: true),
        ],
        device: 'a',
      ),
    );

    for (final (key, view) in [
      ('app-screen-back', AppScreenKeyView.back),
      ('app-screen-home', AppScreenKeyView.home),
      ('app-screen-recents', AppScreenKeyView.recents),
    ]) {
      await tester.tap(find.byKey(Key(key)));
      await tester.pump();
      expect(
        session.asked.last,
        SessionIntentPressScreenKey(
          sessionId: 's1',
          captureId: 'c1',
          key: view,
        ),
        reason: key,
      );
    }

    await tester.tap(find.byKey(const Key('app-screen-devices')));
    await tester.pump();
    expect(
      session.asked.last,
      const SessionIntentListScreenDevices(sessionId: 's1'),
    );

    await tester.tap(find.byKey(const Key('app-screen-capture')));
    await tester.pump();
    expect(
      session.asked.last,
      const SessionIntentCaptureScreen(sessionId: 's1'),
    );

    await tester.tap(find.byKey(const Key('app-screen-device')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Pixel b').last);
    await tester.pumpAndSettle();
    expect(
      session.asked.last,
      const SessionIntentPickScreenDevice(sessionId: 's1', serial: 'b'),
    );
  });

  testWidgets('keys and the send are off without a capture, and without an '
      'app screen at all', (tester) async {
    for (final pane in [paneWith(), null]) {
      final session = await pumpScreen(tester, pane);

      for (final key in [
        'app-screen-back',
        'app-screen-home',
        'app-screen-recents',
        'app-screen-send',
      ]) {
        expect(iconButton(tester, key).onPressed, isNull, reason: '$pane $key');
      }
      expect(find.text('No devices listed yet'), findsOneWidget);
      expect(session.asked, isEmpty);
    }
  });

  testWidgets('a refused request can be dismissed', (tester) async {
    final session = await pumpScreen(
      tester,
      paneWith(
        capture: phoneCapture,
        requests: [
          request(
            'r1',
            'tap 10,20',
            'failed',
            refused: true,
            discardable: true,
          ),
          // Refused but not discardable: no dismiss button.
          request('r2', 'tap 5,5', 'failed', refused: true),
        ],
      ),
    );

    expect(find.byKey(const Key('app-screen-dismiss-r2')), findsNothing);
    await tester.tap(find.byKey(const Key('app-screen-dismiss-r1')));
    await tester.pump();

    expect(
      session.asked.single,
      const SessionIntentDiscard(sessionId: 's1', commandId: 'r1'),
    );
  });

  testWidgets('every request Rust sends shows: Dart cuts none', (tester) async {
    await pumpScreen(
      tester,
      paneWith(
        capture: phoneCapture,
        requests: [
          for (var i = 0; i < 7; i++) request('r$i', 'tap $i,$i', 'done'),
        ],
      ),
    );

    for (var i = 0; i < 7; i++) {
      expect(find.text('tap $i,$i — done'), findsOneWidget);
    }
  });

  testWidgets('typed text goes out with the rev, and stays until the rev '
      'moves on', (tester) async {
    final session = await pumpScreen(
      tester,
      paneWith(capture: phoneCapture, textRev: 3),
    );

    await tester.enterText(find.byKey(const Key('app-screen-text')), 'hello');
    await tester.tap(find.byKey(const Key('app-screen-send')));
    await tester.pump();

    expect(
      session.asked.single,
      const SessionIntentTypeOnScreen(
        sessionId: 's1',
        captureId: 'c1',
        rev: 3,
        text: 'hello',
      ),
    );
    expect(_fieldText(tester), 'hello');

    // Another screen of the same rev (a refused send, a new capture) keeps
    // the text.
    session.show(
      appScreen: paneWith(capture: phoneCapture, textRev: 3, device: 'a'),
    );
    await tester.pump();
    expect(_fieldText(tester), 'hello');

    // Queued: the rev moves on and the field empties.
    session.show(appScreen: paneWith(capture: phoneCapture, textRev: 4));
    await tester.pump();
    expect(_fieldText(tester), '');
  });

  testWidgets('stale requests show in the error colour', (tester) async {
    await pumpScreen(
      tester,
      paneWith(
        capture: phoneCapture,
        requests: [
          request('r1', 'tap 10,20', 'failed', stale: true),
          request('r2', 'capture', 'done'),
        ],
      ),
    );

    final error = Theme.of(tester.element(find.byType(AppScreenView)))
        .colorScheme
        .error;
    expect(
      tester.widget<Text>(find.text('tap 10,20 — failed')).style?.color,
      error,
    );
    expect(
      tester.widget<Text>(find.text('capture — done')).style?.color,
      isNot(error),
    );
  });
}
