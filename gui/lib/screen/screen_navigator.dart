import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/approvals/approvals_page.dart';
import 'package:skywave_gui/boot/startup_page.dart';
import 'package:skywave_gui/crop/crop_page.dart';
import 'package:skywave_gui/holders.dart';
import 'package:skywave_gui/home/page_channels.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/link_banner.dart';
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
import 'package:skywave_gui/workdir/workdir_page.dart';
import 'package:skywave_gui/worktrees/worktrees_page.dart';

/// The booted app: the banner over a navigator whose one page is the
/// screen Rust sent (D18), but in a subagent's view, which is a second
/// page over its session's. System back is `Back` while Rust says it goes
/// somewhere; otherwise it leaves the app.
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
              listenable: Listenable.merge([
                holders.screen,
                holders.notificationsOpen,
                holders.worktreesOpen,
              ]),
              builder: (context, _) {
                final update = holders.screen.screen;
                final kind = holders.screen.kind;
                if (update == null || kind == null) {
                  return const StartupPage();
                }
                final repair = update.repair;
                final covered = repair != null;
                final subagent = covered ? null : _subagentCall(update);
                // Settings' notifications page goes over Settings only, and
                // only while it is open.
                final notifications =
                    covered || !holders.notificationsOpen.value
                    ? null
                    : switch (update.screen) {
                        final ScreenViewSettings screen => screen,
                        _ => null,
                      };
                // The worktrees page goes over the session list, the same way.
                final worktrees =
                    !covered &&
                    holders.worktreesOpen.value &&
                    update.screen is ScreenViewSessionList;
                return PopScope(
                  canPop:
                      !update.canGoBack && notifications == null && !worktrees,
                  onPopInvokedWithResult: (didPop, _) {
                    if (didPop) return;
                    if (notifications != null) {
                      holders.notificationsOpen.value = false;
                    } else if (worktrees) {
                      holders.worktreesOpen.value = false;
                    } else {
                      send.act(const ActionIntentBack());
                    }
                  },
                  child: Navigator(
                    pages: [
                      MaterialPage<void>(
                        key: ValueKey((kind, null, covered)),
                        child: repair != null
                            ? RepairPage(notice: repair, send: send)
                            : _page(
                                update,
                                top:
                                    subagent == null &&
                                    notifications == null &&
                                    !worktrees,
                              ),
                      ),
                      // A subagent's view goes over its session's, which
                      // stays: its composer keeps what was typed in it,
                      // and back pops to it.
                      if (subagent != null)
                        MaterialPage<void>(
                          key: ValueKey((kind, subagent, covered)),
                          child: _page(update, top: true),
                        ),
                      if (notifications != null)
                        MaterialPage<void>(
                          key: ValueKey((kind, 'notifications', covered)),
                          child: NotificationsPage(
                            view: notifications.notifications,
                            send: send,
                            onBack: () =>
                                holders.notificationsOpen.value = false,
                          ),
                        ),
                      if (worktrees)
                        MaterialPage<void>(
                          key: ValueKey((kind, 'worktrees', covered)),
                          child: WorktreesPage(
                            channel: channels.worktrees,
                            send: send,
                            onBack: () => holders.worktreesOpen.value = false,
                            // The page goes once Rust shows the session;
                            // closing it now would flash the list.
                            onOpenSession: (sessionId) => send.act(
                              ActionIntentOpenSession(sessionId: sessionId),
                            ),
                          ),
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

  /// The `Agent` call of the subagent whose view is shown, if one is.
  static String? _subagentCall(ScreenUpdate update) => switch (update.screen) {
    ScreenViewSession(:final session) => session.subagent?.call,
    _ => null,
  };

  /// The page for [update]. One under the [top] page is kept for its
  /// state and sends nothing.
  Widget _page(ScreenUpdate update, {required bool top}) =>
      _pageFor(update, top ? send : _quiet);

  static void _quiet(GuiIntent _) {}

  Widget _pageFor(ScreenUpdate update, SendIntent send) =>
      switch (update.screen) {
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
          onWorktrees: () => holders.worktreesOpen.value = true,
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
          onNotifications: () => holders.notificationsOpen.value = true,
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
