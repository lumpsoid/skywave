import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/effects/alerts.dart';
import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

void main() {
  test('each effect reaches its sink method, and nothing is kept', () {
    final sink = FakeEffectSink();
    EffectsListener(sink)
      ..apply(const PlatformEffectError(text: 'disk full'))
      ..apply(const PlatformEffectBackgroundService(run: true))
      ..apply(const PlatformEffectBackgroundService(run: false));

    expect(sink.done, [
      'error: disk full',
      'background: run',
      'background: stop',
    ]);
  });

  test('each alert reaches its sink method, and nothing is kept', () {
    final sink = FakeEffectSink();
    AlertsListener(sink)
      ..apply(
        const AlertShownPost(
          id: 6,
          title: 'work',
          body: 'approval needed · work',
          kind: NotifyKind.approval,
          sessionId: 's1',
        ),
      )
      ..apply(const AlertShownDismiss(id: 6));

    expect(sink.done, [
      'notify 6 approval: approval needed · work (s1)',
      'dismiss 6',
    ]);
  });
}
