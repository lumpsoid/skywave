import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/session/background_work.dart';
import 'package:skywave_gui/session/field_rows.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/timeline_view.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The session panel's width beside the session page.
const sessionPanelWidth = 340.0;

/// Whether the session panel fits beside the session page: the window
/// holds the timeline's column at its full width next to it. Narrower,
/// the panel opens as a sheet.
bool fitsSidePanel(BuildContext context) =>
    MediaQuery.sizeOf(context).width >= timelineMaxWidth + sessionPanelWidth;

/// Runs `go`, after the confirmation an action that stops the agent needs
/// while it has background work: its heading picked from the
/// [StopHeadings], its button saying `action`.
typedef Stopping = Future<void> Function(
  String Function(StopHeadings) heading,
  String action,
  VoidCallback go,
);

/// Everything about the session in one place, the same on every window:
/// its name with Rename and its workdir with Open, the background work,
/// the usage with the way to all its details, the contexts, the session's
/// own actions, and Stop agent last. A sheet on a narrow window, a side
/// panel on a wide one.
class SessionPanel extends StatelessWidget {
  const SessionPanel({
    required this.screen,
    required this.page,
    required this.send,
    required this.sendSession,
    required this.onRename,
    required this.stopping,
    required this.onPickContext,
    required this.onDetails,
    required this.onWorkdir,
    this.onLeave,
    super.key,
  });

  /// For the contexts only.
  final SessionScreen screen;
  final SessionShownPage page;

  /// For the contexts, and a subagent's steps.
  final SendIntent send;

  /// Sends the page's own intents.
  final ValueChanged<SessionIntent> sendSession;

  /// Asks for the session's new name over the page.
  final VoidCallback onRename;

  /// The page's confirmation for New context and Stop agent.
  final Stopping stopping;

  /// Opens the contexts picker over the page.
  final VoidCallback onPickContext;

  /// Opens the session's info page.
  final VoidCallback onDetails;

  /// Opens the session's workdir page.
  final VoidCallback onWorkdir;

  /// Runs before an action that leaves the panel for something else: a
  /// sheet closes. A task's Stop stays, to show its progress.
  final VoidCallback? onLeave;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final SessionShownPage(sessionId: id, :frame, :work) = page;
    final archived = frame.archived;
    final current = screen.contexts.where((c) => c.current).firstOrNull;
    VoidCallback leaving(VoidCallback action) => () {
      onLeave?.call();
      action();
    };

    return SingleChildScrollView(
      padding: const EdgeInsets.only(bottom: 16),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(24, 8, 12, 0),
            child: Row(
              children: [
                Expanded(
                  child: SelectableText(
                    frame.title,
                    style: theme.textTheme.titleMedium,
                  ),
                ),
                IconButton(
                  tooltip: 'Rename',
                  onPressed: leaving(onRename),
                  icon: const Icon(Icons.drive_file_rename_outline),
                ),
              ],
            ),
          ),
          if (frame.workdir case final workdir?)
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 0, 12, 0),
              child: Row(
                children: [
                  Expanded(
                    child: SelectableText(
                      workdir,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: colors.muted,
                      ),
                    ),
                  ),
                  TextButton.icon(
                    onPressed: leaving(onWorkdir),
                    icon: const Icon(Icons.folder_open, size: 18),
                    label: const Text('Open'),
                  ),
                ],
              ),
            ),
          _Heading('Background work', detail: work.label),
          BackgroundWork(
            page: page,
            send: send,
            sendSession: sendSession,
            onLeave: onLeave,
          ),
          const _Heading('Usage'),
          if (frame.usage.isNotEmpty)
            FieldRows(
              key: const Key('panel-usage'),
              fields: frame.usage,
              horizontalPadding: 24,
            ),
          ListTile(
            leading: const Icon(Icons.info_outline),
            title: const Text('All details'),
            subtitle: const Text('Usage, limits, agent and subagents'),
            trailing: const Icon(Icons.chevron_right),
            onTap: leaving(onDetails),
          ),
          const _Heading('Context'),
          if (current != null)
            ListTile(
              leading: const Icon(Icons.chat_bubble_outline),
              title: Text(current.label),
            ),
          if (screen.viewingHint case final hint?)
            ListTile(
              leading: const Icon(Icons.visibility_outlined),
              title: Text(hint),
              trailing: TextButton(
                onPressed: leaving(
                  () => send.act(ActionIntentViewContext(sessionId: id)),
                ),
                child: const Text('Show all'),
              ),
            ),
          ListTile(
            enabled: screen.canClear,
            leading: const Icon(Icons.alt_route),
            title: const Text('New context'),
            subtitle: Text(
              screen.clearLabel ??
                  (screen.canClear
                      ? "Clear the agent's context"
                      : 'This context is empty'),
            ),
            onTap: leaving(
              () => stopping(
                (h) => h.newContext,
                'New context',
                () => send.act(ActionIntentClearContext(sessionId: id)),
              ),
            ),
          ),
          ListTile(
            leading: const Icon(Icons.account_tree_outlined),
            title: const Text('Switch context…'),
            subtitle: switch (screen.switchLabel) {
              final label? => Text('switch $label'),
              null => null,
            },
            onTap: leaving(onPickContext),
          ),
          const _Heading('Session'),
          ListTile(
            enabled: frame.canCreateHere,
            leading: const Icon(Icons.add),
            title: const Text('New session here'),
            subtitle: const Text('In the same workdir'),
            onTap: leaving(
              () => sendSession(SessionIntentCreateLike(sessionId: id)),
            ),
          ),
          ListTile(
            leading: Icon(archived ? Icons.unarchive : Icons.archive),
            title: Text(archived ? 'Unarchive' : 'Archive'),
            subtitle: Text(
              archived
                  ? 'Back to the active list'
                  : 'Move to the archived list',
            ),
            onTap: leaving(
              () => sendSession(
                SessionIntentSetArchived(sessionId: id, archived: !archived),
              ),
            ),
          ),
          const Divider(height: 24),
          ListTile(
            enabled: frame.canStop,
            leading: Icon(
              Icons.power_settings_new,
              color: frame.canStop ? theme.colorScheme.error : null,
            ),
            title: const Text('Stop agent'),
            subtitle: switch (frame.stopLabel) {
              final label? => Text(label),
              null => null,
            },
            onTap: leaving(
              () => stopping(
                (h) => h.stopAgent,
                'Stop agent',
                () => sendSession(SessionIntentStopAgent(sessionId: id)),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// The background work alone, as the Now strip's count opens it: the
/// panel's Background work section and nothing else of the panel.
class BackgroundWorkSheet extends StatelessWidget {
  const BackgroundWorkSheet({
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

  /// Runs before Open leaves for a subagent's steps: the sheet closes.
  final VoidCallback? onLeave;

  @override
  Widget build(BuildContext context) {
    return SingleChildScrollView(
      padding: const EdgeInsets.only(bottom: 16),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _Heading('Background work', detail: page.work.label),
          BackgroundWork(
            page: page,
            send: send,
            sendSession: sendSession,
            onLeave: onLeave,
          ),
        ],
      ),
    );
  }
}

/// A section's heading, with what it holds in a word when there is one.
class _Heading extends StatelessWidget {
  const _Heading(this.title, {this.detail});

  final String title;
  final String? detail;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 16, 24, 4),
      child: Text.rich(
        TextSpan(
          children: [
            TextSpan(text: title),
            if (detail case final detail?)
              TextSpan(
                text: ' · $detail',
                style: TextStyle(color: SkyColors.of(context).muted),
              ),
          ],
        ),
        style: theme.textTheme.titleSmall,
      ),
    );
  }
}
