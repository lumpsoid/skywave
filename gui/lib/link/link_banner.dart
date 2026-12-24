import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The banner across the top of every screen, for what the user must act
/// on: the link stopped (Rust's label, on the error colours, with "Retry
/// now" after a protocol mismatch or a changed server certificate, and
/// "Reset local data" after a confirmation once the server lost
/// history), and below it the warnings that the agent is logged out or
/// that its login expires soon (amber, the expiry one dismissible).
/// Nothing otherwise: the link on its way back is the app bar's status
/// line (`LinkTitle`), approvals elsewhere its bell (`ApprovalsButton`).
class LinkBanner extends StatelessWidget {
  const LinkBanner({
    required this.state,
    required this.banner,
    required this.failure,
    required this.onRetry,
    required this.onReset,
    required this.onDismissLogin,
    super.key,
  });

  final LinkState? state;

  /// What Rust says to show; null for nothing.
  final LinkBannerView? banner;

  /// Why the last link intent failed; shown whether there is a banner or not.
  final String? failure;
  final VoidCallback onRetry;

  /// The user confirmed the reset.
  final VoidCallback onReset;
  final void Function(String warning) onDismissLogin;

  @override
  Widget build(BuildContext context) {
    // Slides in and out where the banner has no top inset to hand over: the
    // screen below takes the inset at once, so a phone's status bar would get
    // it twice for the length of the slide.
    final instant =
        MediaQuery.disableAnimationsOf(context) ||
        MediaQuery.paddingOf(context).top > 0;
    return AnimatedSwitcher(
      duration: instant ? Duration.zero : const Duration(milliseconds: 200),
      transitionBuilder: (child, animation) => SizeTransition(
        sizeFactor: animation,
        alignment: Alignment.topCenter,
        child: child,
      ),
      child: banner != null || failure != null
          ? KeyedSubtree(
              key: const ValueKey('link-banner'),
              child: _banner(context),
            )
          : const SizedBox.shrink(key: ValueKey('no-link-banner')),
    );
  }

  Widget _banner(BuildContext context) {
    final stopped = banner?.stoppedLabel;
    final refused = stopped != null || failure != null;
    final loginWarning = banner?.loginLabel;
    final canRetry = banner?.canRetry ?? false;
    final canReset = banner?.canResetReplica ?? false;
    final (:background, :foreground) = SkyColors.of(context)
        .banner(refused: refused);
    final buttonStyle = TextButton.styleFrom(
      foregroundColor: foreground,
      visualDensity: VisualDensity.compact,
    );
    return Material(
      color: background,
      child: SafeArea(
        bottom: false,
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 36),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12),
            child: Row(
              children: [
                Icon(
                  refused ? _icon(state) : Icons.warning_amber,
                  size: 18,
                  color: foreground,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (stopped != null)
                        Text(
                          stopped,
                          key: const Key('link-label'),
                          style: TextStyle(color: foreground),
                          overflow: TextOverflow.ellipsis,
                          maxLines: 2,
                        ),
                      for (final (key, warning) in [
                        ('logged-out-label', banner?.loggedOutLabel),
                        ('login-label', loginWarning),
                        ('link-failure', failure),
                      ])
                        if (warning != null)
                          Text(
                            warning,
                            key: Key(key),
                            style: TextStyle(
                              color: foreground,
                              fontWeight: FontWeight.bold,
                            ),
                            overflow: TextOverflow.ellipsis,
                            maxLines: 2,
                          ),
                    ],
                  ),
                ),
                // Side by side when there is room, stacked on a phone.
                if (canRetry || canReset)
                  Flexible(
                    child: OverflowBar(
                      alignment: MainAxisAlignment.end,
                      overflowAlignment: OverflowBarAlignment.end,
                      children: [
                        if (canReset)
                          TextButton(
                            style: buttonStyle,
                            onPressed: () => _confirmReset(context),
                            child: const Text('Reset local data'),
                          ),
                        if (canRetry)
                          TextButton(
                            style: buttonStyle,
                            onPressed: onRetry,
                            child: const Text('Retry now'),
                          ),
                      ],
                    ),
                  ),
                if (loginWarning != null)
                  IconButton(
                    key: const Key('login-dismiss'),
                    tooltip: 'Dismiss until tomorrow',
                    visualDensity: VisualDensity.compact,
                    color: foreground,
                    onPressed: () => onDismissLogin(loginWarning),
                    icon: const Icon(Icons.close, size: 18),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  /// Asks before `ResetReplica`: this device's copy is all that is left of
  /// what the server lost, and queued sends go with it.
  Future<void> _confirmReset(BuildContext context) async {
    final reset = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Reset local data?'),
        content: const Text(
          'The server lost history this device still shows. Resetting '
          'replaces this device\'s copy, and anything still queued, with '
          'the server\'s log. Drafts and settings stay.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Reset'),
          ),
        ],
      ),
    );
    if (reset ?? false) onReset();
  }

  /// The banner's icon for a link that stopped.
  static IconData _icon(LinkState? state) => switch (state) {
    LinkState.historyLost => Icons.history_toggle_off,
    LinkState.unpaired ||
    LinkState.connecting ||
    LinkState.online ||
    LinkState.catchingUp ||
    LinkState.reconnecting ||
    LinkState.repairNeeded ||
    LinkState.protocolMismatch ||
    null => Icons.block,
  };
}

/// Desktop shortcuts that work on every screen, as in the TUI: Ctrl+R
/// retries the link now, Ctrl+G opens the next approval elsewhere. Both
/// are ignored when they do not apply. In the shell composer Ctrl+R opens
/// the history picker instead (D53). Escape is system back (ScreenNavigator's
/// PopScope), but never leaves the app.
class LinkShortcuts extends StatelessWidget {
  const LinkShortcuts({
    required this.onRetry,
    required this.onNextApproval,
    required this.child,
    super.key,
  });

  final VoidCallback onRetry;
  final VoidCallback onNextApproval;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.keyR, control: true): onRetry,
        const SingleActivator(LogicalKeyboardKey.keyG, control: true):
            onNextApproval,
        const SingleActivator(
          LogicalKeyboardKey.escape,
          includeRepeats: false,
        ): () =>
            unawaited(Navigator.maybePop(context)),
      },
      child: Focus(autofocus: true, child: child),
    );
  }
}
