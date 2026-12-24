import 'package:flutter/foundation.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The app's pages, bottom first; the last one is on screen. Dart opens and
/// closes the pages that moved to a channel of their own. Among the others
/// Rust still navigates, and [show] follows it. Lives as long as the engine,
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

  /// Empty until Rust sent its first screen; the first is a [CoreRoute].
  List<AppRoute> get routes => _routes;

  /// The screen Rust is on: the topmost of its own. Null before the first.
  CoreRoute? get live => _routes.whereType<CoreRoute>().lastOrNull;

  /// The session a page Dart opened lies over: Rust is on it, but the user
  /// does not see it. Null when the page on screen is Rust's, or lies over
  /// another screen.
  String? get coveredSession =>
      _routes.lastOrNull is CoreRoute ? null : live?.sessionId;

  /// Rust sent [update].
  ///
  /// - A place already in the stack: Rust is back on it, or updated it. What
  ///   Rust showed over it goes; the pages Dart opened on it stay. On a
  ///   session Rust comes back to from another screen they go too: the user
  ///   asked for the session.
  /// - A session never lies over another one, which goes with its own pages.
  /// - A screen Rust can't go back from, found nowhere in the stack, is a new
  ///   start: nothing stays under it.
  /// - Any other screen goes over the session list, or over a page Dart
  ///   opened, so that back returns there. Any other screen of Rust's on top
  ///   it replaces.
  void show(ScreenUpdate update) {
    final next = CoreRoute(update);
    final session = next.sessionId;
    if (session != null) {
      final updated = live?.place == next.place;
      _routes = [
        for (final route in _routes)
          if (!_isOfAnotherSession(route, session)) route,
      ];
      if (!updated) _uncover(next.place);
    }
    final at = _routes.lastIndexWhere(
      (route) => route is CoreRoute && route.place == next.place,
    );
    if (at >= 0) {
      _routes = [
        ..._routes.take(at),
        next,
        ..._routes.skip(at + 1).takeWhile((route) => route is! CoreRoute),
      ];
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

  static bool _isOfAnotherSession(AppRoute route, String session) =>
      switch (route) {
        CoreRoute(:final sessionId?) ||
        CropRoute(:final sessionId?) ||
        SessionInfoRoute(:final sessionId) ||
        SubagentRoute(:final sessionId) ||
        WorkdirRoute(:final sessionId) => sessionId != session,
        _ => false,
      };

  /// A search page hit asks for [sessionId] at [hit]: the session's page takes
  /// it with its next `Open`. What covers the session goes.
  void openHit(String sessionId, SessionHit hit) {
    _hit = (sessionId: sessionId, hit: hit);
    uncover(sessionId);
  }

  ({String sessionId, SessionHit hit})? _hit;

  /// The hit [sessionId]'s page is to open at, until it takes it.
  SessionHit? hitFor(String sessionId) =>
      _hit?.sessionId == sessionId ? _hit?.hit : null;

  /// The session's page sent [hit]: a page opened on it later starts without.
  void takeHit(SessionHit hit) {
    if (identical(_hit?.hit, hit)) _hit = null;
  }

  /// The user asked for [sessionId]. If Rust is on it already it sends
  /// nothing new, so the pages Dart opened over it go here.
  void uncover(String sessionId) {
    if (coveredSession != sessionId) return;
    _uncover(live!.place);
    notifyListeners();
  }

  /// Takes out what is over [place], if that is in the stack.
  void _uncover(Object place) {
    final at = _routes.lastIndexWhere(
      (route) => route is CoreRoute && route.place == place,
    );
    if (at >= 0) _routes = _routes.sublist(0, at + 1);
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
