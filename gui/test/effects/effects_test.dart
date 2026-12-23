import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/effects/effects.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

void main() {
  test('each effect reaches its sink method, and nothing is kept', () {
    final sink = FakeEffectSink();
    EffectsListener(sink)
      ..apply(
        const PlatformEffectNotify(
          id: 6,
          title: 'work',
          body: 'approval needed · work',
          kind: NotifyKind.approval,
          sessionId: 's1',
        ),
      )
      ..apply(const PlatformEffectDismiss(id: 6))
      ..apply(const PlatformEffectCopyToClipboard(text: 'cargo test'))
      ..apply(const PlatformEffectOpenFile(path: '/tmp/blob'))
      ..apply(const PlatformEffectNotice(text: 'copied 10 B'))
      ..apply(const PlatformEffectError(text: 'disk full'))
      ..apply(const PlatformEffectBackgroundService(run: true))
      ..apply(const PlatformEffectBackgroundService(run: false));

    expect(sink.done, [
      'notify 6 approval: approval needed · work (s1)',
      'dismiss 6',
      'copy: cargo test',
      'open: /tmp/blob',
      'notice: copied 10 B',
      'error: disk full',
      'background: run',
      'background: stop',
    ]);
  });
}
