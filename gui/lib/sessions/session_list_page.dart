import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:skywave_gui/labels.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/session/look.dart' show AgentStateIcon, monoText;
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/sessions/conversation_picker.dart';
import 'package:skywave_gui/sessions/create_dialog.dart';
import 'package:skywave_gui/sessions/rename_dialog.dart';
import 'package:skywave_gui/sessions/session_row.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:skywave_gui/ui/kept.dart';

typedef SessionsChannel = PageChannel<SessionsShown, SessionsIntent>;

/// The session list, active, archived or all (the tab is Rust's, kept while
/// away), with what each row's menu does; and the sessions this device is
/// creating. Over it, the new-session prompt
/// and the conversation picker while the list Rust sent holds them.
///
/// It shows the latest list Rust sent and sends what the user did. A tap that
/// no longer matches the list is answered by Rust with the list as it is, so
/// the buttons stay enabled. Covered by another page ([onTop]), it is sent
/// nothing, and asks for the list again once it is back on top.
class SessionListPage extends StatefulWidget {
  const SessionListPage({
    required this.link,
    required this.channel,
    required this.onBackInside,
    required this.onOpenSession,
    required this.onSearch,
    required this.onSettings,
    required this.onWorktrees,
    this.onTop = true,
    super.key,
  });

  final AppBarLink link;

  final SessionsChannel channel;

  /// While [active], back on the page is [back]: on a list other than the
  /// active one, back shows the active list (`RouteStack.setBackInside`).
  final void Function(VoidCallback back, {required bool active}) onBackInside;

  /// Nothing covers the page. Under another one it shows no prompt, whose
  /// field would keep the focus.
  final bool onTop;

  /// Opens a session's page: a row's, or the one Rust named after a create.
  final ValueChanged<String> onOpenSession;

  /// Opens the search over every session.
  final VoidCallback onSearch;

  /// Opens the settings page.
  final VoidCallback onSettings;

  /// Opens the worktrees page.
  final VoidCallback onWorktrees;

  @override
  State<SessionListPage> createState() => _SessionListPageState();
}

class _SessionListPageState extends State<SessionListPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this page in `Open`, `Cover` and `Close`: a new page's `Open` can
  /// come before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<SessionsShown> _subscription;

  /// The last list Rust sent; null before the answer to `Open`. What shows
  /// the list listens to it: the page's frame is kept.
  final ValueNotifier<SessionsShownList?> _shown = ValueNotifier(null);

  /// Why the last intent failed, shown until the user's next one. Lists Rust
  /// sends by itself meanwhile leave it.
  String? _failure;

  /// The session whose new name is asked for, as its row was then.
  SessionRowView? _renaming;

  /// The last session Rust named for the page to open, opened already. Each
  /// create names another, so it is never opened twice.
  String? _opened;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  @override
  void didUpdateWidget(SessionListPage old) {
    super.didUpdateWidget(old);
    // The rename goes with what it was asked over.
    if (!widget.onTop) _renaming = null;
    if (!widget.onTop && old.onTop) {
      widget.channel.send(SessionsIntentCover(visit: _visit));
    }
    if (widget.onTop && !old.onTop) _open();
  }

  @override
  void dispose() {
    widget.onBackInside(_goBackInside, active: false);
    widget.channel.epoch.removeListener(_open);
    widget.channel.send(SessionsIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    _shown.dispose();
    super.dispose();
  }

  /// Asks for the list, if the page is on top. A covered page does it once it
  /// is back there.
  void _open() {
    if (!widget.onTop) return;
    widget.channel.send(
      SessionsIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
    );
  }

  void _onShown(SessionsShown shown) {
    switch (shown) {
      case SessionsShownFailed(:final message):
        setState(() => _failure = message);
      // The list as it was, as when the page is back on top: rebuilding for it
      // costs a frame.
      case final SessionsShownList list when list != _shown.value:
        setState(() {
          // The rename goes with the list it was asked over.
          if (list.list != _shown.value?.list) _renaming = null;
          _shown.value = list;
        });
    }
    if (shown case final SessionsShownList list) {
      widget.onBackInside(_goBackInside, active: list.canGoBack);
    }
    if (shown case SessionsShownList(:final openedId?)
        when openedId != _opened) {
      _opened = openedId;
      _openSession(openedId);
    }
  }

  void _send(SessionsIntent intent) {
    // The page may go while a row's dialog is open.
    if (!mounted) return;
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  void _openSession(String sessionId) => widget.onOpenSession(sessionId);

  void _goBackInside() => _send(const SessionsIntentBack());

  @override
  Widget build(BuildContext context) {
    final shown = _shown.value;
    final newSession = widget.onTop ? shown?.newSession : null;
    final picker = newSession?.conversations;
    final canGoBack = shown?.canGoBack ?? false;
    final canCreate = shown?.canCreate ?? false;
    final failure = newSession == null ? _failure : null;
    return Stack(
      children: [
        _SearchKey(
          onSearch: widget.onTop ? widget.onSearch : null,
          child: Kept(
            inputs: (widget.link, canGoBack, canCreate, failure),
            build: () => _Frame(
              link: widget.link,
              onBack: canGoBack ? _goBackInside : null,
              onSearch: () => widget.onSearch(),
              onWorktrees: () => widget.onWorktrees(),
              onSettings: () => widget.onSettings(),
              onCreate: canCreate
                  ? () => _send(const SessionsIntentCreateOpen())
                  : null,
              failure: failure,
              list: ValueListenableBuilder(
                valueListenable: _shown,
                builder: (context, shown, _) => _list(context, shown),
              ),
            ),
          ),
        ),
        if (newSession != null)
          CreateDialog(
            prompt: newSession.prompt,
            send: (intent) => _send(SessionsIntentCreate(intent: intent)),
            onPickConversation: () =>
                _send(const SessionsIntentConversationsOpen()),
            failure: picker == null ? _failure : null,
          ),
        if (picker != null)
          ConversationPicker(
            picker: picker,
            send: _send,
            onOpenSession: (sessionId) {
              _send(const SessionsIntentCreateClose());
              _openSession(sessionId);
            },
            failure: _failure,
          ),
        if (_renaming case final row?)
          RenameDialog(
            key: ValueKey(row.sessionId),
            initial: row.renameInitial,
            onSubmit: (name) {
              _renaming = null;
              _send(SessionsIntentRename(sessionId: row.sessionId, name: name));
            },
            onCancel: () => setState(() => _renaming = null),
          ),
      ],
    );
  }

  Widget _list(BuildContext context, SessionsShownList? shown) =>
      CustomScrollView(
        slivers: [
          if (shown != null) ...[
            SliverToBoxAdapter(
              child: Kept(
                inputs: (shown.list, shown.plain),
                build: () => _ScopeBar(
                  list: shown.list,
                  onList: (list) => _send(SessionsIntentShow(list: list)),
                  plain: shown.plain,
                  onPlain: (on) => _send(SessionsIntentSetPlain(on: on)),
                ),
              ),
            ),
            ..._listSlivers(context, shown),
          ],
          // Room for the floating button over the last row.
          const SliverToBoxAdapter(child: SizedBox(height: 88)),
        ],
      );

  List<Widget> _listSlivers(BuildContext context, SessionsShownList shown) {
    final entries = shown.plain
        ? [for (final row in shown.rows) _RowEntry(row)]
        : [
            for (final group in shown.groups) ...[
              _GroupEntry(group),
              for (final at in group.rows) _RowEntry(shown.rows[at]),
            ],
          ];
    return [
      if (shown.creating.isNotEmpty) ...[
        const SliverToBoxAdapter(child: _Header('Creating')),
        SliverList.list(
          children: [
            for (final creating in shown.creating)
              Kept(
                key: ValueKey(creating.commandId),
                inputs: creating,
                build: () => _CreatingRow(
                  creating: creating,
                  onOpen: () => _openSession(creating.sessionId),
                  onDismiss: () => _send(
                    SessionsIntentDismiss(commandId: creating.commandId),
                  ),
                ),
              ),
          ],
        ),
        const SliverToBoxAdapter(child: Divider()),
      ],
      if (shown.emptyLabel case final empty?)
        SliverToBoxAdapter(
          child: Padding(
            padding: const EdgeInsets.all(24),
            child: Text(
              empty,
              textAlign: TextAlign.center,
              style: Theme.of(context).textTheme.bodyLarge?.copyWith(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ),
        ),
      SliverList.separated(
        itemCount: entries.length,
        // A divider only between two rows; a header has none.
        separatorBuilder: (_, i) =>
            entries[i] is _RowEntry && entries[i + 1] is _RowEntry
            ? const Divider(height: 1)
            : const SizedBox.shrink(),
        itemBuilder: (context, i) => switch (entries[i]) {
          _GroupEntry(:final group) => Kept(
            key: ValueKey('group:${group.key}'),
            inputs: group.name,
            build: () => _Header(group.name),
          ),
          _RowEntry(:final row) => Kept(
            key: ValueKey(row.sessionId),
            inputs: (row, shown.nextSessionId, shown.marksArchived),
            build: () => SessionRow(
              row: row,
              nextSessionId: shown.nextSessionId,
              onOpen: () => _openSession(row.sessionId),
              onRename: () => setState(() => _renaming = row),
              send: _send,
              markArchived: shown.marksArchived,
            ),
          ),
        },
      ),
    ];
  }
}

/// The page around the [list]: its app bar, the floating New session button,
/// and why the last intent failed.
class _Frame extends StatelessWidget {
  const _Frame({
    required this.link,
    required this.onBack,
    required this.onSearch,
    required this.onWorktrees,
    required this.onSettings,
    required this.onCreate,
    required this.failure,
    required this.list,
  });

  final AppBarLink link;

  /// Null where back leaves the page: no arrow then.
  final VoidCallback? onBack;
  final VoidCallback onSearch;
  final VoidCallback onWorktrees;
  final VoidCallback onSettings;

  /// Null while no session can be started from here: no button then.
  final VoidCallback? onCreate;
  final String? failure;
  final Widget list;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: switch (onBack) {
          final onBack? => BackButton(onPressed: onBack),
          null => null,
        },
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: link),
        title: LinkTitle(title: const Text('Sessions'), link: link),
        actions: [
          IconButton(
            tooltip: 'Search (Ctrl+F)',
            icon: const Icon(Icons.search),
            onPressed: onSearch,
          ),
          ApprovalsButton(link: link),
          IconButton(
            tooltip: 'Worktrees',
            icon: const Icon(Icons.account_tree_outlined),
            onPressed: onWorktrees,
          ),
          IconButton(
            tooltip: 'Settings',
            icon: const Icon(Icons.settings),
            onPressed: onSettings,
          ),
        ],
      ),
      floatingActionButton: switch (onCreate) {
        final onCreate? => FloatingActionButton.extended(
          onPressed: onCreate,
          icon: const Icon(Icons.add),
          label: const Text('New session'),
        ),
        null => null,
      },
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // Above the list, not in it: the row that failed may be far down.
            if (failure case final failure?) FailureNote(message: failure),
            Expanded(child: list),
          ],
        ),
      ),
    );
  }
}

/// Ctrl+F on the list, wherever focus is, and it takes no focus itself: a
/// focused page would keep a dialog's field from taking focus when the dialog
/// opens over it, and a page with nothing focused never sees the key.
class _SearchKey extends StatefulWidget {
  const _SearchKey({required this.onSearch, required this.child});

  /// Null while the page is covered: the key is another page's then.
  final VoidCallback? onSearch;
  final Widget child;

  @override
  State<_SearchKey> createState() => _SearchKeyState();
}

class _SearchKeyState extends State<_SearchKey> {
  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    final onSearch = widget.onSearch;
    if (onSearch == null) return false;
    final ctrlF =
        event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.keyF &&
        HardwareKeyboard.instance.isControlPressed;
    if (ctrlF) onSearch();
    return ctrlF;
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// Which sessions the list shows (active, archived or all), and the layout
/// toggle: grouped by project, or one plain list.
class _ScopeBar extends StatelessWidget {
  const _ScopeBar({
    required this.list,
    required this.onList,
    required this.plain,
    required this.onPlain,
  });

  final ListKindView list;
  final void Function(ListKindView list) onList;

  /// The rows are one plain list.
  final bool plain;
  final void Function(bool on) onPlain;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 4),
      child: Row(
        children: [
          Expanded(
            child: Align(
              alignment: Alignment.centerLeft,
              child: SegmentedButton<ListKindView>(
                showSelectedIcon: false,
                segments: [
                  for (final kind in ListKindView.values)
                    ButtonSegment(
                      value: kind,
                      label: Text(listKindLabel(kind)),
                    ),
                ],
                selected: {list},
                onSelectionChanged: (selected) => onList(selected.first),
              ),
            ),
          ),
          IconButton(
            key: const Key('list-grouped'),
            tooltip: 'Group by project',
            isSelected: !plain,
            icon: const Icon(Icons.workspaces_outline),
            selectedIcon: const Icon(Icons.workspaces),
            onPressed: () => onPlain(!plain),
          ),
        ],
      ),
    );
  }
}

/// One line of the rows sliver: the header that opens a group, or a row.
sealed class _Entry {
  const _Entry();
}

final class _GroupEntry extends _Entry {
  const _GroupEntry(this.group);

  final SessionGroupView group;
}

final class _RowEntry extends _Entry {
  const _RowEntry(this.row);

  final SessionRowView row;
}

class _Header extends StatelessWidget {
  const _Header(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 16, 16, 4),
      child: Text(
        text,
        style: theme.textTheme.titleSmall?.copyWith(
          color: theme.colorScheme.primary,
        ),
      ),
    );
  }
}

/// A session this device asked for that is not in the replica yet: how
/// the request stands, and Dismiss for a refused one.
class _CreatingRow extends StatelessWidget {
  const _CreatingRow({
    required this.creating,
    required this.onOpen,
    required this.onDismiss,
  });

  final CreatingView creating;
  final VoidCallback onOpen;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final failed = creating.note.failed;
    return ListTile(
      leading: failed
          ? Icon(Icons.error_outline, color: colors.error)
          : const AgentStateIcon(state: AgentState.creating),
      title: Text(
        creating.workdir,
        style: monoText,
        overflow: TextOverflow.ellipsis,
      ),
      subtitle: Text(
        creating.note.label,
        style: failed ? TextStyle(color: colors.error) : null,
      ),
      trailing: creating.dismissable
          ? TextButton(onPressed: onDismiss, child: const Text('Dismiss'))
          : null,
      onTap: onOpen,
    );
  }
}
