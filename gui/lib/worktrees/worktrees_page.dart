import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/labels.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/session/look.dart' show monoText;
import 'package:skywave_gui/sessions/remove_worktree_dialog.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef WorktreesChannel = PageChannel<WorktreesShown, WorktreesIntent>;

/// Worktrees: each repository the server knows, with its worktrees, their
/// branch and tags, and the sessions working in each; a session opens on tap.
/// Otherwise read-only, except Remove worktree on a worktree that can go; the
/// server still refuses a busy, dirty or unmerged one.
///
/// It shows the latest list Rust sent and sends what the user did. A tap that
/// no longer matches the list is answered by Rust with the list as it is, so
/// the buttons stay enabled.
class WorktreesPage extends StatefulWidget {
  const WorktreesPage({
    required this.channel,
    required this.send,
    required this.onBack,
    required this.onOpenSession,
    super.key,
  });

  final WorktreesChannel channel;

  /// For the link and the approvals in the app bar only.
  final SendIntent send;
  final VoidCallback onBack;
  final void Function(String sessionId) onOpenSession;

  @override
  State<WorktreesPage> createState() => _WorktreesPageState();
}

class _WorktreesPageState extends State<WorktreesPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<WorktreesShown> _subscription;

  /// The last list Rust sent; null before the answer to `Open`.
  WorktreesShownList? _list;

  /// Why the last intent failed, shown until the user's next one. Lists Rust
  /// sends by itself meanwhile leave it.
  String? _failure;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  @override
  void dispose() {
    widget.channel.epoch.removeListener(_open);
    widget.channel.send(WorktreesIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() => widget.channel.send(
    WorktreesIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(WorktreesShown shown) => setState(() {
    switch (shown) {
      case WorktreesShownFailed(:final message):
        _failure = message;
      case final WorktreesShownList list:
        _list = list;
    }
  });

  void _send(WorktreesIntent intent) {
    // The page may go while the removal's dialog is open.
    if (!mounted) return;
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: const LinkProgress(),
        title: LinkTitle(title: const Text('Worktrees'), send: widget.send),
        actions: [
          ApprovalsButton(send: widget.send),
          IconButton(
            tooltip: 'Refresh',
            icon: const Icon(Icons.refresh),
            onPressed: () => _send(const WorktreesIntentRefresh()),
          ),
        ],
      ),
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // Above the list, not in it: the button that failed may be far
            // down.
            if (_failure case final failure?) FailureNote(message: failure),
            Expanded(
              child: ListView(
                children: [
                  if (_list case final list?) ..._listChildren(context, list),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _listChildren(BuildContext context, WorktreesShownList list) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return [
      if (list.statusLabel case final status?)
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
          child: Text(status, style: muted),
        ),
      for (final repo in list.repos) ...[
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 16, 16, 0),
          child: Text(
            repo.repo,
            style: theme.textTheme.titleSmall,
            overflow: TextOverflow.ellipsis,
          ),
        ),
        if (repo.note case final note?)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 0),
            child: Text(note, style: muted),
          ),
        for (final worktree in repo.worktrees)
          _WorktreeCard(
            // Keeps its fold when the status line comes or the order changes.
            key: ValueKey((repo.repo, worktree.path)),
            worktree: worktree,
            onRemove: (sessionId) =>
                _send(WorktreesIntentRemoveWorktree(sessionId: sessionId)),
            onOpenSession: widget.onOpenSession,
          ),
      ],
      if (list.emptyLabel case final empty?)
        Padding(
          padding: const EdgeInsets.all(16),
          child: Text(empty, style: muted),
        ),
    ];
  }
}

/// One worktree: its branch, path, tags and removal, with Remove worktree when
/// it can go. Its active sessions are listed; the archived ones sit behind a
/// fold, collapsed until asked for.
class _WorktreeCard extends StatefulWidget {
  const _WorktreeCard({
    required this.worktree,
    required this.onRemove,
    required this.onOpenSession,
    super.key,
  });

  final WorktreeView worktree;

  /// The user confirmed removing it, through this session.
  final void Function(String sessionId) onRemove;
  final void Function(String sessionId) onOpenSession;

  @override
  State<_WorktreeCard> createState() => _WorktreeCardState();
}

class _WorktreeCardState extends State<_WorktreeCard> {
  /// The archived sessions are listed.
  bool _expanded = false;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final worktree = widget.worktree;
    final remove = worktree.remove;
    return Card(
      margin: const EdgeInsets.fromLTRB(16, 8, 16, 0),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        worktree.branch,
                        style: theme.textTheme.bodyMedium?.merge(monoText),
                      ),
                      Text(
                        worktree.path,
                        style: muted?.merge(monoText),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                      ),
                      if (worktree.tags.isNotEmpty)
                        Padding(
                          padding: const EdgeInsets.only(top: 4),
                          child: Wrap(
                            spacing: 6,
                            runSpacing: 4,
                            children: [
                              for (final tag in worktree.tags)
                                Chip(
                                  label: Text(worktreeTagLabel(tag)),
                                  visualDensity: VisualDensity.compact,
                                ),
                            ],
                          ),
                        ),
                      if (worktree.removalLabel case final label?)
                        Text(label, style: muted),
                    ],
                  ),
                ),
                if (remove != null)
                  IconButton(
                    key: Key('remove-worktree-${remove.sessionId}'),
                    tooltip: 'Remove worktree',
                    icon: const Icon(Icons.folder_delete),
                    onPressed: () => _remove(context, remove),
                  ),
              ],
            ),
            for (final session in worktree.sessions)
              _SessionLine(
                session: session,
                onOpen: widget.onOpenSession,
                archived: false,
              ),
            if (worktree.archived.isNotEmpty)
              TextButton.icon(
                key: Key('archived-${worktree.path}'),
                onPressed: () => setState(() => _expanded = !_expanded),
                icon: Icon(_expanded ? Icons.expand_less : Icons.expand_more),
                label: Text('${worktree.archived.length} archived'),
              ),
            if (_expanded)
              for (final session in worktree.archived)
                _SessionLine(
                  session: session,
                  onOpen: widget.onOpenSession,
                  archived: true,
                ),
          ],
        ),
      ),
    );
  }

  Future<void> _remove(BuildContext context, WorktreeSessionView remove) async {
    final confirmed = await confirmRemoveWorktree(
      context,
      title: remove.title,
      branch: widget.worktree.branch,
    );
    if (confirmed) widget.onRemove(remove.sessionId);
  }
}

/// A session working in a worktree; a tap opens it. An archived one is drawn
/// muted, the fold above it already says so.
class _SessionLine extends StatelessWidget {
  const _SessionLine({
    required this.session,
    required this.onOpen,
    required this.archived,
  });

  final WorktreeSessionView session;
  final void Function(String sessionId) onOpen;
  final bool archived;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return ListTile(
      key: Key('worktree-session-${session.sessionId}'),
      dense: true,
      contentPadding: EdgeInsets.zero,
      title: Text(
        session.title,
        style: archived ? muted : null,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
      ),
      onTap: () => onOpen(session.sessionId),
    );
  }
}
