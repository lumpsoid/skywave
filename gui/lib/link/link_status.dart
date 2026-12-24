import 'dart:math';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// An app bar's title, with the link's status line under it while the
/// link is on its way back (Rust's `statusLabel`: `Connecting…`,
/// `Syncing · 4/9`, `Offline · server unreachable`) in place of the
/// page's own [subtitle]. The line fits the toolbar ([toolbarHeight]), so
/// nothing below moves when it comes and goes. While offline a tap on it
/// says the link in full, with Retry now, unless [offersRetry] is off.
class LinkTitle extends StatelessWidget {
  const LinkTitle({
    required this.title,
    required this.link,
    this.subtitle,
    this.offersRetry = true,
    super.key,
  });

  final Widget title;
  final Widget? subtitle;
  final AppBarLink link;

  /// A tap on the status line offers Retry now. Off on a page with a
  /// Retry of its own (the session page's Now strip), so Retry has one
  /// home there.
  final bool offersRetry;

  /// The toolbar's height for a [LinkTitle] in the theme's app bar title
  /// style: the standard one, or taller when the text scale makes the
  /// title and the status line with a margin (8) need more. The same with
  /// or without the status line.
  static double toolbarHeight(BuildContext context) {
    final theme = Theme.of(context);
    final title =
        theme.appBarTheme.titleTextStyle ?? theme.textTheme.titleLarge!;
    return heightFor(context, title);
  }

  /// [toolbarHeight] for a title in [titleStyle].
  static double heightFor(BuildContext context, TextStyle titleStyle) {
    final lines =
        lineHeightOf(context, titleStyle) +
        lineHeightOf(context, Theme.of(context).textTheme.labelMedium!);
    return max(kToolbarHeight, (lines + 8).ceilToDouble());
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: link.shown,
      builder: (context, _) {
        final shown = link.shown.value;
        return _column(switch (shown?.statusLabel) {
          final status? => _Status(
            state: shown!.state,
            status: status,
            onTap: offersRetry && shown.canRetry
                ? () => _showLink(context, link)
                : null,
          ),
          null => subtitle,
        });
      },
    );
  }

  Widget _column(Widget? under) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    mainAxisSize: MainAxisSize.min,
    children: [title, ?under],
  );

  /// The link in full and Retry now, for a status line cut short.
  static void _showLink(BuildContext context, AppBarLink link) {
    showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      builder: (context) => SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(24, 0, 24, 16),
          child: ListenableBuilder(
            listenable: link.shown,
            builder: (context, _) {
              final shown = link.shown.value;
              return Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    shown?.statusLabel ?? shown?.connectionLabel ?? '',
                    key: const Key('link-status-full'),
                    style: Theme.of(context).textTheme.bodyLarge,
                  ),
                  const SizedBox(height: 16),
                  Align(
                    alignment: Alignment.centerRight,
                    child: FilledButton.icon(
                      icon: const Icon(Icons.refresh),
                      label: const Text('Retry now'),
                      onPressed: (shown?.canRetry ?? false)
                          ? () {
                              link.onRetry();
                              Navigator.pop(context);
                            }
                          : null,
                    ),
                  ),
                ],
              );
            },
          ),
        ),
      ),
    );
  }
}

/// The status line: the state's icon and Rust's label, amber while
/// offline, muted while connecting or syncing.
class _Status extends StatelessWidget {
  const _Status({required this.state, required this.status, this.onTap});

  final LinkState state;
  final String status;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = SkyColors.of(context);
    final offline = state == LinkState.reconnecting;
    final color = offline ? colors.warning : colors.muted;
    final style = Theme.of(context).textTheme.labelMedium
        ?.copyWith(color: color);
    final line = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(
          offline ? Icons.cloud_off : Icons.cloud_sync,
          size: (style?.fontSize ?? 12) + 2,
          color: color,
        ),
        const SizedBox(width: 4),
        Flexible(
          child: Text(
            status,
            key: const Key('link-status'),
            style: style,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
        ),
      ],
    );
    return onTap == null
        ? line
        : InkWell(
            onTap: onTap,
            borderRadius: BorderRadius.circular(4),
            child: line,
          );
  }
}

/// A 2 dp line along the bottom of an app bar while the link connects or
/// syncs, for its `flexibleSpace`: it takes no room.
class LinkProgress extends StatelessWidget {
  const LinkProgress({required this.link, super.key});

  final AppBarLink link;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: link.shown,
      builder: (context, _) {
        final busy = switch (link.shown.value?.state) {
          LinkState.connecting || LinkState.catchingUp => true,
          LinkState.unpaired ||
          LinkState.online ||
          LinkState.reconnecting ||
          LinkState.repairNeeded ||
          LinkState.protocolMismatch ||
          LinkState.historyLost ||
          null => false,
        };
        if (!busy) return const SizedBox.shrink();
        return const Align(
          alignment: Alignment.bottomCenter,
          child: LinearProgressIndicator(
            key: Key('link-progress'),
            minHeight: 2,
            backgroundColor: Colors.transparent,
          ),
        );
      },
    );
  }
}

/// The approvals waiting in other sessions, for an app bar's actions: a
/// badged bell whose tap opens the approvals page, which answers them all;
/// Ctrl+G opens the next one instead. Nothing while none waits.
class ApprovalsButton extends StatelessWidget {
  const ApprovalsButton({required this.link, super.key});

  final AppBarLink link;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: link.shown,
      builder: (context, _) {
        final elsewhere = link.shown.value?.elsewhere;
        if (elsewhere == null) return const SizedBox.shrink();
        final colors = SkyColors.of(context);
        return IconButton(
          key: const Key('approvals-elsewhere'),
          tooltip: '${elsewhere.label} · see them all (Ctrl+G opens the next)',
          onPressed: link.onApprovals,
          icon: Badge.count(
            count: elsewhere.count,
            backgroundColor: colors.warning,
            textColor: Theme.of(context).colorScheme.surface,
            child: Icon(Icons.notification_important, color: colors.warning),
          ),
        );
      },
    );
  }
}
