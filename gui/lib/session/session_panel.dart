import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/session/background_work.dart';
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
    required this.send,
    required this.stopping,
    required this.onPickContext,
    required this.onPickSafetyCheck,
    required this.viewControls,
    this.onLeave,
    super.key,
  });

  final SessionScreen screen;
  final SendIntent send;

  /// The page's confirmation for New context and Stop agent.
  final Stopping stopping;

  /// Opens the contexts picker over the page.
  final VoidCallback onPickContext;

  /// Opens the safety check's dialog over the page.
  final VoidCallback onPickSafetyCheck;

  /// Whether the panel also offers Search, Conversation only and the
  /// safety check: a header too narrow to hold them has them here.
  final bool viewControls;

  /// Runs before an action that leaves the panel for something else: a
  /// sheet closes. A task's Stop stays, to show its progress.
  final VoidCallback? onLeave;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final id = screen.sessionId;
    final stopped = screen.state == AgentState.stopped;
    final archived = screen.archivedLabel != null;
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
                    screen.title,
                    style: theme.textTheme.titleMedium,
                  ),
                ),
                IconButton(
                  tooltip: 'Rename',
                  onPressed: leaving(
                    () => send(GuiIntentRenameOpen(sessionId: id)),
                  ),
                  icon: const Icon(Icons.drive_file_rename_outline),
                ),
              ],
            ),
          ),
          if (screen.workdir case final workdir?)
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
                    onPressed: leaving(
                      () => send.act(ActionIntentOpenWorkdir(sessionId: id)),
                    ),
                    icon: const Icon(Icons.folder_open, size: 18),
                    label: const Text('Open'),
                  ),
                ],
              ),
            ),
          _Heading('Background work', detail: screen.workLabel),
          BackgroundWork(screen: screen, send: send, onLeave: onLeave),
          const _Heading('Usage'),
          if (screen.usage.isNotEmpty)
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 0, 24, 4),
              child: Text(
                screen.usage.join(' · '),
                key: const Key('panel-usage'),
                style: theme.textTheme.bodyMedium,
              ),
            ),
          ListTile(
            leading: const Icon(Icons.info_outline),
            title: const Text('All details'),
            subtitle: const Text('Usage, limits, agent and subagents'),
            trailing: const Icon(Icons.chevron_right),
            onTap: leaving(
              () => send.act(ActionIntentOpenSessionInfo(sessionId: id)),
            ),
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
            enabled: screen.workdir != null,
            leading: const Icon(Icons.add),
            title: const Text('New session here'),
            subtitle: const Text('In the same workdir'),
            onTap: leaving(
              () => send.act(ActionIntentCreateSessionLike(sessionId: id)),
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
              () => send.act(
                ActionIntentSetSessionArchived(
                  sessionId: id,
                  archived: !archived,
                ),
              ),
            ),
          ),
          // Only where the server drives screens (`[screen] enabled`).
          if (screen.screenEnabled)
            ListTile(
              leading: const Icon(Icons.phone_android),
              title: const Text('App screen'),
              onTap: leaving(
                () => send(GuiIntentAppScreenToggle(sessionId: id)),
              ),
            ),
          if (viewControls) ...[
            ListTile(
              leading: const Icon(Icons.search),
              title: const Text('Search'),
              onTap: leaving(
                () => send.act(ActionIntentOpenSearch(sessionId: id)),
              ),
            ),
            SwitchListTile(
              secondary: Icon(
                screen.conversationOnly ? Icons.forum : Icons.forum_outlined,
              ),
              title: const Text('Conversation only'),
              subtitle: const Text('Hide tool calls'),
              value: screen.conversationOnly,
              onChanged: (_) => leaving(
                () => send(const GuiIntentToggleConversationOnly()),
              )(),
            ),
            ListTile(
              leading: Icon(
                screen.safetyCheck.on
                    ? Icons.health_and_safety
                    : Icons.health_and_safety_outlined,
              ),
              title: const Text('Safety check'),
              subtitle: Text(screen.safetyCheck.label),
              onTap: leaving(onPickSafetyCheck),
            ),
          ],
          const Divider(height: 24),
          ListTile(
            enabled: !stopped,
            leading: Icon(
              Icons.power_settings_new,
              color: stopped ? null : theme.colorScheme.error,
            ),
            title: const Text('Stop agent'),
            subtitle: switch (stopped
                ? 'Already stopped · a message restarts it'
                : screen.stopLabel) {
              final label? => Text(label),
              null => null,
            },
            onTap: leaving(
              () => stopping(
                (h) => h.stopAgent,
                'Stop agent',
                () => send.act(ActionIntentStopSession(sessionId: id)),
              ),
            ),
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
