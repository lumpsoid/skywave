import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/boot/startup_page.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_page.dart';
import 'package:skywave_gui/link/link_repair.dart';
import 'package:skywave_gui/pairing/pairing_page.dart';
import 'package:skywave_gui/pairing/qr_scan.dart';
import 'package:skywave_gui/screen/repair_page.dart';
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
import 'package:skywave_gui/workdir/opening.dart';
import 'package:skywave_gui/workdir/workdir_files.dart';
import 'package:skywave_gui/workdir/workdir_page.dart';
import 'package:skywave_gui/worktrees/worktrees_page.dart';

/// The booted app: the link page's banner over a navigator with the pages of
/// [RouteStack]. A session is a route of Dart's, and a subagent's view a
/// route of its own, over its session's.
/// System back goes back on the page on top, which closes it unless the page
/// has somewhere to go back to inside. On the bottom page (the session list,
/// or pairing on a device never paired) it leaves the app, but on the list
/// goes to its active tab first.
class ScreenNavigator extends StatelessWidget {
  const ScreenNavigator({
    required this.routes,
    required this.channels,
    super.key,
  });

  /// The pages of the app.
  final RouteStack routes;

  /// Each page's channel.
  final PageChannels channels;

  @override
  Widget build(BuildContext context) {
    return LinkPage(
      channel: channels.link,
      onApprovals: () =>
          routes.open(const ApprovalsRoute(), from: routes.routes.last),
      onOpenSession: _openSession,
      builder: (context, link, repair) => ListenableBuilder(
        listenable: Listenable.merge([routes, repair.notice]),
        builder: (context, _) {
          final pages = routes.routes;
          if (!routes.started) return const StartupPage();
          // The notice covers every page but pairing; they come back after it.
          // Back on it is back on the bottom page.
          final notice = pages.last is PairingRoute
              ? null
              : repair.notice.value;
          final top = notice != null ? pages.first : pages.last;
          final bottom = top == pages.first;
          return PopScope(
            canPop: bottom && !routes.goesBackInside(top),
            onPopInvokedWithResult: (didPop, _) {
              if (!didPop) routes.back(top);
            },
            child: Navigator(
              pages: [
                if (notice != null)
                  MaterialPage<void>(
                    key: const ValueKey('repair'),
                    child: _repairPage(notice, repair, over: pages.last),
                  )
                else
                  for (final (at, route) in pages.indexed)
                    ..._pages(link, at, route, top: at == pages.length - 1),
              ],
              onDidRemovePage: (_) {},
            ),
          );
        },
      ),
    );
  }

  /// Shows [sessionId], wherever it is asked for (`RouteStack.openSession`).
  void _openSession(String sessionId) => routes.openSession(sessionId);

  /// Shows the session of [hit], at the item it names with the matches of
  /// [query] marked.
  void _openHit(SearchHitRow hit, String query) {
    if (hit.at case final at?) {
      routes.openHit(hit.sessionId, SessionHit(at: at, query: query));
    } else {
      _openSession(hit.sessionId);
    }
  }

  Widget _repairPage(
    RepairNoticeView notice,
    LinkRepair repair, {
    required AppRoute over,
  }) => RepairPage(
    notice: notice,
    onRepair: () => routes.open(const PairingRoute(), from: over),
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
    void close() => routes.close(route);
    switch (route) {
      case SessionListRoute():
        return [
          MaterialPage(
            key: ValueKey((at, SessionListRoute)),
            child: SessionListPage(
              link: link,
              channel: channels.sessions,
              onBackInside: (back, {required active}) =>
                  routes.setBackInside(route, back, active: active),
              onTop: top,
              onOpenSession: _openSession,
              onSearch: () => routes.open(const SearchRoute(), from: route),
              onSettings: () => routes.open(const SettingsRoute(), from: route),
              onWorktrees: () =>
                  routes.open(const WorktreesRoute(), from: route),
            ),
          ),
        ];
      case SessionRoute(:final sessionId):
        return [
          MaterialPage(
            key: ValueKey((at, route)),
            child: _sessionPage(
              link,
              route,
              sessionId,
              top: top,
              subagent: null,
              onBack: close,
            ),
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
              sessionId,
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
              onSent: () => routes.drop(route),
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
              // The bottom page of a device never paired has no back.
              onBack: at == 0 ? null : close,
              onPaired: routes.paired,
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
                  routes.open(const NotificationsRoute(), from: route),
              onRepair: () => routes.open(const PairingRoute(), from: route),
              onServerAddresses: () =>
                  routes.open(const ServerAddressesRoute(), from: route),
              onStorage: () => routes.open(const StorageRoute(), from: route),
              onUsage: () => routes.open(const UsageRoute(), from: route),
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
              onOpenSession: _openSession,
              onCrop: (target) => routes.open(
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
                  routes.open(const UsageLimitsRoute(), from: route),
            ),
          ),
        ];
      case WorkdirRoute(:final sessionId):
        return [
          MaterialPage(
            key: ValueKey((at, route)),
            child: WorkdirPage(
              channel: channels.workdir,
              text: channels.workdirText,
              link: link,
              sessionId: sessionId,
              onBack: () => routes.back(route),
              onBackInside: (back, {required active}) =>
                  routes.setBackInside(route, back, active: active),
              files: platformWorkdirFiles,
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
              onOpenSession: _openSession,
            ),
          ),
        ];
    }
  }

  /// The page of [sessionId], on [route]: the session's own, or with
  /// [subagent] that subagent's.
  Widget _sessionPage(
    AppBarLink link,
    AppRoute route,
    String sessionId, {
    required bool top,
    required String? subagent,
    required VoidCallback onBack,
  }) {
    return SessionPage(
      channel: channels.session,
      timeline: channels.timeline,
      onTop: top,
      link: link,
      sessionId: sessionId,
      subagent: subagent,
      hit: subagent == null ? routes.hitFor(sessionId) : null,
      onHitTaken: routes.takeHit,
      onBack: onBack,
      onGone: () => routes.dropSession(sessionId),
      onOpenSession: _openSession,
      onSubagent: (call) =>
          routes.open(SubagentRoute(sessionId, call), from: route),
      onSearch: () =>
          routes.open(SearchRoute(sessionId: sessionId), from: route),
      onDetails: () => routes.open(SessionInfoRoute(sessionId), from: route),
      onWorkdir: () => routes.open(WorkdirRoute(sessionId), from: route),
      onCrop: (target) => routes.open(
        CropRoute(target.blobId, target.title, sessionId: sessionId),
        from: route,
      ),
      openText: platformOpenTextFile,
    );
  }
}
