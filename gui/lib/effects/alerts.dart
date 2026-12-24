import 'dart:async';

import 'package:rinf/rinf.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Posts and takes down system notifications.
abstract interface class AlertSink {
  void notify({
    required int id,
    required String title,
    required String body,
    required NotifyKind kind,
    String? sessionId,
  });
  void dismiss(int id);
}

/// Hands every [AlertShown] Rust sends to its [AlertSink] method, and keeps
/// nothing. Rust decides what to post and take down, with or without a page
/// open, so this lives for the app's lifetime.
class AlertsListener {
  AlertsListener(this.sink);

  final AlertSink sink;
  StreamSubscription<RustSignalPack<AlertShown>>? _subscription;

  void connect() {
    _subscription = AlertShown.rustSignalStream.listen(
      (pack) => apply(pack.message),
    );
  }

  /// Posts or takes down one notification.
  void apply(AlertShown shown) {
    if (shown is AlertShownPost) {
      sink.notify(
        id: shown.id,
        title: shown.title,
        body: shown.body,
        kind: shown.kind,
        sessionId: shown.sessionId,
      );
    } else if (shown is AlertShownDismiss) {
      sink.dismiss(shown.id);
    }
  }

  void dispose() => unawaited(_subscription?.cancel());
}
