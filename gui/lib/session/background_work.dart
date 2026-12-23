import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The agent's background work, as rows of the session panel: the tasks,
/// each under the one that started it, with a Stop that asks first (and,
/// for a subagent's task, an Open on its steps), then the loops, which only
/// inform (Skywave cannot end a loop; the agent can, when asked). Built
/// from the live [page], so a stop's progress shows in its row.
class BackgroundWork extends StatelessWidget {
  const BackgroundWork({
    required this.page,
    required this.send,
    required this.sendSession,
    this.onLeave,
    super.key,
  });

  final SessionShownPage page;

  /// For Open: Rust still shows a subagent's steps itself.
  final SendIntent send;

  /// Sends the page's own intents: a task's Stop.
  final ValueChanged<SessionIntent> sendSession;

  /// Runs before Open leaves for a subagent's steps: a sheet closes.
  final VoidCallback? onLeave;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final SessionShownPage(:sessionId, :work) = page;
    final empty = work.tasks.isEmpty && work.loops.isEmpty;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (empty)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 8),
            child: Text(work.emptyLabel),
          ),
        for (final task in work.tasks)
          _TaskTile(
            task: task,
            onOpen: switch (task.call) {
              final call? => () {
                onLeave?.call();
                send.act(
                  ActionIntentViewSubagent(sessionId: sessionId, call: call),
                );
              },
              null => null,
            },
            onStop: () async {
              final ok = await _confirmTaskStop(context, task);
              if (!ok || !context.mounted) return;
              sendSession(
                SessionIntentStopTask(
                  sessionId: sessionId,
                  taskId: task.taskId,
                ),
              );
            },
          ),
        for (final loop in work.loops) _LoopTile(loop: loop),
        if (work.loopsNote case final note?)
          Padding(
            padding: const EdgeInsets.fromLTRB(24, 8, 24, 0),
            child: Text(note, style: theme.textTheme.bodySmall),
          ),
      ],
    );
  }
}

class _TaskTile extends StatelessWidget {
  const _TaskTile({required this.task, required this.onStop, this.onOpen});

  final TaskRow task;
  final VoidCallback onStop;

  /// Shows the steps of the subagent the task runs; null for any other.
  final VoidCallback? onOpen;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    return ListTile(
      contentPadding: EdgeInsets.only(left: 24 + 24.0 * task.depth, right: 24),
      leading: const Icon(Icons.terminal),
      title: Text(task.title, maxLines: 2, overflow: TextOverflow.ellipsis),
      subtitle: Text(
        [
          task.kindLabel,
          ?task.ambientLabel,
          if (task.stopLabel case final label?) 'stop $label',
        ].join(' · '),
        style: task.stopLabel == null
            ? null
            : theme.textTheme.bodySmall?.copyWith(color: colors.warning),
      ),
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (onOpen case final open?)
            TextButton(onPressed: open, child: const Text('Open')),
          TextButton(
            onPressed: task.canStop ? onStop : null,
            child: const Text('Stop'),
          ),
        ],
      ),
    );
  }
}

class _LoopTile extends StatelessWidget {
  const _LoopTile({required this.loop});

  final LoopRow loop;

  @override
  Widget build(BuildContext context) {
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 24),
      leading: const Icon(Icons.schedule),
      title: Text(loop.prompt, maxLines: 2, overflow: TextOverflow.ellipsis),
      subtitle: Text(
        ['loop ${loop.when}', loop.repeatLabel, ?loop.savedLabel].join(' · '),
      ),
    );
  }
}

Future<bool> _confirmTaskStop(BuildContext context, TaskRow task) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text('Stop ${task.title}?'),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: const Text('Stop'),
        ),
      ],
    ),
  );
  return confirmed ?? false;
}

/// Asks before an action that stops the agent, naming what it ends or
/// pauses. Call only while [BackgroundWorkView.stopWarning] is set; without it
/// the action goes ahead unasked.
Future<bool> confirmStop(
  BuildContext context, {
  required String heading,
  required String warning,
  required String action,
}) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) {
      final scheme = Theme.of(context).colorScheme;
      return AlertDialog(
        icon: Icon(Icons.warning_amber_rounded, color: scheme.error),
        title: Text(heading),
        content: Text(warning),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            style: FilledButton.styleFrom(
              backgroundColor: scheme.error,
              foregroundColor: scheme.onError,
            ),
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(action),
          ),
        ],
      );
    },
  );
  return confirmed ?? false;
}
