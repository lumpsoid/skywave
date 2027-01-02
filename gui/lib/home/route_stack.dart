import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The app's pages, bottom first; the last one is on screen. The bottom one
/// is the page Rust's boot starts on ([start]): the session list, or pairing
/// on a device never paired, which back never closes. Lives as long as the
/// engine,
/// so a new widget tree (another Android Activity, a restart after the hub
/// failed) opens where the last one was.
class RouteStack extends ChangeNotifier {
  List<AppRoute> _routes = const [];

  /// The pages on which back goes somewhere first, and what it does there.
  final _backInside = <AppRoute, VoidCallback>{};

  /// Empty until Rust booted, but for a session opened before it.
  List<AppRoute> get routes => _routes;

  /// Whether the page Rust's boot starts on is in place, at the bottom.
  bool get started =>
      _routes.firstOrNull is SessionListRoute ||
      _routes.firstOrNull is PairingRoute;

  /// Rust booted, starting on [page].
  ///
  /// - Pairing: the device never paired, and nothing else can show.
  /// - The session list: a stack that has it already is kept as it is, so a
  ///   rebuilt widget tree opens where the last one was. Otherwise it goes
  ///   under the pages Dart opened before (a notification's session), in
  ///   place of a pairing page the device has since gone past.
  void start(StartPageView page) {
    switch (page) {
      case StartPageView.pairing:
        _routes = const [PairingRoute()];
      case StartPageView.sessionList:
        if (_routes.firstOrNull is SessionListRoute) return;
        _routes = [
          const SessionListRoute(),
          ..._routes.skipWhile((route) => route is PairingRoute),
        ];
    }
    notifyListeners();
  }

  /// The device paired: the pairing page goes, wherever it is. On a device
  /// that had never paired it was the bottom page, and the session list takes
  /// its place.
  void paired() {
    _routes = [
      if (_routes.firstOrNull is! SessionListRoute) const SessionListRoute(),
      for (final open in _routes)
        if (open is! PairingRoute) open,
    ];
    notifyListeners();
  }

  /// Shows [sessionId]'s page, wherever it is asked for. The pages of another
  /// session go: a session never lies over another one. If the session's page
  /// is in the stack, what lies over it goes; otherwise it opens on top.
  void openSession(String sessionId) {
    final route = SessionRoute(sessionId);
    _routes = [
      for (final open in _routes)
        if (!_isOfAnotherSession(open, sessionId)) open,
    ];
    final at = _routes.indexOf(route);
    _routes = at >= 0 ? _routes.sublist(0, at + 1) : [..._routes, route];
    notifyListeners();
  }

  static bool _isOfAnotherSession(AppRoute route, String session) =>
      switch (_sessionOf(route)) {
        final of? => of != session,
        null => false,
      };

  static bool _isOfSession(AppRoute route, String session) =>
      _sessionOf(route) == session;

  /// The session [route] is a page of; null for one of no session.
  static String? _sessionOf(AppRoute route) => switch (route) {
    CropRoute(:final sessionId?) ||
    SessionInfoRoute(:final sessionId) ||
    SessionRoute(:final sessionId) ||
    SubagentRoute(:final sessionId) ||
    WorkdirRoute(:final sessionId) => sessionId,
    _ => null,
  };

  /// A search page hit asks for [sessionId] at [hit]: the session's page takes
  /// it with its next `Open`, and shows as [openSession] shows it.
  void openHit(String sessionId, SessionHit hit) {
    _hit = (sessionId: sessionId, hit: hit);
    openSession(sessionId);
  }

  ({String sessionId, SessionHit hit})? _hit;

  /// The hit [sessionId]'s page is to open at, until it takes it.
  SessionHit? hitFor(String sessionId) =>
      _hit?.sessionId == sessionId ? _hit?.hit : null;

  /// The session's page sent [hit]: a page opened on it later starts without.
  void takeHit(SessionHit hit) {
    if (identical(_hit?.hit, hit)) _hit = null;
  }

  /// Opens [route] over [from], the page it was asked from. Nothing happens
  /// once that page is not on top any more: a second tap, or one during its
  /// exit animation. Open already further down, it moves here: its one
  /// controller serves one page.
  void open(AppRoute route, {required AppRoute from}) {
    if (_routes.lastOrNull != from) return;
    _backInside.remove(route);
    _routes = [..._routes.where((open) => open != route), route];
    notifyListeners();
  }

  /// Takes the pages of [sessionId] out of the stack, wherever they are: the
  /// session is gone from this device.
  void dropSession(String sessionId) {
    final kept = [
      for (final open in _routes)
        if (!_isOfSession(open, sessionId)) open,
    ];
    if (kept.length == _routes.length) return;
    _routes = kept;
    notifyListeners();
  }

  /// Takes [route], a page that has done its work, out of the stack wherever
  /// it is: another may have opened over it meanwhile. The bottom page stays.
  void drop(AppRoute route) {
    if (!_routes.skip(1).contains(route)) return;
    _routes = [
      _routes.first,
      ..._routes.skip(1).where((open) => open != route),
    ];
    notifyListeners();
  }

  /// While [active], [back] is what back does on [route], in place of
  /// closing it. Only the [back] given last is taken out again: a
  /// page in its exit animation leaves the one that took its place alone.
  ///
  /// This decides whether back leaves the app on the bottom page, and whether
  /// Android's back swipe may pop another one, so a change is told to
  /// listeners, after the call: a page that goes calls this while the widget
  /// tree is locked.
  void setBackInside(
    AppRoute route,
    VoidCallback back, {
    required bool active,
  }) {
    final had = _backInside.containsKey(route);
    if (active) {
      _backInside[route] = back;
    } else if (_backInside[route] == back) {
      _backInside.remove(route);
    }
    if (had != _backInside.containsKey(route)) {
      scheduleMicrotask(notifyListeners);
    }
  }

  /// Back on [route] goes somewhere inside it first ([setBackInside]).
  bool goesBackInside(AppRoute route) => _backInside.containsKey(route);

  /// Goes back on [route]: inside it, or out of it.
  void back(AppRoute route) {
    if (_backInside[route] case final inside?
        when _routes.lastOrNull == route) {
      inside();
    } else {
      close(route);
    }
  }

  /// Closes [route] if it is on top, unless it is the bottom page.
  void close(AppRoute route) {
    if (_routes.length < 2 || _routes.last != route) return;
    _routes = _routes.sublist(0, _routes.length - 1);
    notifyListeners();
  }
}
