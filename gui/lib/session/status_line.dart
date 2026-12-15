import 'dart:math';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The session's status under its header: the agent's state (the one
/// place it shows; its full label is the tooltip), a stop on its way, and
/// the usage summary at the end, its fields dropped from the front when
/// the line is short of room (the session panel has it whole). The agent
/// settings are the composer's.
class StatusLine extends StatelessWidget {
  const StatusLine({required this.screen, super.key});

  final SessionScreen screen;

  /// The line's height at the context's text scale: one line of its
  /// labels and a margin (16), at least an interactive square.
  static double heightOf(BuildContext context) => max(
    kMinInteractiveDimension,
    (lineHeightOf(context, Theme.of(context).textTheme.labelMedium!) + 16)
        .ceilToDouble(),
  );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final muted = theme.textTheme.labelMedium!.copyWith(color: colors.muted);

    return LayoutBuilder(
      builder: (context, constraints) {
        final scaler = MediaQuery.textScalerOf(context);
        final direction = Directionality.of(context);
        double width(String text) {
          final painter = TextPainter(
            text: TextSpan(text: text, style: muted),
            textDirection: direction,
            textScaler: scaler,
            maxLines: 1,
          )..layout();
          final w = painter.width;
          painter.dispose();
          return w;
        }

        // The state takes what it needs, up to a third of the line.
        const stateIcon = 18.0;
        final stop = screen.stopLabel;
        final leftWidth = stateIcon + (stop == null ? 0 : 6 + width(stop));
        final stateRoom = 0.3 * constraints.maxWidth;
        final usage = fitTail(
          screen.usage,
          width,
          // Less the line's padding (32), the gap, and a margin.
          constraints.maxWidth - min(leftWidth, stateRoom) - 56,
        );

        return Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Row(
            children: [
              ConstrainedBox(
                constraints: BoxConstraints(maxWidth: stateRoom),
                child: Tooltip(
                  message: screen.agentLabel,
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      AgentStateIcon(
                        state: screen.state,
                        size: stateIcon,
                        key: const Key('session-state'),
                      ),
                      if (stop != null) ...[
                        const SizedBox(width: 6),
                        Flexible(
                          child: Text(
                            stop,
                            style: muted,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
              ),
              const Spacer(),
              if (usage.isNotEmpty)
                Text(
                  usage,
                  key: const Key('status-usage'),
                  style: muted,
                  maxLines: 1,
                  softWrap: false,
                ),
            ],
          ),
        );
      },
    );
  }
}

/// The last of [fields], joined with ` · `, that fit in [room]: fields
/// drop from the front. Empty when not even the last fits.
String fitTail(
  List<String> fields,
  double Function(String) width,
  double room,
) {
  for (var from = 0; from < fields.length; from++) {
    final text = fields.sublist(from).join(' · ');
    if (width(text) <= room) return text;
  }
  return '';
}
