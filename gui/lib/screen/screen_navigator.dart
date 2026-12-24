import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/boot/startup_page.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/holders.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_page.dart';
import 'package:skywave_gui/link/link_repair.dart';
import 'package:skywave_gui/pairing/pairing_page.dart';
import 'package:skywave_gui/pairing/qr_scan.dart';
import 'package:skywave_gui/screen/repair_page.dart';
import 'package:skywave_gui/screen/screen_kind.dart';
import 'package:skywave_gui/search/search_page.dart';
import 'package:skywave_gui/session/session_page.dart';
import 'package:skywave_gui/session/info_page.dart';
import 'package:skywave_gui/sessions/session_list_page.dart';
import 'package:skywave_gui/settings/notifications_page.dart';
import 'package:skywave_gui/settings/server_addresses_page.dart';
import 'package:skywave_gui/settings/settings_page.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/storage/storage_page.dart';
import 'package:skywave_gui/usage/limits_page.dart';
import 'package:skywave_gui/usage/usage_page.dart';
import 'package:skywave_gui/workdir/workdir_page.dart';
import 'package:skywave_gui/worktrees/worktrees_page.dart';

/// The booted app: the link page's banner over a navigator with the pages of
/// [RouteStack]. A subagent's view is a route of its own, over its session's.
/// System back goes back on a page Dart opened, which closes it unless the page
/// has somewhere to go back to inside, and on the session list goes to its
/// active tab first; on a screen of Rust's it is `Back` while Rust says it
/// goes somewhere, and otherwise leaves the app.
class ScreenNavigator extends StatelessWidget {
  const ScreenNavigator({
    required this.holders,
    required this.channels,
    required this.send,
    super.key,
  });

  final Holders holders;

  /// The channels of the pages that left [holders].
  final PageChannels channels;
  final SendIntent send;

  @override
  Widget build(BuildContext context) {
    return LinkPage(
      channel: channels.link,
      onApprovals: () => holders.routes.open(
        const ApprovalsRoute(),
        from: holders.routes.routes.last,
      ),
      onOpenSession: _openSession,
      builder: (context, link, repair) => ListenableBuilder(
        listenable: Listenable.merge([holders.routes, repair.notice]),
        builder: (context, _) {
          final routes = holders.routes.routes;
          final live = holders.routes.live;
          if (live == null) return const StartupPage();
          // The notice covers every page but pairing; they come back after it.
          final notice = routes.last is PairingRoute
              ? null
              : repair.notice.value;
          final top = notice != null ? live : routes.last;
          final otherTab =
              top is CoreRoute &&
              top.isList &&
              holders.routes.sessions != ListKindView.active;
          return PopScope(
            canPop: top is CoreRoute && !top.update.canGoBack && !otherTab,
            onPopInvokedWithResult: (didPop, _) {
              if (didPop) return;
              if (otherTab) {
                holders.routes.sessions = ListKindView.active;
              } else if (top is CoreRoute) {
                send.act(const ActionIntentBack());
              } else {
                holders.routes.back(top);
              }
            },
            child: Navigator(
              pages: [
                if (notice != null)
                  MaterialPage<void>(
                    key: const ValueKey('repair'),
                    child: _repairPage(notice, repair, over: routes.last),
                  )
                else
                  for (final (at, route) in routes.indexed)
                    ..._pages(link, at, route, top: at == routes.length - 1),
              ],
              onDidRemovePage: (_) {},
            ),
          );
        },
      ),
    );
  }

  /// Shows [sessionId], wherever it is asked for. Rust opens it, over whatever
  /// is on top; if it is on it already, what Dart opened over it goes.
  void _openSession(String sessionId) {
    holders.routes.uncover(sessionId);
    send.act(ActionIntentOpenSession(sessionId: sessionId));
  }

  /// Shows the session of [hit], at the item it names with the matches of
  /// [query] marked.
  void _openHit(SearchHitRow hit, String query) {
    if (hit.at case final at?) {
      holders.routes.openHit(hit.sessionId, SessionHit(at: at, query: query));
    } else {
      holders.routes.uncover(hit.sessionId);
    }
    send(GuiIntentOpenHit(sessionId: hit.sessionId, at: hit.at, query: query));
  }

  Widget _repairPage(
    RepairNoticeView notice,
    LinkRepair repair, {
    required AppRoute over,
  }) => RepairPage(
    notice: notice,
    onRepair: () => holders.routes.open(const PairingRoute(), from: over),
    onRetry: repair.onRetry,
    onDismiss: () => repair.onDismiss(notice.title),
  );

  /// The pages of [route], the entry [at] of the stack.
  List<Page<void>> _pages(
    AppBarLink link,
    int at,
    AppRoute route, {
    required bool top,
  }) {
    void close() => holders.routes.close(route);
    switch (route) {
      case CoreRoute(:final update):
        return [
          MaterialPage(
            key: ValueKey((at, update.screen.kind)),
            child: _page(link, route, top: top),
          ),
        ];
      case SubagentRoute(:final sessionId, :final call):
        // Over its session's page, which stays: its composer keeps what was
        // typed in it, and back pops to it.
        return [
          MaterialPage(
            key: ValueKey((at, route)),
            child: _sessionPage(
              link,
              route,
              SessionScreen(sessionId: sessionId),
              top ? send : _quiet,
              top: top,
              subagent: call,
              onBack: close,
            ),
          ),
        ];
      case ApprovalsRoute():
        return [
          MaterialPage(
            key: ValueKey((at, ApprovalsRoute)),
            child: ApprovalsPage(
              channel: channels.approvals,
              link: link,
              onBack: close,
              onOpenSession: _openSession,
            ),
          ),
        ];
      case CropRoute(:final blobId, :final title):
        return [
          MaterialPage(
            key: ValueKey((at, route)),
            child: CropPage(
              channel: channels.crop,
              link: link,
              blobId: blobId,
              title: title,
              onBack: close,
              onSent: () => holders.routes.drop(route),
            ),
          ),
        ];
      case NotificationsRoute():
        return [
          MaterialPage(
            key: ValueKey((at, NotificationsRoute)),
            child: NotificationsPage(
              channel: channels.notifications,
              onBack: close,
            ),
          ),
        ];
      case PairingRoute():
        return [
          MaterialPage(
            key: ValueKey((at, PairingRoute)),
            child: PairingPage(
              link: link,
              channel: channels.pairing,
              onBack: close,
              onPaired: () => holders.routes.drop(route),
              scan: platformScanQr,
            ),
          ),
        ];
      case SearchRoute(:final sessionId):
        return [
          MaterialPage(
            // Not its place in the stack, which changes when a hit opens
            // another session than the one under it: what was typed stays.
            key: ValueKey((SearchRoute, sessionId)),
            child: SearchPage(
              channel: channels.search,
              link: link,
              sessionId: sessionId,
              onTop: top,
              onBack: close,
              onOpenHit: _openHit,
            ),
          ),
        ];
      case ServerAddressesRoute():
        return [
          MaterialPage(
            key: ValueKey((at, ServerAddressesRoute)),
            child: ServerAddressesPage(
              channel: channels.serverAddresses,
              link: link,
              onBack: close,
            ),
          ),
        ];
      case SessionInfoRoute(:final sessionId):
        return [
          MaterialPage(
            key: ValueKey((at, route)),
            child: InfoPage(
              channel: channels.sessionInfo,
              link: link,
              sessionId: sessionId,
              onBack: close,
            ),
          ),
        ];
      case SettingsRoute():
        return [
          MaterialPage(
            key: ValueKey((at, SettingsRoute)),
            child: SettingsPage(
              channel: channels.settings,
              link: link,
              onBack: close,
              onNotifications: () =>
                  holders.routes.open(const NotificationsRoute(), from: route),
              onRepair: () =>
                  holders.routes.open(const PairingRoute(), from: route),
              onServerAddresses: () => holders.routes.open(
                const ServerAddressesRoute(),
                from: route,
              ),
              onStorage: () =>
                  holders.routes.open(const StorageRoute(), from: route),
              onUsage: () =>
                  holders.routes.open(const UsageRoute(), from: route),
            ),
          ),
        ];
      case StorageRoute():
        return [
          MaterialPage(
            key: ValueKey((at, StorageRoute)),
            child: StoragePage(
              channel: channels.storage,
              link: link,
              onBack: close,
              // Rust still opens sessions: its screen goes over this page.
              onOpenSession: (sessionId) =>
                  send.act(ActionIntentOpenSession(sessionId: sessionId)),
              onCrop: (target) => holders.routes.open(
                CropRoute(target.blobId, target.title),
                from: route,
              ),
            ),
          ),
        ];
      case UsageLimitsRoute():
        return [
          MaterialPage(
            key: ValueKey((at, UsageLimitsRoute)),
            child: LimitsPage(
              channel: channels.usageLimits,
              link: link,
              onBack: close,
            ),
          ),
        ];
      case UsageRoute():
        return [
          MaterialPage(
            key: ValueKey((at, UsageRoute)),
            child: UsagePage(
              channel: channels.usage,
              link: link,
              onBack: close,
              onLimits: () =>
                  holders.routes.open(const UsageLimitsRoute(), from: route),
            ),
          ),
        ];
      case WorkdirRoute(:final sessionId):
        return [
          MaterialPage(
            key: ValueKey((at, route)),
            child: WorkdirPage(
              channel: channels.workdir,
              link: link,
              sessionId: sessionId,
              onBack: () => holders.routes.back(route),
              onBackInside: (back, {required active}) =>
                  holders.routes.setBackInside(route, back, active: active),
            ),
          ),
        ];
      case WorktreesRoute():
        return [
          MaterialPage(
            key: ValueKey((at, WorktreesRoute)),
            child: WorktreesPage(
              channel: channels.worktrees,
              link: link,
              onBack: close,
              // Rust still opens sessions: its screen goes over this page.
              onOpenSession: (sessionId) =>
                  send.act(ActionIntentOpenSession(sessionId: sessionId)),
            ),
          ),
        ];
    }
  }

  /// The page for a screen of Rust's. One under the [top] page is kept for
  /// its state and sends nothing.
  Widget _page(AppBarLink link, CoreRoute route, {required bool top}) =>
      _pageFor(link, route, top ? send : _quiet, top: top);

  static void _quiet(GuiIntent _) {}

  Widget _pageFor(
    AppBarLink link,
    CoreRoute route,
    SendIntent send, {
    required bool top,
  }) {
    final update = route.update;
    return switch (update.screen) {
      ScreenViewUnpaired() => PairingPage(
        link: link,
        channel: channels.pairing,
        onBack: null,
        // Rust goes to the session list by itself.
        onPaired: () {},
        scan: platformScanQr,
      ),
      ScreenViewSessionList() => SessionListPage(
        link: link,
        channel: channels.sessions,
        list: holders.routes.sessions,
        onList: (list) => holders.routes.sessions = list,
        onTop: top,
        send: send,
        onSearch: () => holders.routes.open(const SearchRoute(), from: route),
        onSettings: () =>
            holders.routes.open(const SettingsRoute(), from: route),
        onWorktrees: () =>
            holders.routes.open(const WorktreesRoute(), from: route),
      ),
      ScreenViewSession(:final session) => _sessionPage(
        link,
        route,
        session,
        send,
        top: top,
        subagent: null,
        onBack: () => send.act(const ActionIntentBack()),
      ),
      _ => const SizedBox.shrink(),
    };
  }

  /// The page of [screen]'s session, on [route]: the session's own, or with
  /// [subagent] that subagent's.
  Widget _sessionPage(
    AppBarLink link,
    AppRoute route,
    SessionScreen screen,
    SendIntent send, {
    required bool top,
    required String? subagent,
    required VoidCallback onBack,
  }) {
    final sessionId = screen.sessionId;
    return SessionPage(
      channel: channels.session,
      onTop: top,
      link: link,
      screen: screen,
      subagent: subagent,
      hit: subagent == null ? holders.routes.hitFor(sessionId) : null,
      onHitTaken: holders.routes.takeHit,
      send: send,
      onBack: onBack,
      onSubagent: (call) =>
          holders.routes.open(SubagentRoute(sessionId, call), from: route),
      onSearch: () =>
          holders.routes.open(SearchRoute(sessionId: sessionId), from: route),
      onDetails: () =>
          holders.routes.open(SessionInfoRoute(sessionId), from: route),
      onWorkdir: () =>
          holders.routes.open(WorkdirRoute(sessionId), from: route),
      onCrop: (target) => holders.routes.open(
        CropRoute(target.blobId, target.title, sessionId: sessionId),
        from: route,
      ),
    );
  }
}
