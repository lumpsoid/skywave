import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:skywave_gui/ui/kept.dart';
import 'package:skywave_gui/workdir/workdir_files.dart';

typedef WorkdirChannel = PageChannel<WorkdirShown, WorkdirIntent>;

typedef _Send = void Function(WorkdirIntent intent);

/// A session's workdir: its git changes and a changed file's diff (Changes),
/// its newest commits (Commits), or its files and one file's content (Files),
/// with the files downloaded from it and pushed into it. Rust reads each pane
/// on request and keeps the answer, so what was read shows offline; this lays
/// out what it worded. The diff or file shown is capped; "Open" opens the whole
/// downloaded file. A file's open action downloads it afresh, and Rust says
/// when it is here to open with the system's handler for its name. A file to
/// push is picked here; Rust proposes where it lands, and the user edits that
/// before the push is sent.
/// The `RouteStack` holds the page over its session while it is open.
class WorkdirPage extends StatefulWidget {
  const WorkdirPage({
    required this.channel,
    required this.text,
    required this.link,
    required this.sessionId,
    required this.onBack,
    required this.onBackInside,
    required this.files,
    super.key,
  });

  final WorkdirChannel channel;

  /// The text of the diff or file shown, sent once ahead of the first screen
  /// that names it, so that no other screen carries it.
  final Stream<WorkdirTextShown> text;
  final AppBarLink link;

  /// How files are opened, saved and picked on this device.
  final WorkdirFiles files;

  /// The session shown, the same for the page's life.
  final String sessionId;

  /// Goes back: inside the page or out of it (`RouteStack.back`).
  final VoidCallback onBack;

  /// Told what goes back inside the page, and whether there is anywhere to go
  /// (`RouteStack.setBackInside`).
  final void Function(VoidCallback back, {required bool active}) onBackInside;

  @override
  State<WorkdirPage> createState() => _WorkdirPageState();
}

class _WorkdirPageState extends State<WorkdirPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: opened again during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<WorkdirShown> _subscription;
  late final StreamSubscription<WorkdirTextShown> _texts;

  /// The last screen Rust sent; null before the answer to `Open`.
  WorkdirScreen? _screen;

  /// The last text Rust sent, shown while the screen names its blob.
  WorkdirTextShown? _text;

  /// Why the last thing the user asked for failed, shown until the next.
  String? _failure;

  /// The number of the last file Rust had opened: a screen sent again opens
  /// nothing. Rust counts from 1 after each `Open`.
  int _lastOpened = 0;

  /// The number of the last push Rust proposed: a screen sent again asks
  /// nothing. Rust counts from 1 after each `Open`.
  int _lastProposed = 0;

  @override
  void initState() {
    super.initState();
    _subscription = widget.channel.shown.listen(_onShown);
    _texts = widget.text.listen(_onText);
    widget.channel.epoch.addListener(_open);
    _open();
  }

  @override
  void dispose() {
    widget.onBackInside(_goBackInside, active: false);
    widget.channel.epoch.removeListener(_open);
    widget.channel.send(WorkdirIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    unawaited(_texts.cancel());
    super.dispose();
  }

  void _open() {
    _lastOpened = 0;
    _lastProposed = 0;
    widget.channel.send(
      WorkdirIntentOpen(
        epoch: widget.channel.epoch.value,
        visit: _visit,
        sessionId: widget.sessionId,
      ),
    );
  }

  /// Keeps the text for the screen that names it, which comes next and draws
  /// it.
  void _onText(WorkdirTextShown text) {
    if (text.sessionId == widget.sessionId) _text = text;
  }

  void _onShown(WorkdirShown shown) {
    switch (shown) {
      case WorkdirShownFailed(:final message):
        setState(() => _failure = message);
      // Another session's is for the page that took this one's place.
      case WorkdirShownWorkdir(:final workdir)
          when workdir.sessionId == widget.sessionId:
        setState(() => _screen = workdir);
        widget.onBackInside(_goBackInside, active: workdir.canGoBack);
        if (workdir.opened case final file? when file.number > _lastOpened) {
          _lastOpened = file.number;
          _openFile(file);
        }
        if (workdir.pushProposal case final proposal?
            when proposal.number > _lastProposed) {
          _lastProposed = proposal.number;
          unawaited(_askTarget(proposal));
        }
    }
  }

  void _send(WorkdirIntent intent) {
    if (!mounted) return;
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  void _goBackInside() => _send(const WorkdirIntentBack());

  void _show(WorkdirPaneKind pane) =>
      _send(WorkdirIntentShow(pane: pane, path: '', untracked: false));

  /// Opens the file Rust downloaded for the user's tap.
  void _openFile(WorkdirOpenedFile file) {
    if (file.staleLabel case final stale?) setState(() => _failure = stale);
    unawaited(
      _try(
        () => widget.files.open(source: file.path, name: file.name),
        failed: (reason) =>
            WorkdirIntentOpenFailed(file: file.name, reason: reason),
      ),
    );
  }

  /// Runs what the user asked of the system. A failure goes to Rust as
  /// [failed] of the system's reason, and Rust answers with why.
  Future<void> _try(
    Future<void> Function() act, {
    required WorkdirIntent Function(String reason) failed,
  }) async {
    try {
      await act();
    } catch (error) {
      _send(failed('$error'));
    }
  }

  void _openText(String source, String path) {
    setState(() => _failure = null);
    unawaited(
      _try(
        () => widget.files.openText(source),
        failed: (reason) => WorkdirIntentOpenFailed(file: path, reason: reason),
      ),
    );
  }

  void _openDownload(WorkdirDownloadRow row, String source) {
    setState(() => _failure = null);
    unawaited(
      _try(
        () => widget.files.open(source: source, name: row.name),
        failed: (reason) =>
            WorkdirIntentOpenFailed(file: row.path, reason: reason),
      ),
    );
  }

  void _saveDownload(WorkdirDownloadRow row, String source) {
    setState(() => _failure = null);
    unawaited(
      // The save dialog closing is the acknowledgement: nothing to dismiss.
      _try(
        () => widget.files.save(source: source, name: row.name),
        failed: (reason) =>
            WorkdirIntentSaveFailed(file: row.path, reason: reason),
      ),
    );
  }

  /// Picks the file to push; Rust answers with where it would land.
  Future<void> _pick() async {
    final source = await widget.files.pick();
    if (source != null) _send(WorkdirIntentPushPicked(source: source));
  }

  /// Asks where the file Rust proposed lands, then sends the push. Nothing is
  /// sent when the dialog is cancelled.
  Future<void> _askTarget(WorkdirPushProposal proposal) async {
    if (!mounted) return;
    final target = await showDialog<String>(
      context: context,
      builder: (context) =>
          _TargetDialog(proposal: proposal.path, problem: proposal.problem),
    );
    if (target == null) return;
    _send(WorkdirIntentPush(source: proposal.source, path: target));
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(color: colors.muted);
    final screen = _screen;
    final workdir = screen?.workdir;
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(
          title: Text(
            screen?.title ?? 'Workdir',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
          subtitle: workdir == null
              ? null
              : Text(
                  workdir,
                  style: muted,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
          link: widget.link,
        ),
        actions: [
          ApprovalsButton(link: widget.link),
          if (screen != null && screen.pane == WorkdirPaneKind.file)
            IconButton(
              key: const ValueKey('workdir-open-file'),
              tooltip: 'Open with the system',
              icon: const Icon(Icons.open_in_new),
              onPressed: () => _send(WorkdirIntentOpenFile(path: screen.path)),
            ),
          if (screen != null && screen.pane == WorkdirPaneKind.file)
            IconButton(
              tooltip: 'Download file',
              icon: const Icon(Icons.download_outlined),
              onPressed: () => _send(WorkdirIntentDownload(path: screen.path)),
            ),
          if (screen != null && screen.pane == WorkdirPaneKind.dir)
            IconButton(
              key: const ValueKey('workdir-push'),
              tooltip: 'Push a file here',
              icon: const Icon(Icons.upload_file_outlined),
              onPressed: () => unawaited(_pick()),
            ),
          IconButton(
            tooltip: 'Refresh',
            icon: const Icon(Icons.refresh),
            onPressed: () => _send(const WorkdirIntentRefresh()),
          ),
        ],
      ),
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_failure case final failure?) FailureNote(message: failure),
            if (screen != null) ..._children(context, screen),
          ],
        ),
      ),
    );
  }

  List<Widget> _children(BuildContext context, WorkdirScreen screen) {
    final text = _text;
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final fetch = screen.fetchLabel;
    final onChanges =
        screen.pane == WorkdirPaneKind.changes ||
        screen.pane == WorkdirPaneKind.diff;
    final onCommits = screen.pane == WorkdirPaneKind.commits;
    return [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
        child: Kept(
          inputs: (onChanges, onCommits),
          build: () => Wrap(
            spacing: 8,
            children: [
              ChoiceChip(
                key: const Key('workdir-tab-changes'),
                label: const Text('Changes'),
                selected: onChanges,
                onSelected: (_) => _show(WorkdirPaneKind.changes),
              ),
              ChoiceChip(
                key: const Key('workdir-tab-commits'),
                label: const Text('Commits'),
                selected: onCommits,
                onSelected: (_) => _show(WorkdirPaneKind.commits),
              ),
              ChoiceChip(
                key: const Key('workdir-tab-files'),
                label: const Text('Files'),
                selected: !onChanges && !onCommits,
                onSelected: (_) => _send(const WorkdirIntentShowFiles()),
              ),
            ],
          ),
        ),
      ),
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
        child: Text.rich(
          TextSpan(
            text: screen.header,
            style: theme.textTheme.bodyMedium?.copyWith(
              fontWeight: FontWeight.w600,
            ),
            children: [
              if (fetch != null)
                TextSpan(
                  text: ' · $fetch',
                  style: TextStyle(
                    fontWeight: FontWeight.normal,
                    color: screen.fetchFailed
                        ? theme.colorScheme.error
                        : colors.warning,
                  ),
                ),
            ],
          ),
        ),
      ),
      const Divider(height: 1),
      Expanded(
        child: switch (screen.pane) {
          WorkdirPaneKind.changes ||
          WorkdirPaneKind.commits ||
          WorkdirPaneKind.dir => _ListPane(screen: screen, send: _send),
          WorkdirPaneKind.diff || WorkdirPaneKind.file => _TextPane(
            screen: screen,
            text: text?.blobId == screen.content?.textBlob ? text : null,
            onOpen: _openText,
            send: _send,
          ),
        },
      ),
      if (screen.downloads.isNotEmpty) ...[
        const Divider(height: 1),
        _DownloadsPanel(
          downloads: screen.downloads,
          onOpen: _openDownload,
          onSave: _saveDownload,
          send: _send,
        ),
      ],
      if (screen.pushes.isNotEmpty) ...[
        const Divider(height: 1),
        _PushesPanel(pushes: screen.pushes, send: _send),
      ],
    ];
  }
}

/// The changed files, the commits, or a directory's entries; the pane's
/// wording and notes beneath them.
class _ListPane extends StatelessWidget {
  const _ListPane({required this.screen, required this.send});

  final WorkdirScreen screen;
  final _Send send;

  @override
  Widget build(BuildContext context) {
    final colors = SkyColors.of(context);
    final muted = Theme.of(context).textTheme.bodySmall
        ?.copyWith(color: colors.muted);
    final wording = screen.wording;
    return ListView(
      children: [
        for (final row in screen.changes) _ChangeTile(row: row, send: send),
        for (final row in screen.commits) _CommitTile(row: row),
        if (screen.canGoUp)
          ListTile(
            dense: true,
            leading: const Icon(Icons.drive_folder_upload_outlined),
            title: const Text('../'),
            onTap: () => send(const WorkdirIntentBack()),
          ),
        for (final entry in screen.entries)
          Kept(
            inputs: entry,
            build: () => _EntryTile(entry: entry, send: send),
          ),
        if (wording != null)
          Padding(
            padding: const EdgeInsets.all(16),
            child: Text(wording, style: muted),
          ),
        for (final note in screen.notes)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
            child: Text(note, style: muted),
          ),
      ],
    );
  }
}

/// The downloads this session started, one row each in the core's order: the
/// path, its one line of progress or outcome, then Cancel while it is under
/// way, Open (with the system's handler for its name) and Save… once the file
/// is on this device, Retry when the download failed,
/// or Download to resume one that was stopped.
class _DownloadsPanel extends StatelessWidget {
  const _DownloadsPanel({
    required this.downloads,
    required this.onOpen,
    required this.onSave,
    required this.send,
  });

  final List<WorkdirDownloadRow> downloads;

  /// Each takes the row and its file on this device.
  final void Function(WorkdirDownloadRow row, String source) onOpen;
  final void Function(WorkdirDownloadRow row, String source) onSave;
  final _Send send;

  @override
  Widget build(BuildContext context) {
    final colors = SkyColors.of(context);
    final muted = Theme.of(context).textTheme.bodySmall
        ?.copyWith(color: colors.muted);
    return ConstrainedBox(
      constraints: const BoxConstraints(maxHeight: 160),
      child: ListView(
        shrinkWrap: true,
        children: [
          for (final row in downloads)
            ListTile(
              dense: true,
              title: Text(row.path),
              subtitle: Text(row.label, style: muted),
              trailing: _action(row),
            ),
        ],
      ),
    );
  }

  Widget? _action(WorkdirDownloadRow row) {
    if (row.canCancel) {
      return TextButton(
        key: ValueKey('download-cancel-${row.path}'),
        onPressed: () => send(WorkdirIntentCancelDownload(path: row.path)),
        child: const Text('Cancel'),
      );
    }
    final localPath = row.localPath;
    if (localPath != null) {
      return Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          TextButton(
            key: ValueKey('download-open-${row.path}'),
            onPressed: () => onOpen(row, localPath),
            child: const Text('Open'),
          ),
          TextButton(
            onPressed: () => onSave(row, localPath),
            child: const Text('Save…'),
          ),
        ],
      );
    }
    if (row.failed) {
      return TextButton(
        onPressed: () => send(WorkdirIntentDownload(path: row.path)),
        child: const Text('Retry'),
      );
    }
    if (row.blob case final blob? when blob.canDownload) {
      return TextButton(
        key: ValueKey('download-resume-${row.path}'),
        onPressed: () => send(WorkdirIntentDownloadBlob(blobId: blob.blobId)),
        child: const Text('Download'),
      );
    }
    return null;
  }
}

/// Edits the path a file is pushed to: pops the trimmed text, or null when
/// cancelled.
class _TargetDialog extends StatefulWidget {
  const _TargetDialog({required this.proposal, required this.problem});

  final String proposal;

  /// Why the path entered before was refused, under the field.
  final String? problem;

  @override
  State<_TargetDialog> createState() => _TargetDialogState();
}

class _TargetDialogState extends State<_TargetDialog> {
  late final _target = TextEditingController(text: widget.proposal);

  @override
  void dispose() {
    _target.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('Push into the workdir'),
      content: SizedBox(
        width: 420,
        child: TextField(
          key: const Key('push-target-field'),
          controller: _target,
          autofocus: true,
          decoration: InputDecoration(
            labelText: 'Path in the workdir',
            errorText: widget.problem,
          ),
        ),
      ),
      actions: [
        TextButton(
          key: const Key('push-target-cancel'),
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        FilledButton(
          key: const Key('push-target-ok'),
          onPressed: () => Navigator.of(context).pop(_target.text.trim()),
          child: const Text('Push'),
        ),
      ],
    );
  }
}

/// The pushes this session started, one row each: the path, its one line of
/// progress or outcome, then Cancel while it pushes, Replace… when a different
/// file is already at the path (asked first), or Retry when the push failed or
/// was cancelled.
class _PushesPanel extends StatelessWidget {
  const _PushesPanel({required this.pushes, required this.send});

  final List<WorkdirPushRow> pushes;
  final _Send send;

  @override
  Widget build(BuildContext context) {
    final colors = SkyColors.of(context);
    final muted = Theme.of(context).textTheme.bodySmall
        ?.copyWith(color: colors.muted);
    return ConstrainedBox(
      constraints: const BoxConstraints(maxHeight: 160),
      child: ListView(
        shrinkWrap: true,
        children: [
          for (final row in pushes)
            ListTile(
              dense: true,
              title: Text(row.path),
              subtitle: Text(row.label, style: muted),
              trailing: _action(context, row),
            ),
        ],
      ),
    );
  }

  Widget? _action(BuildContext context, WorkdirPushRow row) {
    if (row.canCancel) {
      return TextButton(
        key: ValueKey('push-cancel-${row.path}'),
        onPressed: () => send(WorkdirIntentCancelPush(path: row.path)),
        child: const Text('Cancel'),
      );
    }
    if (row.existingSha256 != null) {
      return TextButton(
        onPressed: () => _replace(context, row),
        child: const Text('Replace…'),
      );
    }
    if (row.failed) {
      return TextButton(
        onPressed: () =>
            send(WorkdirIntentPush(source: row.source, path: row.path)),
        child: const Text('Retry'),
      );
    }
    return null;
  }

  /// Replaces the file at the row's path only after the user confirms.
  Future<void> _replace(BuildContext context, WorkdirPushRow row) async {
    final yes = await confirmIrreversible(
      context,
      question: 'Replace ${row.path} in the workdir with ${row.name}?',
      action: 'Replace',
    );
    if (yes) {
      send(
        WorkdirIntentPush(
          source: row.source,
          path: row.path,
          replace: row.existingSha256,
        ),
      );
    }
  }
}

/// One entry of a directory: a tap shows it; a file has its open and download
/// buttons.
class _EntryTile extends StatelessWidget {
  const _EntryTile({required this.entry, required this.send});

  final WorkdirEntryRow entry;
  final _Send send;

  @override
  Widget build(BuildContext context) {
    final muted = Theme.of(context).textTheme.bodySmall
        ?.copyWith(color: SkyColors.of(context).muted);
    final detail = entry.detail;
    return ListTile(
      dense: true,
      leading: Icon(
        entry.opens == WorkdirPaneKind.dir
            ? Icons.folder_outlined
            : Icons.description_outlined,
      ),
      title: Text(entry.name),
      trailing: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (detail != null) Text(detail, style: muted),
          if (entry.opens == WorkdirPaneKind.file)
            IconButton(
              key: ValueKey('workdir-open-${entry.path}'),
              tooltip: 'Open',
              icon: const Icon(Icons.open_in_new),
              onPressed: () => send(WorkdirIntentOpenFile(path: entry.path)),
            ),
          if (entry.opens == WorkdirPaneKind.file)
            IconButton(
              key: ValueKey('workdir-download-${entry.path}'),
              tooltip: 'Download',
              icon: const Icon(Icons.download_outlined),
              onPressed: () => send(WorkdirIntentDownload(path: entry.path)),
            ),
        ],
      ),
      onTap: () => send(
        WorkdirIntentShow(
          pane: entry.opens,
          path: entry.path,
          untracked: false,
        ),
      ),
    );
  }
}

/// One changed file: its mark coloured by how it changed, its path, its
/// line counts.
class _ChangeTile extends StatelessWidget {
  const _ChangeTile({required this.row, required this.send});

  final WorkdirChangeRow row;
  final _Send send;

  @override
  Widget build(BuildContext context) {
    final colors = SkyColors.of(context);
    final scheme = Theme.of(context).colorScheme;
    final color = switch (row.change) {
      WorkdirChangeKind.added || WorkdirChangeKind.untracked => colors.success,
      WorkdirChangeKind.deleted || WorkdirChangeKind.conflicted => scheme.error,
      WorkdirChangeKind.modified ||
      WorkdirChangeKind.typeChanged => colors.warning,
      WorkdirChangeKind.renamed => scheme.primary,
    };
    final from = row.from;
    final counts = row.countsLabel;
    return ListTile(
      dense: true,
      leading: Tooltip(
        message: row.changeLabel,
        child: Text(
          row.mark,
          style: TextStyle(
            fontFamily: monoFamily,
            fontFamilyFallback: monoFallback,
            fontWeight: FontWeight.bold,
            color: color,
          ),
        ),
      ),
      title: Text(row.pathLabel),
      subtitle: from == null ? null : Text('from $from'),
      trailing: counts == null
          ? null
          : Text(counts, style: TextStyle(color: colors.muted)),
      onTap: () => send(
        WorkdirIntentShow(
          pane: WorkdirPaneKind.diff,
          path: row.path,
          untracked: row.untracked,
        ),
      ),
    );
  }
}

/// One commit: its short sha, subject, author and age.
class _CommitTile extends StatelessWidget {
  const _CommitTile({required this.row});

  final WorkdirCommitRow row;

  @override
  Widget build(BuildContext context) {
    final colors = SkyColors.of(context);
    final time = row.timeLabel;
    return ListTile(
      dense: true,
      leading: Text(
        row.short,
        style: TextStyle(
          fontFamily: monoFamily,
          fontFamilyFallback: monoFallback,
          color: colors.muted,
        ),
      ),
      title: Text(row.subject),
      subtitle: Text(time == null ? row.author : '${row.author} · $time'),
    );
  }
}

/// A diff coloured by line kind, or a file with line numbers, from its
/// downloaded blob; its download and an Open button above it.
class _TextPane extends StatelessWidget {
  const _TextPane({
    required this.screen,
    required this.text,
    required this.onOpen,
    required this.send,
  });

  final WorkdirScreen screen;

  /// The text the screen names, or null while it names none.
  final WorkdirTextShown? text;

  /// Opens the whole file on this device, of a path in the workdir.
  final void Function(String source, String path) onOpen;
  final _Send send;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(color: colors.muted);
    final wording = screen.wording;
    final content = screen.content;
    if (content == null) {
      return ListView(
        children: [
          if (wording != null)
            Padding(
              padding: const EdgeInsets.all(16),
              child: Text(wording, style: muted),
            ),
        ],
      );
    }
    final blob = content.blob;
    final error = content.error;
    final cut = text?.cut;
    final numbered = screen.pane == WorkdirPaneKind.file;
    final lines = text?.lines ?? const <WorkdirLine>[];
    final width = '${lines.length}'.length;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
          child: Wrap(
            spacing: 8,
            runSpacing: 4,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text(blob.label, style: muted),
              if (blob.canDownload)
                TextButton.icon(
                  icon: const Icon(Icons.download, size: 18),
                  label: const Text('Download'),
                  onPressed: () =>
                      send(WorkdirIntentDownloadBlob(blobId: blob.blobId)),
                ),
              if (content.localPath case final source?)
                TextButton.icon(
                  icon: const Icon(Icons.open_in_new, size: 18),
                  label: const Text('Open'),
                  onPressed: () => onOpen(source, screen.path),
                ),
              if (cut != null)
                Text(cut, style: muted?.copyWith(fontStyle: FontStyle.italic)),
            ],
          ),
        ),
        if (error != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 4),
            child: Text(
              error,
              style: TextStyle(color: theme.colorScheme.error),
            ),
          ),
        Expanded(
          child: SelectionArea(
            child: ListView.builder(
              padding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
              itemCount: lines.length,
              itemBuilder: (context, i) {
                final line = lines[i];
                final number = numbered ? '${i + 1}'.padLeft(width) : null;
                return Kept(
                  inputs: (line, number),
                  build: () => _TextLine(line: line, number: number),
                );
              },
            ),
          ),
        ),
      ],
    );
  }
}

/// One line of a diff, coloured by its kind, or of a file, after its
/// [number].
class _TextLine extends StatelessWidget {
  const _TextLine({required this.line, required this.number});

  final WorkdirLine line;

  /// Padded to the width of the file's last; null in a diff.
  final String? number;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final base = theme.textTheme.bodySmall!.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
      height: 1.35,
      color: theme.colorScheme.onSurface,
    );
    final selectable = _SelectableLine(
      text: line.text,
      style: _style(line.kind, base, colors),
    );
    final number = this.number;
    if (number == null) return selectable;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SelectionContainer.disabled(
          child: Text('$number  ', style: base.copyWith(color: colors.muted)),
        ),
        Expanded(child: selectable),
      ],
    );
  }

  /// A line's style by its kind, as the timeline colours a diff.
  static TextStyle _style(
    WorkdirLineKind kind,
    TextStyle base,
    SkyColors colors,
  ) => switch (kind) {
    WorkdirLineKind.fileHeader => colors.line(LineStyle.fileHeader, base),
    WorkdirLineKind.hunk => colors.line(LineStyle.hunk, base),
    WorkdirLineKind.added => colors.line(LineStyle.added, base),
    WorkdirLineKind.removed => colors.line(LineStyle.removed, base),
    WorkdirLineKind.meta => base.copyWith(color: colors.muted),
    WorkdirLineKind.context || WorkdirLineKind.plain => base,
  };
}

/// One line of a file or diff as its own selection container, so a copy ends
/// the line with a newline. A scrollable joins its children's selected text
/// with nothing, which would run the copied lines together.
class _SelectableLine extends StatefulWidget {
  const _SelectableLine({required this.text, required this.style});

  final String text;
  final TextStyle style;

  /// What a blank line shows: an empty `Text` has nothing to select, so a
  /// copy would skip the line. A zero-width space is selectable and takes
  /// the same height; the delegate drops it from the copy.
  static const blank = '\u{200B}';

  @override
  State<_SelectableLine> createState() => _SelectableLineState();
}

class _SelectableLineState extends State<_SelectableLine> {
  final _delegate = _LineSelectionDelegate();

  @override
  void dispose() {
    _delegate.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    _delegate.isBlank = widget.text.isEmpty;
    return SelectionContainer(
      delegate: _delegate,
      child: Text(
        widget.text.isEmpty ? _SelectableLine.blank : widget.text,
        style: widget.style,
      ),
    );
  }
}

/// Selects its one line and ends the copied text with `\n` when the
/// selection reaches the end of the line, not when it stops inside it.
class _LineSelectionDelegate extends MultiSelectableSelectionContainerDelegate {
  bool isBlank = false;

  @override
  SelectedContent? getSelectedContent() {
    final range = getSelection();
    if (range == null) {
      return null;
    }
    final copied = super.getSelectedContent()?.plainText ?? '';
    final text = isBlank
        ? copied.replaceAll(_SelectableLine.blank, '')
        : copied;
    final reachesEnd =
        range.startOffset >= contentLength || range.endOffset >= contentLength;
    return SelectedContent(plainText: reachesEnd ? '$text\n' : text);
  }

  @override
  void ensureChildUpdated(Selectable selectable) {}
}
