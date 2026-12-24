import 'dart:async';

import 'package:rinf/rinf.dart';
import 'package:skywave_gui/effects/alerts.dart';
import 'package:skywave_gui/effects/background_service.dart';
import 'package:skywave_gui/effects/notifications.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Carries out platform effects; one method per [PlatformEffect] variant.
abstract interface class EffectSink {
  void backgroundService({required bool run});
}

/// Hands every [PlatformEffect] Rust sends to its [EffectSink] method, and
/// keeps nothing. Lives for the app's lifetime.
class EffectsListener {
  EffectsListener(this.sink);

  final EffectSink sink;
  StreamSubscription<RustSignalPack<PlatformEffect>>? _subscription;

  void connect() {
    _subscription = PlatformEffect.rustSignalStream.listen(
      (pack) => apply(pack.message),
    );
  }

  /// Performs one effect.
  void apply(PlatformEffect effect) {
    if (effect is PlatformEffectBackgroundService) {
      sink.backgroundService(run: effect.run);
    }
  }

  void dispose() => unawaited(_subscription?.cancel());
}

/// The app's sink: system notifications and Android's stay-connected
/// service.
class AppEffectSink implements EffectSink, AlertSink {
  AppEffectSink(this.notifications, this.background);

  final SystemNotifications notifications;
  final BackgroundService background;

  @override
  void notify({
    required int id,
    required String title,
    required String body,
    required NotifyKind kind,
    String? sessionId,
  }) => unawaited(
    notifications.show(
      id: id,
      title: title,
      body: body,
      kind: kind,
      sessionId: sessionId,
    ),
  );

  @override
  void dismiss(int id) => unawaited(notifications.dismiss(id));

  @override
  void backgroundService({required bool run}) =>
      unawaited(run ? background.start() : background.stop());
}
