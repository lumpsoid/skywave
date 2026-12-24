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
const s1 = SessionRoute('s1');
const s2 = SessionRoute('s2');
const list = ScreenView.sessionList;

void main() {
  late RouteStack stack;

  setUp(() => stack = RouteStack());

  /// Each entry as its screen, or the page Dart opened.
  List<Object> shown() => [
    for (final route in stack.routes)
      if (route is CoreRoute) route.update.screen else route,
  ];

  /// Opens the worktrees page over the active list.
  void openWorktrees() {
    stack.show(listScreen());
    stack.open(worktrees, from: stack.live!);
    expect(shown(), [list, worktrees]);
  }

  test("a session gone takes its pages, and no other's", () {
    stack.show(listScreen());
    stack.openSession('s1');
    stack.open(info, from: s1);
    stack.open(search, from: info);
    var told = 0;
    stack.addListener(() => told++);
    stack.dropSession('s2');
    expect(told, 0, reason: 'nothing of s2 to take');
    stack.dropSession('s1');
    expect(shown(), [
      list,
      search,
    ], reason: 'the search widens to every session');
    expect(told, 1);
  });

  test('is empty before the first screen', () {
    expect(stack.routes, isEmpty);
    expect(stack.live, isNull);
  });

  test("the list Rust goes to once paired is a new start", () {
    stack.show(unpairedScreen());
    expect(shown(), [ScreenView.unpaired]);
    stack.show(listScreen());
    expect(shown(), [list]);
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
    stack.openSession('s1');
    stack.close(s1);
    expect(shown(), [list]);
    expect(stack.sessions, ListKindView.archived);
  });

  test('a screen sent again updates its entry, under open pages too', () {
    openWorktrees();
    stack.openSession('s1');
    final again = listScreen();
    stack.show(again);
    expect(shown(), [list, worktrees, s1]);
    expect(stack.live!.update, same(again));
  });

  test('a page opens only from the page on top', () {
    openWorktrees();
    final drawn = stack.live!;
    // A second tap on the list's button.
    stack.open(worktrees, from: drawn);
    expect(shown(), [list, worktrees]);

    // A tap on a list a session has covered since.
    stack.close(worktrees);
    stack.openSession('s1');
    stack.open(worktrees, from: drawn);
    expect(shown(), [list, s1]);
  });

  test('the list updated between frames still opens its page', () {
    stack.show(listScreen());
    final drawn = stack.live!;
    stack.show(listScreen());
    stack.open(worktrees, from: drawn);
    expect(shown(), [list, worktrees]);
  });

  test("closes only the page on top, never a screen of Rust's", () {
    openWorktrees();
    stack.openSession('s1');
    stack.close(worktrees);
    stack.close(stack.live!);
    expect(shown(), [list, worktrees, s1]);

    stack.close(s1);
    stack.close(worktrees);
    stack.close(worktrees);
    expect(shown(), [list]);
  });

  test("drops nothing that is not open, and no screen of Rust's", () {
    openWorktrees();
    stack.drop(pairing);
    stack.drop(stack.live!);
    expect(shown(), [list, worktrees]);
  });

  group('a session', () {
    test('opens over the page it is asked from, and back returns there', () {
      openWorktrees();
      stack.openSession('s1');
      expect(shown(), [list, worktrees, s1]);
      stack.close(s1);
      expect(shown(), [list, worktrees]);
    });

    test('opened before the first screen goes over the list', () {
      // A notification tapped as the app starts.
      stack.openSession('s1');
      stack.show(listScreen());
      expect(shown(), [list, s1]);
      expect(stack.live!.isList, isTrue);
    });

    test('opened before pairing goes with the new start', () {
      stack.openSession('s1');
      stack.show(unpairedScreen());
      expect(shown(), [ScreenView.unpaired]);
    });

    test('goes with what Dart opened when Rust starts anew', () {
      stack.show(listScreen());
      stack.openSession('s1');
      stack.open(info, from: s1);
      stack.show(unpairedScreen());
      expect(shown(), [ScreenView.unpaired]);
    });

    test('stays over a pairing page that is dropped once paired', () {
      // As a notification tap leaves it.
      stack.show(listScreen());
      stack.open(pairing, from: stack.live!);
      stack.openSession('s1');
      expect(shown(), [list, pairing, s1]);
      stack.show(listScreen());
      stack.drop(pairing);
      expect(shown(), [list, s1]);
    });
  });

  group('a page over a session', () {
    var told = 0;

    setUp(() {
      stack.show(listScreen());
      stack.openSession('s1');
      stack.open(info, from: s1);
      expect(shown(), [list, s1, info]);
      told = 0;
      stack.addListener(() => told++);
    });

    test('goes when the user asks for that session', () {
      stack.openSession('s1');
      expect(shown(), [list, s1]);
      expect(told, 1);
    });

    test('goes when that session is opened from the approvals, which go '
        'too', () {
      stack.open(approvals, from: info);
      expect(shown(), [list, s1, info, approvals]);
      stack.openSession('s1');
      expect(shown(), [list, s1]);
    });

    test('goes with its session when another is opened, which goes on top', () {
      stack.openSession('s2');
      expect(shown(), [list, s2]);
    });

    test('goes with its session when another is opened from the approvals, '
        'and back from that returns to them', () {
      stack.open(approvals, from: info);
      stack.openSession('s2');
      expect(shown(), [list, approvals, s2]);
      stack.close(s2);
      expect(shown(), [list, approvals]);
    });

    test('of no session stays when another is opened', () {
      stack.open(pairing, from: info);
      stack.openSession('s2');
      expect(shown(), [list, pairing, s2]);
    });

    test("stays while Rust's list is updated", () {
      stack.show(listScreen());
      expect(shown(), [list, s1, info]);
    });
  });

  group('the search over a session', () {
    setUp(() {
      stack.show(listScreen());
      stack.openSession('s1');
      stack.open(search, from: s1);
    });

    test('goes when a hit opens that session, which takes the hit', () {
      const hit = SessionHit(at: 's:3', query: 'work');
      stack.openHit('s1', hit);
      expect(shown(), [list, s1]);
      expect(stack.hitFor('s2'), isNull);
      expect(stack.hitFor('s1'), same(hit));
      stack.takeHit(hit);
      expect(stack.hitFor('s1'), isNull);
    });

    test('stays under another one, and is one page wherever it is opened', () {
      stack.openSession('s2');
      expect(shown(), [list, search, s2]);
      const again = SearchRoute(sessionId: 's2');
      stack.open(again, from: s2);
      expect(shown(), [list, s2, again]);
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
      stack.openSession('s1');
      stack.open(workdir, from: s1);
    });

    test('goes inside it while it can, and then closes it', () {
      stack.setBackInside(workdir, goInside, active: true);
      stack.back(workdir);
      expect(inside, 1);
      expect(stack.routes.last, workdir);
      stack.setBackInside(workdir, goInside, active: false);
      stack.back(workdir);
      expect(inside, 1);
      expect(shown(), [list, s1]);
    });

    test('forgets what a page before it went back to', () {
      stack.setBackInside(workdir, goInside, active: true);
      stack.close(workdir);
      stack.open(workdir, from: s1);
      void next() {}
      stack.setBackInside(workdir, next, active: true);
      stack.setBackInside(workdir, goInside, active: false);
      stack.back(workdir);
      expect(stack.routes.last, workdir, reason: 'the new one is kept');
      stack.setBackInside(workdir, next, active: false);
      stack.back(workdir);
      expect(inside, 0);
      expect(shown(), [list, s1]);
    });

    test('it goes with its session when another is opened', () {
      stack.openSession('s2');
      expect(shown(), [list, s2]);
    });

    test('closes the session, back on the list', () {
      stack.close(workdir);
      stack.back(s1);
      expect(shown(), [list]);
    });
  });

  group('a crop page', () {
    test('over a session goes with it when another is opened', () {
      const crop = CropRoute('b1', 'make', sessionId: 's1');
      stack.show(listScreen());
      stack.openSession('s1');
      stack.open(crop, from: s1);
      expect(shown(), [list, s1, crop]);
      stack.openSession('s2');
      expect(shown(), [list, s2]);
    });

    test('over storage stays when a session is opened', () {
      const storage = StorageRoute();
      const crop = CropRoute('b1', 'make');
      stack.show(listScreen());
      stack.open(storage, from: stack.live!);
      stack.open(crop, from: storage);
      stack.openSession('s2');
      expect(shown(), [list, storage, crop, s2]);
    });
  });

  test('a page opened again further up moves there', () {
    stack.show(listScreen());
    stack.open(pairing, from: stack.live!);
    stack.openSession('s1');
    stack.open(pairing, from: s1);
    expect(shown(), [list, s1, pairing]);
  });
}
