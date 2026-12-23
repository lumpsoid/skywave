import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/boot/startup_page.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/holders.dart';
import 'package:skywave_gui/home/app_route.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/home/route_stack.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/link_banner.dart';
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

/// The booted app: the banner over a navigator with the pages of
/// [RouteStack]. A subagent's view is one page more, over its session's.
/// System back closes a page Dart opened; on a screen of Rust's it is `Back`
/// while Rust says it goes somewhere, and otherwise leaves the app.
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
    return Column(
      children: [
        LinkBanner(holder: holders.link, send: send),
        Expanded(
          // The banner takes the top inset while it shows.
          child: ListenableBuilder(
            listenable: holders.link,
            builder: (context, child) => MediaQuery.removePadding(
              context: context,
              removeTop: holders.link.bannerShown,
              child: child!,
            ),
            child: ListenableBuilder(
              listenable: holders.routes,
              builder: (context, _) {
                final routes = holders.routes.routes;
                final live = holders.routes.live;
                if (live == null) return const StartupPage();
                // The notice covers every page; they come back after it.
                final repair = live.update.repair;
                final top = repair != null ? live : routes.last;
                return PopScope(
                  canPop: top is CoreRoute && !top.update.canGoBack,
                  onPopInvokedWithResult: (didPop, _) {
                    if (didPop) return;
                    if (top is CoreRoute) {
                      send.act(const ActionIntentBack());
                    } else {
                      holders.routes.close(top);
                    }
                  },
                  child: Navigator(
                    pages: [
                      if (repair != null)
                        MaterialPage<void>(
                          key: const ValueKey('repair'),
                          child: RepairPage(notice: repair, send: send),
                        )
                      else
                        for (final (at, route) in routes.indexed)
                          ..._pages(
                            at,
                            route,
                            under: at == 0 ? null : routes[at - 1],
                            top: at == routes.length - 1,
                          ),
                    ],
                    onDidRemovePage: (_) {},
                  ),
                );
              },
            ),
          ),
        ),
      ],
    );
  }

  /// The pages of [route], the entry [at] of the stack, over [under].
  List<Page<void>> _pages(
    int at,
    AppRoute route, {
    required AppRoute? under,
    required bool top,
  }) {
    void close() => holders.routes.close(route);
    switch (route) {
      case CoreRoute(:final update):
        final kind = update.screen.kind;
        final subagent = _subagentCall(update);
        return [
          MaterialPage(
            key: ValueKey((at, kind, null)),
            child: _page(route, top: top && subagent == null),
          ),
          // A subagent's view goes over its session's, which stays: its
          // composer keeps what was typed in it, and back pops to it.
          if (subagent != null)
            MaterialPage(
              key: ValueKey((at, kind, subagent)),
              child: _page(route, top: top),
            ),
        ];
      case NotificationsRoute():
        // Opened from Settings only, which stays under it.
        return [
          if (under case CoreRoute(
            update: ScreenUpdate(
              screen: ScreenViewSettings(:final notifications),
            ),
          ))
            MaterialPage(
              key: ValueKey((at, NotificationsRoute)),
              child: NotificationsPage(
                view: notifications,
                send: send,
                onBack: close,
              ),
            ),
        ];
      case WorktreesRoute():
        return [
          MaterialPage(
            key: ValueKey((at, WorktreesRoute)),
            child: WorktreesPage(
              channel: channels.worktrees,
              send: send,
              onBack: close,
              // Rust still opens sessions: its screen goes over this page.
              onOpenSession: (sessionId) =>
                  send.act(ActionIntentOpenSession(sessionId: sessionId)),
            ),
          ),
        ];
    }
  }

  /// The `Agent` call of the subagent whose view is shown, if one is.
  static String? _subagentCall(ScreenUpdate update) => switch (update.screen) {
    ScreenViewSession(:final session) => session.subagent?.call,
    _ => null,
  };

  /// The page for a screen of Rust's. One under the [top] page is kept for
  /// its state and sends nothing.
  Widget _page(CoreRoute route, {required bool top}) =>
      _pageFor(route, top ? send : _quiet);

  static void _quiet(GuiIntent _) {}

  Widget _pageFor(CoreRoute route, SendIntent send) {
    final update = route.update;
    return switch (update.screen) {
      final ScreenViewPairing screen => PairingPage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
        scan: platformScanQr,
      ),
      final ScreenViewSessionList screen => SessionListPage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
        onWorktrees: () =>
            holders.routes.open(const WorktreesRoute(), from: route),
      ),
      ScreenViewSession(:final session) => SessionPage(
        screen: session,
        timeline: holders.timeline,
        shell: holders.shell,
        appScreen: holders.appScreen,
        search: holders.search,
        send: send,
      ),
      final ScreenViewSettings screen => SettingsPage(
        screen: screen,
        link: holders.link,
        canGoBack: update.canGoBack,
        send: send,
        onNotifications: () =>
            holders.routes.open(const NotificationsRoute(), from: route),
      ),
      final ScreenViewServerAddresses screen => ServerAddressesPage(
        screen: screen,
        link: holders.link,
        canGoBack: update.canGoBack,
        send: send,
      ),
      final ScreenViewUsage screen => UsagePage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
      ),
      final ScreenViewStorage screen => StoragePage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
      ),
      final ScreenViewApprovals screen => ApprovalsPage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
      ),
      final ScreenViewUsageLimits screen => LimitsPage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
      ),
      final ScreenViewSessionInfo screen => InfoPage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
      ),
      ScreenViewWorkdir(:final workdir) => WorkdirPage(
        screen: workdir,
        text: holders.workdirText,
        canGoBack: update.canGoBack,
        send: send,
      ),
      ScreenViewCrop(:final crop) => CropPage(
        screen: crop,
        lines: holders.cropLines,
        canGoBack: update.canGoBack,
        send: send,
      ),
      final ScreenViewSearch screen => SearchPage(
        screen: screen,
        canGoBack: update.canGoBack,
        send: send,
      ),
      _ => const SizedBox.shrink(),
    };
  }
}
