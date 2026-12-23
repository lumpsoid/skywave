import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const worktrees = WorktreesRoute();
const pairing = PairingRoute();
const info = SessionInfoRoute('s1');

const approvals = ApprovalsRoute();

const search = SearchRoute(sessionId: 's1');

void main() {
  late RouteStack stack;

  setUp(() => stack = RouteStack());

  /// Each entry as its screen, or the page Dart opened.
  List<Object> shown() => [
    for (final route in stack.routes)
      if (route is CoreRoute) route.update.screen.runtimeType else route,
  ];

  /// Opens the worktrees page over the active list.
  void openWorktrees() {
    stack.show(listScreen());
    stack.open(worktrees, from: stack.live!);
    expect(shown(), [ScreenViewSessionList, worktrees]);
  }

  test('is empty before the first screen', () {
    expect(stack.routes, isEmpty);
    expect(stack.live, isNull);
  });

  test("Rust's screens replace each other, over the list, which stays", () {
    stack.show(listScreen());
    stack.show(sessionScreen());
    expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
    stack.show(listScreen());
    expect(shown(), [ScreenViewSessionList]);
  });

  test("Rust's screens replace each other where no list is under them", () {
    stack.show(sessionScreen());
    stack.show(sessionScreen(sessionId: 's2'));
    expect(shown(), [ScreenViewSession]);
  });

  test('the tab starts on active and tells of each change once', () {
    var told = 0;
    stack.addListener(() => told++);
    expect(stack.sessions, ListKindView.active);
    stack.sessions = ListKindView.active;
    expect(told, 0, reason: 'the same tab is no change');
    stack.sessions = ListKindView.archived;
    expect(told, 1);
    stack.sessions = ListKindView.archived;
    expect(told, 1);
    stack.sessions = ListKindView.all;
    expect(told, 2);
    expect(stack.sessions, ListKindView.all);
  });

  test('the tab is kept while a session is over the list', () {
    stack.show(listScreen());
    stack.sessions = ListKindView.archived;
    stack.show(sessionScreen());
    expect(stack.sessions, ListKindView.archived);
    stack.show(listScreen());
    expect(shown(), [ScreenViewSessionList]);
    expect(stack.sessions, ListKindView.archived);
  });

  test('a screen sent again updates its entry, under an open page too', () {
    openWorktrees();
    final again = listScreen();
    stack.show(again);
    expect(shown(), [ScreenViewSessionList, worktrees]);
    expect(stack.live!.update, same(again));
  });

  test("a screen of Rust's goes over an open page, and back returns to it", () {
    openWorktrees();
    stack.show(sessionScreen());
    expect(shown(), [ScreenViewSessionList, worktrees, ScreenViewSession]);
    // What Rust shows next from there takes the session's place.
    stack.show(sessionScreen(sessionId: 's2'));
    expect(shown(), [ScreenViewSessionList, worktrees, ScreenViewSession]);
    stack.show(listScreen());
    expect(shown(), [ScreenViewSessionList, worktrees]);
  });

  test("a screen of Rust's over two pages Dart opened comes back to both", () {
    const settings = SettingsRoute();
    const storage = StorageRoute();
    stack.show(listScreen());
    stack.open(settings, from: stack.live!);
    stack.open(storage, from: settings);
    stack.show(sessionScreen());
    expect(shown(), [
      ScreenViewSessionList,
      settings,
      storage,
      ScreenViewSession,
    ]);
    stack.show(listScreen());
    expect(shown(), [ScreenViewSessionList, settings, storage]);
  });

  test('a page opens only from the page on top', () {
    openWorktrees();
    final list = stack.live!;
    // A second tap on the list's button.
    stack.open(worktrees, from: list);
    expect(shown(), [ScreenViewSessionList, worktrees]);

    // A tap on a list Rust has already left.
    stack.close(worktrees);
    stack.show(sessionScreen());
    stack.open(worktrees, from: list);
    expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
  });

  test('the list updated between frames still opens its page', () {
    stack.show(listScreen());
    final drawn = stack.live!;
    stack.show(listScreen());
    stack.open(worktrees, from: drawn);
    expect(shown(), [ScreenViewSessionList, worktrees]);
  });

  test("closes only the page on top, never a screen of Rust's", () {
    openWorktrees();
    stack.show(sessionScreen());
    stack.close(worktrees);
    stack.close(stack.live!);
    expect(shown(), [ScreenViewSessionList, worktrees, ScreenViewSession]);

    stack.show(listScreen());
    stack.close(worktrees);
    stack.close(worktrees);
    expect(shown(), [ScreenViewSessionList]);
  });

  group('a device paired while a session was over the pairing page', () {
    // As a notification tap leaves it.
    setUp(() {
      stack.show(listScreen());
      stack.open(pairing, from: stack.live!);
      stack.show(sessionScreen());
      expect(shown(), [ScreenViewSessionList, pairing, ScreenViewSession]);
    });

    test('ends on the list when the page hears of it first', () {
      stack.drop(pairing);
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
      stack.show(listScreen());
      expect(shown(), [ScreenViewSessionList]);
    });

    test("ends on the list when Rust's list comes first", () {
      stack.show(listScreen());
      expect(shown(), [ScreenViewSessionList, pairing]);
      stack.drop(pairing);
      expect(shown(), [ScreenViewSessionList]);
    });
  });

  test("drops nothing that is not open, and no screen of Rust's", () {
    openWorktrees();
    stack.drop(pairing);
    stack.drop(stack.live!);
    expect(shown(), [ScreenViewSessionList, worktrees]);
  });

  group('a page over a session', () {
    setUp(() {
      stack.show(listScreen());
      stack.show(sessionScreen());
      expect(stack.coveredSession, isNull);
      stack.open(info, from: stack.live!);
      expect(shown(), [ScreenViewSessionList, ScreenViewSession, info]);
    });

    test('stays while the session is updated, and covers it until closed', () {
      expect(stack.coveredSession, 's1');
      stack.show(sessionScreen());
      expect(shown(), [ScreenViewSessionList, ScreenViewSession, info]);
      stack.close(info);
      expect(stack.coveredSession, isNull);
    });

    test('goes when the user asks for that session, and for no other', () {
      var told = 0;
      stack.addListener(() => told++);
      stack.uncover('s2');
      expect(shown(), [ScreenViewSessionList, ScreenViewSession, info]);
      expect(told, 0);
      stack.uncover('s1');
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
      expect(told, 1);
      stack.uncover('s1');
      expect(told, 1, reason: 'nothing was over it');
    });

    test('goes when that session is opened from the approvals, which go '
        'too', () {
      stack.open(approvals, from: info);
      expect(shown(), [
        ScreenViewSessionList,
        ScreenViewSession,
        info,
        approvals,
      ]);
      expect(stack.coveredSession, 's1', reason: 'Rust is still on it');
      stack.uncover('s1');
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
    });

    test('goes with its session when Rust shows another', () {
      stack.show(sessionScreen(sessionId: 's2'));
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
      expect(stack.live!.sessionId, 's2');
      expect(stack.coveredSession, isNull);
    });

    test('goes with its session when another is opened from the approvals, '
        'and back from that returns to them', () {
      stack.open(approvals, from: info);
      stack.uncover('s2');
      stack.show(sessionScreen(sessionId: 's2'));
      expect(shown(), [ScreenViewSessionList, approvals, ScreenViewSession]);
      expect(stack.live!.sessionId, 's2');
      expect(stack.coveredSession, isNull);
      stack.show(listScreen());
      expect(shown(), [ScreenViewSessionList, approvals]);
    });

    test('goes with its session when Rust is back on the list', () {
      stack.show(listScreen());
      expect(shown(), [ScreenViewSessionList]);
      expect(stack.coveredSession, isNull);
    });

    test('of no session stays when Rust shows another', () {
      stack.open(pairing, from: info);
      stack.show(sessionScreen(sessionId: 's2'));
      expect(shown(), [ScreenViewSessionList, pairing, ScreenViewSession]);
    });
  });

  group('the search over a session', () {
    setUp(() {
      stack.show(listScreen());
      stack.show(sessionScreen());
      stack.open(search, from: stack.live!);
    });

    test('goes when a hit opens that session', () {
      expect(stack.coveredSession, 's1');
      stack.uncover('s1');
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
    });

    test('stays under another one, and is one page wherever it is opened', () {
      stack.uncover('s2');
      stack.show(sessionScreen(sessionId: 's2'));
      expect(shown(), [ScreenViewSessionList, search, ScreenViewSession]);
      const again = SearchRoute(sessionId: 's2');
      stack.open(again, from: stack.live!);
      expect(shown(), [ScreenViewSessionList, ScreenViewSession, again]);
      expect((stack.routes.last as SearchRoute).sessionId, 's2');
    });
  });

  group('back on a page of Dart\'s', () {
    const workdir = WorkdirRoute('s1');
    late int inside;
    void goInside() => inside++;

    setUp(() {
      inside = 0;
      stack.show(listScreen());
      stack.show(sessionScreen());
      stack.open(workdir, from: stack.live!);
    });

    test('goes inside it while it can, and then closes it', () {
      stack.setBackInside(workdir, goInside, active: true);
      stack.back(workdir);
      expect(inside, 1);
      expect(stack.routes.last, workdir);
      stack.setBackInside(workdir, goInside, active: false);
      stack.back(workdir);
      expect(inside, 1);
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
    });

    test('forgets what a page before it went back to', () {
      stack.setBackInside(workdir, goInside, active: true);
      stack.close(workdir);
      stack.open(workdir, from: stack.live!);
      void next() {}
      stack.setBackInside(workdir, next, active: true);
      stack.setBackInside(workdir, goInside, active: false);
      stack.back(workdir);
      expect(stack.routes.last, workdir, reason: 'the new one is kept');
      stack.setBackInside(workdir, next, active: false);
      stack.back(workdir);
      expect(inside, 0);
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
    });

    test('it goes with its session when Rust shows another', () {
      stack.show(sessionScreen(sessionId: 's2'));
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
    });
  });

  group('a crop page', () {
    test('over a session goes with it when Rust shows another', () {
      const crop = CropRoute('b1', 'make', sessionId: 's1');
      stack.show(listScreen());
      stack.show(sessionScreen());
      stack.open(crop, from: stack.live!);
      expect(shown(), [ScreenViewSessionList, ScreenViewSession, crop]);
      expect(stack.coveredSession, 's1');
      stack.show(sessionScreen(sessionId: 's2'));
      expect(shown(), [ScreenViewSessionList, ScreenViewSession]);
    });

    test('over storage stays when Rust shows a session', () {
      const storage = StorageRoute();
      const crop = CropRoute('b1', 'make');
      stack.show(listScreen());
      stack.open(storage, from: stack.live!);
      stack.open(crop, from: storage);
      expect(stack.coveredSession, isNull);
      stack.show(sessionScreen(sessionId: 's2'));
      expect(shown(), [
        ScreenViewSessionList,
        storage,
        crop,
        ScreenViewSession,
      ]);
    });
  });

  test('a page over the list covers no session', () {
    openWorktrees();
    expect(stack.coveredSession, isNull);
    stack.uncover('s1');
    expect(shown(), [ScreenViewSessionList, worktrees]);
  });

  test('a page opened again further up moves there', () {
    stack.show(listScreen());
    stack.open(pairing, from: stack.live!);
    stack.show(sessionScreen());
    stack.open(pairing, from: stack.live!);
    expect(shown(), [ScreenViewSessionList, ScreenViewSession, pairing]);
  });
}
