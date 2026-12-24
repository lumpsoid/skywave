import 'package:flutter/foundation.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The app's pages, bottom first; the last one is on screen. Dart opens and
/// closes the pages that moved to a channel of their own, a session's too.
/// Between pairing and the session list Rust still navigates, and [show]
/// follows it. Lives as long as the engine,
/// so a new widget tree (another Android Activity, a restart after the hub
/// failed) opens where the last one was.
class RouteStack extends ChangeNotifier {
  List<AppRoute> _routes = const [];

  /// The pages Dart opened on which back goes somewhere first, and what it
  /// does there.
  final _backInside = <AppRoute, VoidCallback>{};

  /// Which sessions the session list shows: its tab, kept while away from it.
  ListKindView get sessions => _sessions;
  ListKindView _sessions = ListKindView.active;
  set sessions(ListKindView list) {
    if (list == _sessions) return;
    _sessions = list;
    notifyListeners();
  }

  /// Empty until Rust sent its first screen, but for a session opened before
  /// it; the first of Rust's is a [CoreRoute].
  List<AppRoute> get routes => _routes;

  /// The screen Rust is on: the topmost of its own. Null before the first.
  CoreRoute? get live => _routes.whereType<CoreRoute>().lastOrNull;

  /// Rust sent [update].
  ///
  /// - A place already in the stack: Rust is back on it, or updated it. What
  ///   Rust showed over it goes; the pages Dart opened on it stay.
  /// - Rust's first screen, the session list, goes under the pages Dart
  ///   opened before it (a notification's session).
  /// - A screen Rust can't go back from, found nowhere in the stack, is a new
  ///   start: nothing stays under it.
  /// - Any other screen goes over the session list, or over a page Dart
  ///   opened, so that back returns there. Any other screen of Rust's on top
  ///   it replaces.
  void show(ScreenUpdate update) {
    final next = CoreRoute(update);
    final at = _routes.lastIndexWhere(
      (route) => route is CoreRoute && route.place == next.place,
    );
    if (at >= 0) {
      _routes = [
        ..._routes.take(at),
        next,
        ..._routes.skip(at + 1).takeWhile((route) => route is! CoreRoute),
      ];
    } else if (live == null && next.isList) {
      _routes = [next, ..._routes];
    } else if (!update.canGoBack) {
      _routes = [next];
    } else {
      final replaced = switch (_routes.lastOrNull) {
        final CoreRoute top => !top.isList,
        _ => false,
      };
      _routes = [
        ..._routes.take(replaced ? _routes.length - 1 : _routes.length),
        next,
      ];
    }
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
    final top = _routes.lastOrNull;
    final asked = switch ((top, from)) {
      (final CoreRoute top, final CoreRoute from) => top.place == from.place,
      _ => top == from,
    };
    if (!asked) return;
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

  /// Takes [route], a page Dart opened that has done its work, out of the
  /// stack wherever it is: Rust may have gone over it meanwhile.
  void drop(AppRoute route) {
    if (route is CoreRoute || !_routes.contains(route)) return;
    _routes = [..._routes.where((open) => open != route)];
    notifyListeners();
  }

  /// While [active], [back] is what back does on [route], a page Dart opened,
  /// in place of closing it. Only the [back] given last is taken out again: a
  /// page in its exit animation leaves the one that took its place alone.
  void setBackInside(
    AppRoute route,
    VoidCallback back, {
    required bool active,
  }) {
    if (active) {
      _backInside[route] = back;
    } else if (_backInside[route] == back) {
      _backInside.remove(route);
    }
  }

  /// Goes back on [route], a page Dart opened: inside it, or out of it.
  void back(AppRoute route) {
    if (_backInside[route] case final inside?
        when _routes.lastOrNull == route) {
      inside();
    } else {
      close(route);
    }
  }

  /// Closes [route], a page Dart opened, if it is on top.
  void close(AppRoute route) {
    if (route is CoreRoute || _routes.lastOrNull != route) return;
    _routes = _routes.sublist(0, _routes.length - 1);
    notifyListeners();
  }
}
