import 'package:flutter_test/flutter_test.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

import '../fakes.dart';

const worktrees = WorktreesRoute();
const pairing = PairingRoute();

ScreenUpdate archivedScreen() {
  final list = listScreen();
  return list.copyWith(
    screen: (list.screen as ScreenViewSessionList).copyWith(
      kind: ListKindView.archived,
    ),
    canGoBack: true,
  );
}

const approvals = ScreenUpdate(
  screen: ScreenViewApprovals(items: []),
  canGoBack: true,
);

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

  test("Rust's screens replace each other", () {
    stack.show(listScreen());
    stack.show(sessionScreen());
    expect(shown(), [ScreenViewSession]);
    stack.show(listScreen());
    expect(shown(), [ScreenViewSessionList]);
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

  test('another list is another screen', () {
    stack.show(archivedScreen());
    stack.open(worktrees, from: stack.live!);
    stack.show(sessionScreen());
    stack.show(archivedScreen());
    expect(shown(), [ScreenViewSessionList, worktrees]);

    // The active list is where back ends: nothing stays under it.
    stack.show(listScreen());
    expect(shown(), [ScreenViewSessionList]);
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
    expect(shown(), [ScreenViewSession]);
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
