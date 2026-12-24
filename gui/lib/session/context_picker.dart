import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/background_work.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Lists the contexts of [page]'s session, each with what Rust says may be
/// done to it, sent by [sendSession]. Switch makes one the context messages
/// go to; View filters the timeline to it, and on the current one shows the
/// whole session again. Move continues one as a session of its own, after a
/// confirm; a moved one offers Open on that session, by [openSession], instead
/// of Switch.
Future<void> pickContext(
  BuildContext context,
  SessionShownPage page, {
  required ValueChanged<SessionIntent> sendSession,
  required ValueChanged<String> openSession,
}) {
  final SessionShownPage(:sessionId, :contexts, :work) = page;
  return showDialog<void>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('Contexts'),
      contentPadding: const EdgeInsets.fromLTRB(0, 16, 0, 0),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final c in contexts.rows)
              _ContextTile(
                context: c,
                onSwitch: () async {
                  if (work.stopWarning case final warning?) {
                    final ok = await confirmStop(
                      context,
                      heading: work.stopHeadings.switchContext,
                      warning: warning,
                      action: 'Switch',
                    );
                    if (!ok || !context.mounted) return;
                  }
                  Navigator.of(context).pop();
                  sendSession(
                    SessionIntentSwitchContext(
                      sessionId: sessionId,
                      contextId: c.contextId,
                    ),
                  );
                },
                onOpen: (movedTo) {
                  Navigator.of(context).pop();
                  openSession(movedTo);
                },
                onMove: (warning) async {
                  final ok = await _confirmMove(context, c, warning);
                  if (ok != true || !context.mounted) return;
                  Navigator.of(context).pop();
                  sendSession(
                    SessionIntentMoveContext(
                      sessionId: sessionId,
                      contextId: c.contextId,
                    ),
                  );
                },
                onDiscardMove: () {
                  Navigator.of(context).pop();
                  sendSession(
                    SessionIntentDiscardMove(
                      sessionId: sessionId,
                      contextId: c.contextId,
                    ),
                  );
                },
                onView: () {
                  Navigator.of(context).pop();
                  sendSession(
                    SessionIntentViewContext(
                      sessionId: sessionId,
                      contextId: c.contextId,
                    ),
                  );
                },
              ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Close'),
        ),
      ],
    ),
  );
}

/// The move confirm. Moving the current context stops the agent, so its
/// [warning] joins the confirm rather than following it with a second one.
Future<bool?> _confirmMove(
  BuildContext context,
  ContextRow c,
  String? warning,
) {
  return showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text('Move ${c.label} to a new session?'),
      content: Text(
        ['It goes on there; here it stays as it was.', ?warning].join('\n\n'),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('Cancel'),
        ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: const Text('Move'),
        ),
      ],
    ),
  );
}

class _ContextTile extends StatelessWidget {
  const _ContextTile({
    required this.context,
    required this.onSwitch,
    required this.onView,
    required this.onOpen,
    required this.onMove,
    required this.onDiscardMove,
  });

  final ContextRow context;
  final VoidCallback onSwitch;
  final VoidCallback onView;

  /// Opens the session the context was moved to.
  final ValueChanged<String> onOpen;

  /// Moves the context, after a confirm that carries the move's warning.
  final ValueChanged<String?> onMove;
  final VoidCallback onDiscardMove;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final c = this.context;
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 24),
      selected: c.current,
      leading: Icon(c.current ? Icons.check_circle : Icons.circle_outlined),
      title: Text(c.label, maxLines: 2, overflow: TextOverflow.ellipsis),
      subtitle: _subtitle(theme, colors),
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (c.movement case ContextMoveViewMoved(:final sessionId))
            TextButton(
              onPressed: () => onOpen(sessionId),
              child: const Text('Open'),
            )
          else if (c.canSwitch)
            TextButton(onPressed: onSwitch, child: const Text('Switch')),
          TextButton(
            onPressed: c.canView ? onView : null,
            child: const Text('View'),
          ),
        ],
      ),
    );
  }

  Widget? _subtitle(ThemeData theme, SkyColors colors) {
    final c = context;
    final warn = theme.textTheme.labelSmall?.copyWith(color: colors.warning);
    const move = Text('Move to new session');
    final movedLabel = switch (c.movement) {
      ContextMoveViewMoved(:final label) => label,
      _ => null,
    };
    final lines = <Widget>[
      if (c.outgoingLabel case final label?) Text(label, style: warn),
      if (movedLabel case final label?) Text(label),
      if (c.outgoingLabel == null && movedLabel == null && c.current)
        const Text('current'),
    ];
    final actions = <Widget>[
      ...switch (c.movement) {
        ContextMoveViewOffered(:final warning) => [
          TextButton(onPressed: () => onMove(warning), child: move),
        ],
        ContextMoveViewRefused(:final reason) => [
          Tooltip(
            message: reason,
            child: const TextButton(onPressed: null, child: move),
          ),
        ],
        // rinf's piece classes aren't sealed: this arm also covers Moved.
        _ => const <Widget>[],
      },
      if (c.canDiscardMove)
        TextButton(onPressed: onDiscardMove, child: const Text('Discard move')),
    ];
    if (lines.isEmpty && actions.isEmpty) return null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ...lines,
        if (actions.isNotEmpty) Wrap(children: actions),
      ],
    );
  }
}
