import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Tells Rust which session a page of Dart's lies over, each time that
/// changes: Rust stays on that session, but the user does not see it. Made
/// once in `main`, for the app's life. Goes once the session page has a
/// channel of its own (D72).
class CoveredSession {
  CoveredSession(this._routes, this._send) {
    _routes.addListener(_tell);
  }

  final RouteStack _routes;
  final SendIntent _send;

  /// What Rust was told last.
  String? _told;

  void _tell() {
    final covered = _routes.coveredSession;
    if (covered == _told) return;
    _told = covered;
    _send.act(ActionIntentCoverSession(sessionId: covered));
  }
}
