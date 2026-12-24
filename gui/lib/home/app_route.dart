import 'package:skywave_gui/screen/screen_kind.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// One entry of the `RouteStack`. A page that shows one item carries its id,
/// never its data, and defines equality by it.
sealed class AppRoute {
  const AppRoute();
}

/// A screen Rust still navigates to: the pages that have not moved to a
/// channel of their own (D72). Holds what Rust last sent for it.
final class CoreRoute extends AppRoute {
  const CoreRoute(this.update);

  final ScreenUpdate update;

  /// What tells this screen from another one of Rust's. The same place sent
  /// again is an update of the same page.
  Object get place => switch (update.screen) {
    ScreenViewSession(:final session) => (
      ScreenKind.session,
      session.sessionId,
    ),
    final screen => (screen.kind, null),
  };

  /// The session shown, if this is a session's screen.
  String? get sessionId => switch (update.screen) {
    ScreenViewSession(:final session) => session.sessionId,
    _ => null,
  };

  /// The session list, which stays under what Rust opens over it.
  bool get isList => update.screen is ScreenViewSessionList;
}

/// Every waiting approval, over the page its bell was tapped on. It is of no
/// session, so it stays under one opened from it.
final class ApprovalsRoute extends AppRoute {
  const ApprovalsRoute();
}

/// Which lines of an output to keep, over the session or the storage page it
/// was opened from.
final class CropRoute extends AppRoute {
  const CropRoute(this.blobId, this.title, {this.sessionId});

  final String blobId;

  /// What the page it was opened from calls the output.
  final String title;

  /// The session it lies over; null over the storage page.
  final String? sessionId;

  @override
  bool operator ==(Object other) =>
      other is CropRoute && other.blobId == blobId;

  @override
  int get hashCode => Object.hash(CropRoute, blobId);
}

/// Settings' notification switches, over Settings.
final class NotificationsRoute extends AppRoute {
  const NotificationsRoute();
}

/// The pairing page of a paired device, over the page it was opened from. A
/// device never paired shows it as Rust's `ScreenViewUnpaired` instead.
final class PairingRoute extends AppRoute {
  const PairingRoute();
}

/// The search, over the session list or the session it was opened from. It is
/// of no session, so it stays under one opened from it. All are equal: one
/// controller serves one page.
final class SearchRoute extends AppRoute {
  const SearchRoute({this.sessionId});

  /// The one session to search at first; null for every session.
  final String? sessionId;

  @override
  bool operator ==(Object other) => other is SearchRoute;

  @override
  int get hashCode => (SearchRoute).hashCode;
}

/// The paired server's addresses, over Settings.
final class ServerAddressesRoute extends AppRoute {
  const ServerAddressesRoute();
}

/// A session's info page, over that session.
final class SessionInfoRoute extends AppRoute {
  const SessionInfoRoute(this.sessionId);

  final String sessionId;

  @override
  bool operator ==(Object other) =>
      other is SessionInfoRoute && other.sessionId == sessionId;

  @override
  int get hashCode => Object.hash(SessionInfoRoute, sessionId);
}

/// Settings, over the session list.
final class SettingsRoute extends AppRoute {
  const SettingsRoute();
}

/// What the server and this device keep on disk, over Settings.
final class StorageRoute extends AppRoute {
  const StorageRoute();
}

/// The own steps of the subagent that the `Agent` call [call] of
/// [sessionId] started, over that session's page or the subagent it runs
/// under. Its page shares the session page's channel, and opens it on the
/// subagent.
final class SubagentRoute extends AppRoute {
  const SubagentRoute(this.sessionId, this.call);

  final String sessionId;
  final String call;

  @override
  bool operator ==(Object other) =>
      other is SubagentRoute &&
      other.sessionId == sessionId &&
      other.call == call;

  @override
  int get hashCode => Object.hash(SubagentRoute, sessionId, call);
}

/// The usage limits, over the usage page.
final class UsageLimitsRoute extends AppRoute {
  const UsageLimitsRoute();
}

/// Cost and tokens across sessions, over Settings.
final class UsageRoute extends AppRoute {
  const UsageRoute();
}

/// A session's workdir, over that session.
final class WorkdirRoute extends AppRoute {
  const WorkdirRoute(this.sessionId);

  final String sessionId;

  @override
  bool operator ==(Object other) =>
      other is WorkdirRoute && other.sessionId == sessionId;

  @override
  int get hashCode => Object.hash(WorkdirRoute, sessionId);
}

/// The worktrees page, over the session list.
final class WorktreesRoute extends AppRoute {
  const WorktreesRoute();
}
