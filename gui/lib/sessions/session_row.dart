import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/labels.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/sessions/delete_session_dialog.dart';
import 'package:skywave_gui/sessions/remove_worktree_dialog.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// One session on the list. A tap opens it; its menu starts a new session
/// in its workdir, renames, archives or unarchives, removes a removable
/// session's worktree, and deletes an archived one, from this device or
/// everywhere, after asking which. While an archived one can't be deleted,
/// Delete… is dimmed with the reason under it.
/// On a phone the state is an icon whose shape says it without colour,
/// the title takes two lines, the workdir is its last component and the
/// menu is a sheet.
class SessionRow extends StatelessWidget {
  const SessionRow({
    required this.row,
    required this.nextSessionId,
    required this.onOpen,
    required this.onRename,
    required this.send,
    this.markArchived = false,
    super.key,
  });

  final SessionRowView row;

  /// The list's id for the session New session here starts.
  final String nextSessionId;
  final VoidCallback onOpen;

  /// Asks for the new name.
  final VoidCallback onRename;

  /// Sends what the menu picked, once the user confirmed what needs it.
  final void Function(SessionsIntent intent) send;

  /// Mark the row when it is archived: on the all list, where archived and
  /// active rows mix.
  final bool markArchived;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: colors.onSurfaceVariant,
    );
    final compact = isCompact(context);
    // A phone shows the project folder, which the path's end would hide.
    final workdir = compact ? row.workdirName : row.workdir;
    // A screen reader reads the row as one sentence, title first; the
    // parts it is drawn from stay out of it. The menu keeps its own node.
    return Semantics(
      label: rowSemanticsLabel(row, markArchived: markArchived),
      child: ListTile(
        leading: ExcludeSemantics(
          child: Tooltip(
            message: agentStateLabel(row.state),
            child: AgentStateIcon(
              state: row.state,
              key: Key('row-state-${row.sessionId}'),
            ),
          ),
        ),
        title: ExcludeSemantics(
          child: Text.rich(
            TextSpan(
              children: [
                TextSpan(
                  text: row.title,
                  style: const TextStyle(fontWeight: FontWeight.w600),
                ),
                if (row.rename case final rename?)
                  TextSpan(
                    text: '  ${rename.label}',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: rename.failed ? colors.error : colors.primary,
                    ),
                  ),
              ],
            ),
            maxLines: compact ? 2 : 1,
            overflow: TextOverflow.ellipsis,
          ),
        ),
        subtitle: ExcludeSemantics(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (workdir != null)
                Text(
                  workdir,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: muted?.merge(monoText),
                ),
              Wrap(
                spacing: 12,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  if (markArchived && row.archived)
                    _Marker(
                      key: const Key('row-archived'),
                      icon: Icons.archive_outlined,
                      text: 'archived',
                      semanticLabel: 'archived',
                      color: colors.onSurfaceVariant,
                    ),
                  if (row.importingLabel case final importing?)
                    _Marker(
                      key: const Key('row-importing'),
                      icon: Icons.history,
                      text: importing,
                      semanticLabel: importing,
                      color: colors.primary,
                    ),
                  if (row.unread > 0)
                    _Marker(
                      key: const Key('row-unread'),
                      icon: Icons.circle,
                      text: '${row.unread}',
                      semanticLabel: _unreadLabel(row.unread),
                      color: colors.tertiary,
                      tooltip: 'Unread',
                    ),
                  if (row.approvalsLabel case final approvals?)
                    _Marker(
                      icon: Icons.notification_important,
                      text: approvals,
                      semanticLabel: _approvalsLabel(approvals),
                      color: SkyColors.of(context).warning,
                    ),
                  if (row.error case final error?)
                    _Marker(
                      icon: Icons.error_outline,
                      text: error,
                      semanticLabel: _errorLabel(error),
                      color: colors.error,
                    ),
                  if (row.hasDraft)
                    _Marker(
                      icon: Icons.edit_note,
                      text: 'draft',
                      semanticLabel: _draftLabel,
                      color: colors.onSurfaceVariant,
                    ),
                  if (row.worktreeRemoved)
                    _Marker(
                      key: const Key('row-worktree-removed'),
                      icon: Icons.folder_off,
                      text: 'worktree removed',
                      semanticLabel: _worktreeRemovedLabel,
                      color: colors.onSurfaceVariant,
                    ),
                  Text(
                    [?row.costLabel, row.lastActivityLabel].join(' · '),
                    style: muted,
                  ),
                ],
              ),
            ],
          ),
        ),
        isThreeLine: workdir != null,
        trailing: _RowMenu(
          row: row,
          nextSessionId: nextSessionId,
          onRename: onRename,
          send: send,
        ),
        onTap: onOpen,
      ),
    );
  }
}

String _unreadLabel(int unread) => '$unread unread';
String _approvalsLabel(String approvals) => 'needs approval, $approvals';
String _errorLabel(String error) => 'agent error: $error';
const _draftLabel = 'draft saved';
const _worktreeRemovedLabel = 'worktree removed';

/// What a screen reader says for [row]: its title, a rename on its way,
/// "archived" when [markArchived] marks it, its state (unless a marker says
/// it), the markers, where it works, and its cost and last activity.
String rowSemanticsLabel(SessionRowView row, {bool markArchived = false}) {
  return [
    row.title,
    ?row.renameSpoken,
    if (markArchived && row.archived) 'archived',
    if (!row.marksState) agentStateLabel(row.state),
    ?row.importingLabel,
    if (row.unread > 0) _unreadLabel(row.unread),
    if (row.approvalsLabel case final approvals?) _approvalsLabel(approvals),
    if (row.error case final error?) _errorLabel(error),
    if (row.hasDraft) _draftLabel,
    if (row.worktreeRemoved) _worktreeRemovedLabel,
    ?row.workdir,
    ?row.costLabel,
    'last active ${row.lastActivityLabel}',
  ].join(', ');
}

class _Marker extends StatelessWidget {
  const _Marker({
    required this.icon,
    required this.text,
    required this.semanticLabel,
    required this.color,
    this.tooltip,
    super.key,
  });

  final IconData icon;
  final String text;

  /// What a screen reader says for it, in place of its icon and text.
  final String semanticLabel;
  final Color color;
  final String? tooltip;

  @override
  Widget build(BuildContext context) {
    final marker = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: 12, color: color),
        const SizedBox(width: 4),
        Flexible(
          child: Text(
            text,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: Theme.of(context).textTheme.bodySmall
                ?.copyWith(color: color, fontWeight: FontWeight.w600),
          ),
        ),
      ],
    );
    return Semantics(
      label: semanticLabel,
      excludeSemantics: true,
      child: tooltip == null
          ? marker
          : Tooltip(message: tooltip, child: marker),
    );
  }
}

/// A row action: an item of the menu, or a row of the phone's sheet.
class _RowAction {
  const _RowAction({
    required this.icon,
    required this.title,
    required this.onTap,
    this.blocked,
    this.destructive = false,
  });

  final IconData icon;
  final String title;

  /// Null while the action is dimmed: [blocked] says why.
  final VoidCallback? onTap;

  /// Why it is dimmed, shown under its title.
  final String? blocked;

  /// Drawn in the error colour in the sheet.
  final bool destructive;
}

class _RowMenu extends StatelessWidget {
  const _RowMenu({
    required this.row,
    required this.nextSessionId,
    required this.onRename,
    required this.send,
  });

  final SessionRowView row;
  final String nextSessionId;
  final VoidCallback onRename;
  final void Function(SessionsIntent intent) send;

  @override
  Widget build(BuildContext context) {
    void archive() => send(
      SessionsIntentSetArchived(
        sessionId: row.sessionId,
        archived: !row.archived,
      ),
    );
    final actions = [
      if (row.workdir != null)
        _RowAction(
          icon: Icons.add,
          title: 'New session here',
          onTap: () => send(
            SessionsIntentCreateLike(
              sessionId: row.sessionId,
              newSessionId: nextSessionId,
            ),
          ),
        ),
      _RowAction(icon: Icons.edit, title: 'Rename', onTap: onRename),
      if (row.archived)
        _RowAction(icon: Icons.unarchive, title: 'Unarchive', onTap: archive)
      else
        _RowAction(icon: Icons.archive, title: 'Archive', onTap: archive),
      if (row.removable)
        _RowAction(
          icon: Icons.folder_delete,
          title: 'Remove worktree',
          destructive: true,
          onTap: () => _removeWorktree(context),
        ),
      ...switch (row.delete) {
        DeleteOfferViewBlocked(:final reason) => [
          _RowAction(
            icon: Icons.delete_forever,
            title: 'Delete…',
            destructive: true,
            onTap: null,
            blocked: reason,
          ),
        ],
        DeleteOfferViewOffered(:final everywhere) => [
          _RowAction(
            icon: Icons.delete_forever,
            title: 'Delete…',
            destructive: true,
            onTap: () => _delete(context, everywhere: everywhere),
          ),
        ],
        // `None`: rinf's classes aren't sealed, so this arm stands for it.
        _ => const <_RowAction>[],
      },
    ];
    if (isCompact(context)) {
      return IconButton(
        key: Key('row-menu-${row.sessionId}'),
        tooltip: 'Session actions',
        onPressed: () => _showActions(context, actions),
        icon: const Icon(Icons.more_vert),
      );
    }
    return PopupMenuButton<VoidCallback>(
      key: Key('row-menu-${row.sessionId}'),
      tooltip: 'Session actions',
      onSelected: (action) => action(),
      itemBuilder: (context) => [
        for (final action in actions)
          PopupMenuItem(
            value: action.onTap,
            enabled: action.onTap != null,
            child: ListTile(
              enabled: action.onTap != null,
              leading: Icon(action.icon),
              title: Text(action.title),
              subtitle: switch (action.blocked) {
                final blocked? => Text(blocked),
                null => null,
              },
            ),
          ),
      ],
    );
  }

  /// The phone's sheet: the session's name and workdir in full, then
  /// [actions]. Each tap closes it first.
  void _showActions(BuildContext context, List<_RowAction> actions) {
    showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (sheet) {
        final theme = Theme.of(sheet);
        final error = theme.colorScheme.error;
        return SafeArea(
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 24),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      SelectableText(
                        row.title,
                        style: theme.textTheme.titleMedium,
                      ),
                      if (row.workdir case final workdir?)
                        SelectableText(
                          workdir,
                          style: theme.textTheme.bodySmall?.copyWith(
                            color: SkyColors.of(sheet).muted,
                          ),
                        ),
                    ],
                  ),
                ),
                const Divider(height: 24),
                for (final action in actions)
                  ListTile(
                    enabled: action.onTap != null,
                    leading: Icon(
                      action.icon,
                      color: action.destructive && action.onTap != null
                          ? error
                          : null,
                    ),
                    title: Text(
                      action.title,
                      style: action.destructive && action.onTap != null
                          ? TextStyle(color: error)
                          : null,
                    ),
                    subtitle: switch (action.blocked) {
                      final blocked? => Text(blocked),
                      null => null,
                    },
                    onTap: switch (action.onTap) {
                      final onTap? => () {
                        Navigator.of(sheet).pop();
                        onTap();
                      },
                      null => null,
                    },
                  ),
              ],
            ),
          ),
        );
      },
    );
  }

  /// Asks where to delete it from: this device, or [everywhere] too.
  void _delete(BuildContext context, {required bool everywhere}) {
    confirmDeleteSession(
      context,
      title: row.title,
      everywhere: everywhere,
    ).then((scope) {
      if (scope == null) return;
      send(
        SessionsIntentDelete(
          sessionId: row.sessionId,
          from: switch (scope) {
            DeleteScope.thisDevice => DeleteFromView.thisDevice,
            DeleteScope.everywhere => DeleteFromView.everywhere,
          },
        ),
      );
    });
  }

  void _removeWorktree(BuildContext context) {
    confirmRemoveWorktree(context, title: row.title, branch: row.branch).then((
      confirmed,
    ) {
      if (confirmed) {
        send(SessionsIntentRemoveWorktree(sessionId: row.sessionId));
      }
    });
  }
}
