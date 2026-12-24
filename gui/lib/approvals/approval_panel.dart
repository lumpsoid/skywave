import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/section_block.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Below this width the panel spans the page: no side margin, square
/// corners, a border on top only.
const _dockWidth = 600.0;

/// An approval a session waits on, on the approvals page: which subagent
/// asks, if one does, the call and what it will do, this device's answer when
/// it was refused, then Always allow, Trust…, Deny and Approve. The session
/// page asks in its Now strip instead (`ApprovalAskView`).
///
/// The title and the buttons stay put; only what lies between scrolls
/// when the panel has less height than it needs.
class ApprovalPanelView extends StatelessWidget {
  const ApprovalPanelView({
    required this.prompt,
    required this.onApprove,
    required this.onDeny,
    required this.onAlways,
    required this.onTrust,
    super.key,
  });

  final ApprovalPromptView prompt;
  final VoidCallback onApprove;
  final VoidCallback onDeny;

  /// Approves with one of the prompt's rules. Offered when it has any.
  final VoidCallback onAlways;

  /// Trusts some of the prompt's commands. Offered when it has any.
  final VoidCallback onTrust;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final mono = theme.textTheme.bodyMedium?.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
    );
    final small = theme.textTheme.bodySmall?.copyWith(color: colors.muted);
    final docked = MediaQuery.sizeOf(context).width < _dockWidth;
    final pad = docked ? 12.0 : 16.0;
    final edge = colors.warning.withValues(alpha: 0.6);

    final header = Padding(
      padding: EdgeInsets.fromLTRB(pad, 4, 4, 0),
      child: SizedBox(
        height: 40,
        child: Row(
          children: [
            Icon(Icons.gpp_maybe_outlined, color: colors.warning, size: 20),
            const SizedBox(width: 8),
            Expanded(
              child: Text(
                'Approval needed',
                style: theme.textTheme.titleSmall?.copyWith(
                  color: colors.warning,
                ),
              ),
            ),
          ],
        ),
      ),
    );

    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (prompt.from case final from?)
          Padding(
            padding: const EdgeInsets.only(bottom: 4),
            child: Text(
              from,
              style: theme.textTheme.labelMedium?.copyWith(
                color: colors.warning,
              ),
            ),
          ),
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Icon(toolIcon(ToolKindView.other), size: 18),
            const SizedBox(width: 8),
            Expanded(
              child: Text.rich(
                TextSpan(
                  children: [
                    TextSpan(
                      text: prompt.tool,
                      style: const TextStyle(fontWeight: FontWeight.bold),
                    ),
                    const TextSpan(text: '  '),
                    TextSpan(text: prompt.title, style: mono),
                  ],
                ),
              ),
            ),
          ],
        ),
        // Before what the call will do: the user decides on it, and
        // it is not all of it.
        if (prompt.lost case final lost?)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(
                  Icons.warning_amber_rounded,
                  size: 18,
                  color: colors.warning,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    lost,
                    style: theme.textTheme.bodyMedium?.copyWith(
                      color: colors.warning,
                      fontWeight: FontWeight.bold,
                    ),
                  ),
                ),
              ],
            ),
          ),
        if (prompt.preview.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: LineBox(
              children: [
                for (final line in prompt.preview)
                  Text(
                    line,
                    style: LineBox.textStyle(context),
                    softWrap: false,
                  ),
              ],
            ),
          ),
        if (prompt.previewNote case final note?)
          Padding(
            padding: const EdgeInsets.only(top: 4),
            child: Text(
              note,
              style: theme.textTheme.labelSmall?.copyWith(
                color: colors.muted,
                fontStyle: FontStyle.italic,
              ),
            ),
          ),
        if (prompt.inputLabel case final input?)
          Padding(
            padding: const EdgeInsets.only(top: 4),
            child: Text(input, style: small),
          ),
        if (prompt.alwaysLabel case final always?)
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Text(always, style: small),
          ),
      ],
    );

    final footer = Padding(
      padding: EdgeInsets.fromLTRB(pad, 8, pad, docked ? 8 : 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (prompt.answerLabel case final answer?)
            Row(
              children: [
                if (prompt.answer case final outgoing?) ...[
                  StateBadge(
                    label: outgoing.label,
                    color: colors.outgoing(outgoing.state),
                  ),
                  const SizedBox(width: 8),
                ],
                Expanded(
                  child: Text(answer, style: theme.textTheme.bodyMedium),
                ),
              ],
            ),
          if (prompt.answerLabel != null) const SizedBox(height: 8),
          // One line on any width: equal shares, labels scaled down
          // rather than wrapped onto a second row.
          Row(
            spacing: 8,
            children: [
              if (prompt.rules.isNotEmpty)
                Expanded(
                  child: TextButton(
                    style: _compact,
                    onPressed: onAlways,
                    child: _Label(
                      prompt.rules.length > 1
                          ? 'Always allow…'
                          : 'Always allow',
                    ),
                  ),
                ),
              if (prompt.commands.isNotEmpty)
                Expanded(
                  child: TextButton(
                    key: const Key('approval-trust'),
                    style: _compact,
                    onPressed: onTrust,
                    child: const _Label('Trust…'),
                  ),
                ),
              Expanded(
                child: OutlinedButton(
                  style: _compact,
                  onPressed: onDeny,
                  child: const _Label('Deny'),
                ),
              ),
              Expanded(
                child: FilledButton(
                  style: _compact,
                  onPressed: onApprove,
                  child: const _Label('Approve'),
                ),
              ),
            ],
          ),
        ],
      ),
    );

    return Card(
      margin: docked ? EdgeInsets.zero : const EdgeInsets.fromLTRB(8, 4, 8, 4),
      color: theme.colorScheme.surfaceContainerHigh,
      shape: docked
          ? Border(top: BorderSide(color: edge))
          : RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(16),
              side: BorderSide(color: edge),
            ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          header,
          Flexible(
            // Its scrolling stays in the panel: the app bar tints for the
            // list's, and would take this for it.
            child: NotificationListener<ScrollNotification>(
              onNotification: (_) => true,
              child: NotificationListener<ScrollMetricsNotification>(
                onNotification: (_) => true,
                child: SingleChildScrollView(
                  primary: false,
                  padding: EdgeInsets.symmetric(horizontal: pad),
                  child: body,
                ),
              ),
            ),
          ),
          footer,
        ],
      ),
    );
  }
}

final _compact = ButtonStyle(
  padding: WidgetStateProperty.all(const EdgeInsets.symmetric(horizontal: 8)),
);

/// A button label that shrinks to fit its share of the row.
class _Label extends StatelessWidget {
  const _Label(this.text);

  final String text;

  @override
  Widget build(BuildContext context) =>
      FittedBox(fit: BoxFit.scaleDown, child: Text(text, maxLines: 1));
}
