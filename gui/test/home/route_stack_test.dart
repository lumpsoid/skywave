import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

const worktrees = WorktreesRoute();
const pairing = PairingRoute();
const info = SessionInfoRoute('s1');
const approvals = ApprovalsRoute();
const search = SearchRoute(sessionId: 's1');
const s1 = SessionRoute('s1');
const s2 = SessionRoute('s2');
const list = SessionListRoute();

void main() {
  late RouteStack stack;

  setUp(() => stack = RouteStack());

  List<AppRoute> shown() => stack.routes;

  /// A paired device booted.
  void startOnList() => stack.start(StartPageView.sessionList);

  /// Opens the worktrees page over the active list.
  void openWorktrees() {
    startOnList();
    stack.open(worktrees, from: list);
    expect(shown(), [list, worktrees]);
  }

  test("a session gone takes its pages, and no other's", () {
    startOnList();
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

  test('is empty and not started before the boot', () {
    expect(stack.routes, isEmpty);
    expect(stack.started, isFalse);
  });

  test('a device never paired starts on pairing, and the list takes its '
      'place once paired', () {
    stack.start(StartPageView.pairing);
    expect(shown(), [pairing]);
    expect(stack.started, isTrue);
    stack.paired();
    expect(shown(), [list]);
  });

  test('a boot that finds the device paired since puts the list in place of '
      'pairing', () {
    stack.start(StartPageView.pairing);
    startOnList();
    expect(shown(), [list]);
  });

  test('back on the bottom page closes nothing', () {
    stack.start(StartPageView.pairing);
    stack.back(pairing);
    expect(shown(), [pairing]);
  });

  test('back inside the bottom page is told once it changes; elsewhere it '
      'is not', () async {
    startOnList();
    var told = 0;
    stack.addListener(() => told++);
    void back() {}
    stack.setBackInside(list, back, active: true);
    expect(stack.goesBackInside(list), isTrue);
    expect(told, 0, reason: 'told after the call');
    await Future<void>.delayed(Duration.zero);
    expect(told, 1);
    stack.setBackInside(list, back, active: true);
    await Future<void>.delayed(Duration.zero);
    expect(told, 1, reason: 'no change');
    stack.setBackInside(list, back, active: false);
    await Future<void>.delayed(Duration.zero);
    expect((told, stack.goesBackInside(list)), (2, false));

    stack.openSession('s1');
    told = 0;
    stack.setBackInside(s1, back, active: true);
    await Future<void>.delayed(Duration.zero);
    expect(told, 0);
  });

  test('a boot again keeps the stack as it is', () {
    openWorktrees();
    stack.openSession('s1');
    var told = 0;
    stack.addListener(() => told++);
    startOnList();
    expect(shown(), [list, worktrees, s1]);
    expect(told, 0);
  });

  test('a page opens only from the page on top', () {
    openWorktrees();
    const drawn = list;
    // A second tap on the list's button.
    stack.open(worktrees, from: drawn);
    expect(shown(), [list, worktrees]);

    // A tap on a list a session has covered since.
    stack.close(worktrees);
    stack.openSession('s1');
    stack.open(worktrees, from: drawn);
    expect(shown(), [list, s1]);
  });

  test('closes only the page on top, never the bottom one', () {
    openWorktrees();
    stack.openSession('s1');
    stack.close(worktrees);
    stack.close(list);
    expect(shown(), [list, worktrees, s1]);

    stack.close(s1);
    stack.close(worktrees);
    stack.close(worktrees);
    stack.close(list);
    expect(shown(), [list]);
  });

  test('drops nothing that is not open, nor the bottom page', () {
    openWorktrees();
    stack.drop(pairing);
    stack.drop(list);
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

    test('opened before the boot goes over the list', () {
      // A notification tapped as the app starts.
      stack.openSession('s1');
      expect(stack.started, isFalse);
      startOnList();
      expect(shown(), [list, s1]);
    });

    test('opened before a boot on pairing goes', () {
      stack.openSession('s1');
      stack.start(StartPageView.pairing);
      expect(shown(), [pairing]);
    });

    test('stays over a pairing page that goes once paired', () {
      // As a notification tap leaves it.
      startOnList();
      stack.open(pairing, from: list);
      stack.openSession('s1');
      expect(shown(), [list, pairing, s1]);
      stack.paired();
      expect(shown(), [list, s1]);
    });
  });

  group('a page over a session', () {
    var told = 0;

    setUp(() {
      startOnList();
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

    test('stays through a boot again', () {
      startOnList();
      expect(shown(), [list, s1, info]);
    });
  });

  group('the search over a session', () {
    setUp(() {
      startOnList();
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
      startOnList();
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
      startOnList();
      stack.openSession('s1');
      stack.open(crop, from: s1);
      expect(shown(), [list, s1, crop]);
      stack.openSession('s2');
      expect(shown(), [list, s2]);
    });

    test('over storage stays when a session is opened', () {
      const storage = StorageRoute();
      const crop = CropRoute('b1', 'make');
      startOnList();
      stack.open(storage, from: list);
      stack.open(crop, from: storage);
      stack.openSession('s2');
      expect(shown(), [list, storage, crop, s2]);
    });
  });

  test('a page opened again further up moves there', () {
    startOnList();
    stack.open(pairing, from: list);
    stack.openSession('s1');
    stack.open(pairing, from: s1);
    expect(shown(), [list, s1, pairing]);
  });
}
