import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_banner.dart';
import 'package:skywave_gui/link/link_repair.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

typedef LinkChannel = PageChannel<LinkShown, LinkIntent>;

/// The link page: the banner over every other page, the app-wide shortcuts,
/// and what [builder] gets: the link each app bar shows, and the re-pair
/// notice. On screen for as long as the booted app is.
class LinkPage extends StatefulWidget {
  const LinkPage({
    required this.channel,
    required this.onApprovals,
    required this.onOpenSession,
    required this.builder,
    super.key,
  });

  final LinkChannel channel;
  final VoidCallback onApprovals;

  /// Opens the session of the next approval.
  final void Function(String sessionId) onOpenSession;

  /// The pages under the banner. Not built again when the link changes.
  final Widget Function(
    BuildContext context,
    AppBarLink link,
    LinkRepair repair,
  )
  builder;

  @override
  State<LinkPage> createState() => _LinkPageState();
}

class _LinkPageState extends State<LinkPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<LinkShown> _subscription;

  /// The last link Rust sent; null before the answer to `Open`.
  final _link = ValueNotifier<LinkShownLink?>(null);

  /// [_link]'s re-pair notice.
  final _notice = ValueNotifier<RepairNoticeView?>(null);

  /// Why the last intent failed, shown until the user's next one.
  final _failure = ValueNotifier<String?>(null);

  late final _appBar = AppBarLink(
    shown: _link,
    onRetry: _retry,
    onApprovals: () => widget.onApprovals(),
  );

  late final _repair = LinkRepair(
    notice: _notice,
    onRetry: _retry,
    onDismiss: (title) => _send(LinkIntentDismissRepair(title: title)),
  );

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  @override
  void dispose() {
    widget.channel.epoch.removeListener(_open);
    widget.channel.send(LinkIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    _link.dispose();
    _notice.dispose();
    _failure.dispose();
    super.dispose();
  }

  void _open() => widget.channel.send(
    LinkIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(LinkShown shown) {
    switch (shown) {
      case LinkShownFailed(:final message):
        _failure.value = message;
      case final LinkShownLink link:
        _link.value = link;
        _notice.value = link.repair;
    }
  }

  void _send(LinkIntent intent) {
    // The page may go while the reset's dialog is open.
    if (!mounted) return;
    _failure.value = null;
    widget.channel.send(intent);
  }

  void _retry() => _send(const LinkIntentRetry());

  void _nextApproval() {
    if (_link.value?.elsewhere case final elsewhere?) {
      widget.onOpenSession(elsewhere.nextSessionId);
    }
  }

  @override
  Widget build(BuildContext context) {
    final changes = Listenable.merge([_link, _failure]);
    return LinkShortcuts(
      onRetry: _retry,
      onNextApproval: _nextApproval,
      child: Column(
        children: [
          ListenableBuilder(
            listenable: changes,
            builder: (context, _) => LinkBanner(
              state: _link.value?.state,
              banner: _link.value?.banner,
              failure: _failure.value,
              onRetry: _retry,
              onReset: () => _send(const LinkIntentResetReplica()),
              onDismissLogin: (warning) =>
                  _send(LinkIntentDismissLogin(warning: warning)),
            ),
          ),
          Expanded(
            // The banner takes the top inset while it shows.
            child: ListenableBuilder(
              listenable: changes,
              builder: (context, child) => MediaQuery.removePadding(
                context: context,
                removeTop:
                    _link.value?.banner != null || _failure.value != null,
                child: child!,
              ),
              child: widget.builder(context, _appBar, _repair),
            ),
          ),
        ],
      ),
    );
  }
}
