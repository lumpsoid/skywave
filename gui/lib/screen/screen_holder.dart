import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:rinf/rinf.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The screen as Rust last sent it: the data of the pages that have no
/// channel of their own yet. `RouteStack` places it among the others. Lives
/// for the app's lifetime.
class ScreenHolder extends ChangeNotifier {
  StreamSubscription<RustSignalPack<ScreenUpdate>>? _subscription;

  /// Null until the first update.
  ScreenUpdate? get screen => _screen;
  ScreenUpdate? _screen;

  void connect() {
    _subscription = ScreenUpdate.rustSignalStream.listen(
      (pack) => apply(pack.message),
    );
  }

  /// Replaces the screen.
  void apply(ScreenUpdate update) {
    _screen = update;
    notifyListeners();
  }

  @override
  void dispose() {
    unawaited(_subscription?.cancel());
    super.dispose();
  }
}
