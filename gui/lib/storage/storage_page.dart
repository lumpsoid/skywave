import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/labels.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/storage/storage_kind_bar.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:skywave_gui/ui/kept.dart';

typedef StorageChannel = PageChannel<StorageShown, StorageIntent>;

/// Storage: what the server and this device keep, each as a bar by kind with
/// its totals and a reclaim button, then one list (sessions, largest blobs or
/// shell runs, the biggest first). A blob or shell run row has the blob's
/// delete and crop menu. A session row this device has opens on tap, and each
/// can be ticked for the actions in the bottom bar; the two deletes ask first.
/// The `RouteStack` holds it over Settings while it is open, and [onBack]
/// closes it.
///
/// It shows the latest storage Rust sent and sends what the user did. Which
/// rows are ticked, and what may be done to them, is Rust's.
class StoragePage extends StatefulWidget {
  const StoragePage({
    required this.link,
    required this.channel,
    required this.onBack,
    required this.onOpenSession,
    required this.onCrop,
    super.key,
  });

  final AppBarLink link;

  final StorageChannel channel;

  final VoidCallback onBack;
  final void Function(String sessionId) onOpenSession;

  /// Opens the crop page on a row's blob.
  final void Function(BlobTargetView target) onCrop;

  @override
  State<StoragePage> createState() => _StoragePageState();
}

class _StoragePageState extends State<StoragePage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<StorageShown> _subscription;

  /// The last storage Rust sent; null before the answer to `Open`.
  StorageShownStorage? _storage;

  /// Why the last intent failed, shown until the user's next one. Storage
  /// Rust sends by itself meanwhile leaves it.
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
    widget.channel.send(StorageIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() => widget.channel.send(
    StorageIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(StorageShown shown) => setState(() {
    switch (shown) {
      case StorageShownFailed(:final message):
        _failure = message;
      case final StorageShownStorage storage:
        _storage = storage;
    }
  });

  void _send(StorageIntent intent) {
    // The page may go while a question's dialog is open.
    if (!mounted) return;
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  /// Asks [question], and sends [intent] on a yes.
  Future<void> _ask(
    StorageQuestionView question, {
    required String action,
    required StorageIntent intent,
  }) async {
    final yes = await confirmIrreversible(
      context,
      question: question.text,
      action: action,
    );
    if (yes) _send(intent);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(title: const Text('Storage'), link: widget.link),
        actions: [
          ApprovalsButton(link: widget.link),
          IconButton(
            tooltip: 'Refresh',
            icon: const Icon(Icons.refresh),
            onPressed: () => _send(const StorageIntentRefresh()),
          ),
        ],
      ),
      bottomNavigationBar: switch (_storage?.selection) {
        final selection? => _selectionBar(selection),
        null => null,
      },
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // Above the list, not in it: the row that failed may be far down.
            if (_failure case final failure?) FailureNote(message: failure),
            Expanded(
              child: ListView(
                children: [
                  if (_storage case final storage?) ..._listChildren(storage),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// How many sessions are ticked, and what may be done to them.
  Widget _selectionBar(StorageSelectionView selection) {
    final remove = selection.remove;
    final everywhere = selection.deleteEverywhere;
    return Material(
      elevation: 3,
      child: SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
          child: Wrap(
            spacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text('${selection.count} selected'),
              TextButton(
                key: const Key('storage-bulk-archive'),
                onPressed: selection.archive.isEmpty
                    ? null
                    : () => _send(
                        StorageIntentArchive(sessionIds: selection.archive),
                      ),
                child: const Text('Archive'),
              ),
              TextButton(
                key: const Key('storage-bulk-remove'),
                onPressed: remove == null
                    ? null
                    : () => _ask(
                        remove,
                        action: 'Remove',
                        intent: StorageIntentRemove(
                          sessionIds: remove.sessionIds,
                        ),
                      ),
                child: const Text('Remove from this device'),
              ),
              TextButton(
                key: const Key('storage-bulk-delete'),
                onPressed: everywhere == null
                    ? null
                    : () => _ask(
                        everywhere,
                        action: 'Delete',
                        intent: StorageIntentDeleteEverywhere(
                          sessionIds: everywhere.sessionIds,
                        ),
                      ),
                child: Text(
                  'Delete everywhere',
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
              ),
              TextButton(
                key: const Key('storage-bulk-clear'),
                onPressed: () => _send(const StorageIntentClearTicks()),
                child: const Text('Clear'),
              ),
            ],
          ),
        ),
      ),
    );
  }

  List<Widget> _listChildren(StorageShownStorage storage) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final server = storage.server;
    final device = storage.device;
    final deviceStatus = storage.deviceStatusLabel;
    return [
      if (storage.statusLabel case final status?)
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
          child: Text(status, style: muted),
        ),
      if (server != null)
        Kept(
          inputs: server,
          build: () => _StoreCard(
            header: 'Server',
            scope: 'server',
            store: server,
            onReclaim: () => _send(const StorageIntentReclaimServer()),
          ),
        ),
      // Without a report too, so that a failed first read is said.
      if (device != null || deviceStatus != null)
        Kept(
          inputs: (device, deviceStatus),
          build: () => _StoreCard(
            header: 'This device',
            scope: 'device',
            note: deviceStatus,
            store: device,
            onReclaim: () => _send(const StorageIntentReclaimDevice()),
          ),
        ),
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
        child: Kept(
          inputs: storage.grouping,
          build: () => Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final grouping in StorageGroupingView.values)
                ChoiceChip(
                  key: Key('storage-grouping-${grouping.name}'),
                  label: Text(storageGroupingLabel(grouping)),
                  selected: storage.grouping == grouping,
                  onSelected: (_) =>
                      _send(StorageIntentPickGrouping(grouping: grouping)),
                ),
            ],
          ),
        ),
      ),
      if (storage.emptyLabel case final empty?)
        Padding(
          padding: const EdgeInsets.all(16),
          child: Text(empty, style: muted),
        ),
      for (final row in storage.rows) Kept(inputs: row, build: () => _row(row)),
    ];
  }

  Widget _row(StorageRowView row) {
    final session = row.session;
    return ListTile(
      leading: session == null
          ? null
          : Checkbox(
              key: Key('storage-select-${session.sessionId}'),
              value: session.ticked,
              onChanged: (on) => _send(
                StorageIntentTick(
                  sessionId: session.sessionId,
                  ticked: on ?? false,
                ),
              ),
            ),
      onTap: session != null && session.opens
          ? () => widget.onOpenSession(session.sessionId)
          : null,
      title: Text(row.label, maxLines: 1, overflow: TextOverflow.ellipsis),
      subtitle: Text(row.detail),
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(row.size, style: const TextStyle(fontWeight: FontWeight.bold)),
          if (row.target case final target?)
            BlobMenu(
              target: target,
              onCrop: (target) => widget.onCrop(target),
              onDelete: (blobId) =>
                  _send(StorageIntentDeleteBlob(blobId: blobId)),
              onDiscard: (commandId) =>
                  _send(StorageIntentDiscard(commandId: commandId)),
            ),
        ],
      ),
    );
  }
}

/// One disk's card: its bar by kind, its totals, and its reclaim line (a
/// spinner while one runs, else the button where one is offered).
class _StoreCard extends StatelessWidget {
  const _StoreCard({
    required this.header,
    required this.scope,
    required this.store,
    required this.onReclaim,
    this.note,
  });

  final String header;

  /// Names the disk in the widget keys.
  final String scope;

  /// How its report stands; null once that is fresh.
  final String? note;

  /// Null before its first report.
  final StorageStoreView? store;
  final VoidCallback onReclaim;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return Card(
      margin: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 16, 16, 0),
            child: Text(header, style: theme.textTheme.titleMedium),
          ),
          if (note case final note?)
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 4, 16, 0),
              child: Text(note, style: muted),
            ),
          if (store case final store?)
            ..._report(store, muted)
          else
            const SizedBox(height: 16),
        ],
      ),
    );
  }

  List<Widget> _report(StorageStoreView store, TextStyle? muted) => [
    StorageKindBar(kinds: store.kinds),
    for (final (i, total) in store.totals.indexed)
      ListTile(
        dense: true,
        title: Text(
          total.label,
          style: TextStyle(fontWeight: i == 0 ? FontWeight.bold : null),
        ),
        trailing: Text(
          total.value,
          style: TextStyle(fontWeight: i == 0 ? FontWeight.bold : null),
        ),
      ),
    ...switch (store.reclaim) {
      StorageReclaimViewRunning() => [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 4, 16, 12),
          child: Row(
            key: Key('storage-reclaiming-$scope'),
            children: [
              const SizedBox.square(
                dimension: 16,
                child: CircularProgressIndicator(strokeWidth: 2),
              ),
              const SizedBox(width: 8),
              Text('Reclaiming…', style: muted),
            ],
          ),
        ),
      ],
      StorageReclaimViewOffered(:final size) => [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 4, 16, 12),
          child: FilledButton.tonal(
            key: Key('storage-reclaim-$scope'),
            onPressed: onReclaim,
            child: Text('Reclaim $size'),
          ),
        ),
      ],
      // `Nothing`; rinf's classes aren't sealed.
      _ => const <Widget>[],
    },
  ];
}
