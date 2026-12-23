import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const worktrees = WorktreesRoute();
const pairing = PairingRoute();

final approvals = approvalsScreen();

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
    stack.show(approvals);
    expect(shown(), [ScreenViewSessionList, ScreenViewApprovals]);
    stack.show(listScreen());
    expect(shown(), [ScreenViewSessionList]);
  });

  test("Rust's screens replace each other where no list is under them", () {
    stack.show(sessionScreen());
    stack.show(approvals);
    expect(shown(), [ScreenViewApprovals]);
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
    stack.show(approvals);
    expect(shown(), [ScreenViewSessionList, worktrees, ScreenViewApprovals]);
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

  test('a page opened again further up moves there', () {
    stack.show(listScreen());
    stack.open(pairing, from: stack.live!);
    stack.show(sessionScreen());
    stack.open(pairing, from: stack.live!);
    expect(shown(), [ScreenViewSessionList, ScreenViewSession, pairing]);
  });
}
