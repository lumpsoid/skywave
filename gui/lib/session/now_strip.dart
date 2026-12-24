import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The row's height while the agent rests.
const _restHeight = 30.0;

/// The Now strip, one row above the composer: what the agent does right
/// now. The state is its icon alone (its words are the tooltip), then the
/// step itself (the tool muted, its argument in mono, up to two lines),
/// the background count, and Stop: a round button the size of Send.
/// At rest it sinks into the page and shows what the last turn took.
/// When the agent waits on the user the strip becomes the [ask] (an
/// approval or a question), edged in the warning colour as the mockup
/// has it. While the link is down (and nothing is asked) it becomes the
/// queue: the offline icon, this session's queued messages and Retry.
///
/// Static on purpose: no label for the state, no coloured edge while it
/// works, nothing that moves or counts. Offline, a state can last hours.
class NowStripView extends StatelessWidget {
  const NowStripView({
    required this.now,
    required this.onStop,
    required this.onBackground,
    required this.onRetry,
    this.ask,
    super.key,
  });

  /// Null until Rust has said: the row is there, with nothing on it.
  final NowStrip? now;

  /// Stop's tap: the page knows how to interrupt or stop a task.
  final ValueChanged<NowStop> onStop;

  /// The background count's tap: opens the work it counts.
  final VoidCallback onBackground;

  /// Retry's tap while offline: the link tries again now.
  final VoidCallback onRetry;

  /// What the agent waits on the user for, in place of the row.
  final Widget? ask;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    if (ask case final ask?) {
      return Padding(
        key: const Key('now-strip'),
        padding: const EdgeInsets.fromLTRB(10, 6, 10, 0),
        child: Container(
          clipBehavior: Clip.antiAlias,
          decoration: BoxDecoration(
            color: theme.colorScheme.surfaceContainerLow,
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: colors.warning),
          ),
          child: Material(type: MaterialType.transparency, child: ask),
        ),
      );
    }
    final now = this.now;
    if (now == null) {
      return const Padding(
        key: Key('now-strip'),
        padding: EdgeInsets.fromLTRB(10, 6, 10, 0),
        child: SizedBox(height: _restHeight, width: double.infinity),
      );
    }
    if (now.offline case final offline?) {
      return Padding(
        key: const Key('now-strip'),
        padding: const EdgeInsets.fromLTRB(10, 6, 10, 0),
        child: _OfflineRow(offline: offline, onRetry: onRetry),
      );
    }
    final stop = now.stop;
    // Working (something to stop): a raised row; at rest it sinks.
    final raised = stop != null;
    final base = raised
        ? theme.textTheme.bodyMedium!
        : theme.textTheme.labelMedium!.copyWith(color: colors.muted);

    final step = now.step;
    final Widget? middle = step != null
        ? Text.rich(
            TextSpan(
              children: [
                if (step.tool case final tool?) ...[
                  TextSpan(
                    text: tool,
                    style: TextStyle(color: colors.muted),
                  ),
                  const TextSpan(text: ' '),
                  TextSpan(text: step.text, style: monoText),
                ] else
                  TextSpan(text: step.text),
              ],
            ),
            key: const Key('now-step'),
            style: base,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
          )
        : now.usageLabel != null
        ? Text(
            now.usageLabel!,
            key: const Key('now-usage'),
            style: base,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          )
        : null;

    final row = Row(
      children: [
        Tooltip(
          message: now.stateLabel,
          child: AgentStateIcon(
            state: now.state,
            size: 22,
            key: const Key('session-state'),
          ),
        ),
        const SizedBox(width: 10),
        Expanded(child: middle ?? const SizedBox.shrink()),
        if (now.background case final background?) ...[
          const SizedBox(width: 8),
          _BackgroundCount(background: background, onTap: onBackground),
        ],
        if (stop != null) ...[
          const SizedBox(width: 8),
          _StopButton(stop: stop, onPressed: () => onStop(stop)),
        ],
      ],
    );

    return Padding(
      key: const Key('now-strip'),
      padding: const EdgeInsets.fromLTRB(10, 6, 10, 0),
      child: raised
          ? DecoratedBox(
              decoration: BoxDecoration(
                color: theme.colorScheme.surfaceContainerLow,
                borderRadius: BorderRadius.circular(14),
                border: Border.all(color: theme.colorScheme.outlineVariant),
              ),
              child: ConstrainedBox(
                constraints: const BoxConstraints(minHeight: 44),
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(12, 6, 8, 6),
                  child: row,
                ),
              ),
            )
          : ConstrainedBox(
              constraints: const BoxConstraints(minHeight: _restHeight),
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 6),
                child: row,
              ),
            ),
    );
  }
}

/// The strip while offline, raised like a working row: the offline icon
/// (its tooltip says the link), the queued count, and Retry.
class _OfflineRow extends StatelessWidget {
  const _OfflineRow({required this.offline, required this.onRetry});

  final NowOffline offline;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: theme.colorScheme.surfaceContainerLow,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: theme.colorScheme.outlineVariant),
      ),
      child: ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 44),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(12, 2, 4, 2),
          child: Row(
            children: [
              Tooltip(
                message: offline.label,
                child: Icon(
                  Icons.cloud_off,
                  key: const Key('now-offline'),
                  size: 22,
                  color: colors.muted,
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  offline.queuedLabel ?? '',
                  key: const Key('now-queued'),
                  style: theme.textTheme.bodyMedium,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              IconButton(
                key: const Key('now-retry'),
                tooltip: 'Retry the link now',
                onPressed: offline.canRetry ? onRetry : null,
                icon: const Icon(Icons.refresh),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The background count: the tasks icon and their number, as a pill.
class _BackgroundCount extends StatelessWidget {
  const _BackgroundCount({required this.background, required this.onTap});

  final NowBackground background;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Tooltip(
      message: background.label,
      child: Material(
        key: const Key('now-background'),
        color: theme.colorScheme.surfaceContainerHighest,
        shape: const StadiumBorder(),
        child: InkWell(
          customBorder: const StadiumBorder(),
          onTap: onTap,
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 30),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 10),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const Icon(Icons.pending_actions, size: 14),
                  const SizedBox(width: 6),
                  Text(
                    '${background.count}',
                    style: theme.textTheme.labelMedium,
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Stop, round and the size of Send, in the error tint. While this
/// device's stop is on its way it is off, an hourglass on it (still, not
/// a spinner: offline it can wait as long as the link is down); once
/// refused it carries an error mark and its tooltip says why.
class _StopButton extends StatelessWidget {
  const _StopButton({required this.stop, required this.onPressed});

  final NowStop stop;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final colors = SkyColors.of(context);
    // Ctrl+X does the same while Stop is ready and interrupts; said only where
    // a hardware keyboard is the norm.
    final byKey =
        stop.target is StopTargetInterrupt && !stop.busy && !stop.refused;
    final tooltip = byKey && enterSends ? '${stop.label} (Ctrl+X)' : stop.label;
    const icon = Icon(Icons.stop_rounded);
    return IconButton.filled(
      key: const Key('now-stop'),
      tooltip: tooltip,
      style: IconButton.styleFrom(
        backgroundColor: scheme.errorContainer,
        foregroundColor: scheme.error,
        disabledBackgroundColor: scheme.errorContainer.withValues(alpha: 0.5),
        disabledForegroundColor: scheme.error.withValues(alpha: 0.6),
      ),
      onPressed: stop.busy ? null : onPressed,
      icon: stop.busy
          ? Badge(
              backgroundColor: Colors.transparent,
              padding: EdgeInsets.zero,
              offset: const Offset(6, -6),
              label: Icon(Icons.hourglass_top, size: 14, color: colors.warning),
              child: icon,
            )
          : stop.refused
          ? Badge(
              backgroundColor: Colors.transparent,
              padding: EdgeInsets.zero,
              offset: const Offset(6, -6),
              label: Icon(Icons.error, size: 14, color: scheme.error),
              child: icon,
            )
          : icon,
    );
  }
}
