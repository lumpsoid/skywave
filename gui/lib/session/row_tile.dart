import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/crop/blob_menu.dart';
import 'package:skywave_gui/labels.dart';
import 'package:skywave_gui/session/highlight.dart';
import 'package:skywave_gui/session/images.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/safety_feedback.dart';
import 'package:skywave_gui/session/section_block.dart';
import 'package:skywave_gui/session/snippets.dart';
import 'package:skywave_gui/session/trust_command.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// One timeline row as Rust sent it: the turn separator or "new" rule
/// above it, its time, then the item by kind, with its content sections.
/// A tap selects it and expands or collapses it; a long press or right
/// click opens its menu of what the row offers (copy, save as snippet,
/// safety feedback, trust command, download, edit or discard, dismiss; Read,
/// which opens the reader, on an agent message worth it). A message's text
/// selects, with its own menu.
/// A call that starts a subagent has an
/// Open that shows the subagent's own steps. Every action is a session page
/// intent, which Rust refuses unless the row still offers it.
class RowTile extends StatelessWidget {
  const RowTile({
    required this.sessionId,
    required this.row,
    required this.sendSession,
    required this.onSubagent,
    required this.onCrop,
    required this.onRead,
    required this.onRecreate,
    required this.links,
    this.note,
    this.hit,
    this.current = false,
    this.currentLine,
    this.currentLineKey,
    super.key,
  });

  /// The session the row is of.
  final String sessionId;
  final TimelineRow row;
  final ValueChanged<SessionIntent> sendSession;

  /// Shows the steps of the subagent that a call started.
  final ValueChanged<String> onSubagent;

  /// Opens the crop page on an output.
  final void Function(BlobTargetView target) onCrop;

  /// Opens the reader on this row.
  final VoidCallback onRead;

  /// Reopens the prompt of a session this device failed to create.
  final VoidCallback onRecreate;

  /// Where a link in the row's text that did not open is told.
  final LinkFailures links;

  /// What the user's last action on this row came to (`copied 4.0 KiB`),
  /// shown under it until their next intent.
  final String? note;

  /// Where the search matches in this row.
  final TimelineHit? hit;

  /// The current search match is in this row.
  final bool current;

  /// The blob line of the current match, and the key that marks it.
  final int? currentLine;
  final Key? currentLineKey;

  /// Folds or unfolds the row, as its offer says; nothing without one.
  void _tap() {
    final key = row.key;
    final intent = switch (row.offers.fold) {
      null => null,
      RowFold.expand => SessionIntentExpandItem(sessionId: sessionId, key: key),
      RowFold.collapse => SessionIntentCollapseItem(
        sessionId: sessionId,
        key: key,
      ),
      RowFold.unfoldSteps => SessionIntentUnfoldSteps(
        sessionId: sessionId,
        key: key,
        unfold: true,
      ),
      RowFold.foldSteps => SessionIntentUnfoldSteps(
        sessionId: sessionId,
        key: key,
        unfold: false,
      ),
    };
    if (intent != null) sendSession(intent);
  }

  /// Takes back what the row has on its way, or dismisses it.
  void _discard() {
    if (_takenBack(row) case final commandId?) _discardCommand(commandId);
  }

  void _discardCommand(String commandId) => sendSession(
    SessionIntentDiscard(sessionId: sessionId, commandId: commandId),
  );

  Future<void> _menu(BuildContext context, Offset at) async {
    final items = _menuItems();
    if (items.isEmpty) return;
    final overlay =
        Overlay.of(context).context.findRenderObject()! as RenderBox;
    final choice = await showMenu<_Choice>(
      context: context,
      position: RelativeRect.fromRect(
        at & const Size(1, 1),
        Offset.zero & overlay.size,
      ),
      items: [
        for (final (label, icon, choice) in items)
          PopupMenuItem(
            value: choice,
            child: ListTile(
              dense: true,
              contentPadding: EdgeInsets.zero,
              leading: Icon(icon, size: 20),
              title: Text(label),
            ),
          ),
      ],
    );
    if (!context.mounted) return;
    switch (choice) {
      case null:
        return;
      case _Read():
        onRead();
      case _Send(:final intent):
        await _sendChosen(context, intent);
    }
  }

  /// Sends the intent chosen in the menu, asking first for what it needs.
  Future<void> _sendChosen(BuildContext context, SessionIntent chosen) async {
    if (chosen is SessionIntentSaveSnippet) {
      // The name comes first; the menu only says which message.
      final name = await askSnippetName(context);
      if (name != null) sendSession(chosen.copyWith(name: name));
    } else if (chosen is SessionIntentSafetyCheckFeedback) {
      // The note comes first; the menu only says which judgment.
      final judgment = row.tool?.feedback?.judgment;
      if (judgment == null) return;
      final text = await askSafetyFeedbackNote(context, judgment);
      if (text != null) {
        sendSession(chosen.copyWith(note: () => text.isEmpty ? null : text));
      }
    } else if (chosen is SessionIntentTrustCommand) {
      // The prefixes come first; the menu only says which row. Each one the
      // person keeps is its own rule.
      final rules = await askTrustCommand(
        context,
        row.tool?.ruleCandidates ?? const <List<String>>[],
        confirmLabel: 'Trust',
      );
      for (final words in rules ?? const <List<String>>[]) {
        sendSession(chosen.copyWith(words: words));
      }
    } else {
      sendSession(chosen);
    }
  }

  List<(String, IconData, _Choice)> _menuItems() {
    return [
      // First: the way to read a long message whole.
      if (row.readable) ('Read', Icons.chrome_reader_mode_outlined, _Read()),
      for (final (label, icon, intent) in _intentItems())
        (label, icon, _Send(intent)),
    ];
  }

  /// The menu's entries that send an intent: what the row offers.
  List<(String, IconData, SessionIntent)> _intentItems() {
    final key = row.key;
    final offers = row.offers;
    return [
      if (offers.copy case final copy?)
        (
          copyOfferLabel(copy),
          Icons.copy,
          SessionIntentCopy(
            sessionId: sessionId,
            key: key,
            what: CopyWhat.main,
          ),
        ),
      if (offers.snippet)
        (
          'Save as snippet',
          Icons.bookmark_add_outlined,
          SessionIntentSaveSnippet(sessionId: sessionId, key: key, name: ''),
        ),
      if (offers.copyCall)
        (
          'Copy call',
          Icons.data_object,
          SessionIntentCopy(
            sessionId: sessionId,
            key: key,
            what: CopyWhat.call,
          ),
        ),
      if (row.tool?.feedback case final feedback?)
        (
          'Safety feedback…',
          Icons.flag_outlined,
          SessionIntentSafetyCheckFeedback(
            sessionId: sessionId,
            call: feedback.call,
            note: null,
          ),
        ),
      if (row.tool?.ruleCandidates case final candidates?
          when candidates.isNotEmpty)
        (
          'Trust command…',
          Icons.verified_user_outlined,
          SessionIntentTrustCommand(sessionId: sessionId, words: const []),
        ),
      // A steps row's fold is its tap only.
      ...switch (offers.fold) {
        RowFold.expand => [
          (
            'Expand',
            Icons.unfold_more,
            SessionIntentExpandItem(sessionId: sessionId, key: key),
          ),
          (
            'Download',
            Icons.download,
            SessionIntentDownloadItem(sessionId: sessionId, key: key),
          ),
        ],
        RowFold.collapse => [
          (
            'Collapse',
            Icons.unfold_less,
            SessionIntentCollapseItem(sessionId: sessionId, key: key),
          ),
        ],
        RowFold.unfoldSteps || RowFold.foldSteps || null => const [],
      },
      if (_messageTakenBack(row) case final commandId?) ...[
        (
          'Edit queued',
          Icons.edit,
          SessionIntentEditQueued(sessionId: sessionId, commandId: commandId),
        ),
        (
          'Discard',
          Icons.delete_outline,
          SessionIntentDiscard(sessionId: sessionId, commandId: commandId),
        ),
      ],
      if (_dismissed(row) case final commandId?)
        (
          'Dismiss',
          Icons.close,
          SessionIntentDiscard(sessionId: sessionId, commandId: commandId),
        ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final small = theme.textTheme.labelSmall?.copyWith(color: colors.muted);
    final marks = MatchStyle.of(context);
    final mark = current ? marks.current : marks.match;

    final body = switch (row.kind) {
      RowKind.userMessage ||
      RowKind.pendingMessage ||
      RowKind.agentMessage ||
      RowKind.agentError ||
      RowKind.importedUserMessage ||
      RowKind.importedAgentMessage => _Message(
        row: row,
        hit: hit,
        mark: mark,
        sessionId: sessionId,
        sendSession: sendSession,
        links: links,
        onTap: row.selectable || row.expandable ? _tap : null,
      ),
      RowKind.tool ||
      RowKind.toolCall ||
      RowKind.toolResult ||
      RowKind.approval ||
      RowKind.importedTool => _ToolCard(
        row: row,
        hit: hit,
        mark: mark,
        onOpen: switch (row.tool?.opens) {
          final call? => () => onSubagent(call),
          null => null,
        },
      ),
      RowKind.interrupted || RowKind.stopped => _Notice(
        row: row,
        onDismiss: _discard,
        icon: row.kind == RowKind.stopped
            ? Icons.power_settings_new
            : Icons.pan_tool_outlined,
        color: colors.warning,
        hit: hit,
        mark: mark,
      ),
      RowKind.renamed => _Notice(
        row: row,
        onDismiss: _discard,
        icon: Icons.drive_file_rename_outline,
        color: colors.muted,
        hit: hit,
        mark: mark,
      ),
      RowKind.created => _Notice(
        row: row,
        onDismiss: _discard,
        icon: Icons.add_circle_outline,
        color: colors.muted,
        hit: hit,
        mark: mark,
      ),
      RowKind.creating => _Creating(
        row: row,
        hit: hit,
        mark: mark,
        onRecreate: onRecreate,
        onDismiss: _discard,
      ),
      RowKind.agentSetting => _Notice(
        row: row,
        onDismiss: _discard,
        icon: row.outgoing != null ? Icons.hourglass_top : Icons.tune,
        color: colors.muted,
        hit: hit,
        mark: mark,
      ),
      RowKind.settingRefused => _Notice(
        row: row,
        onDismiss: _discard,
        icon: Icons.error_outline,
        color: colors.warning,
        hit: hit,
        mark: mark,
      ),
      RowKind.agentVersion => _Notice(
        row: row,
        onDismiss: _discard,
        icon: Icons.warning_amber_outlined,
        color: colors.warning,
        hit: hit,
        mark: mark,
      ),
      RowKind.archived => _Notice(
        row: row,
        onDismiss: _discard,
        icon: Icons.inventory_2_outlined,
        color: colors.muted,
        hit: hit,
        mark: mark,
      ),
      RowKind.contextDivider => _Notice(
        row: row,
        onDismiss: _discard,
        icon: row.outgoing != null ? Icons.hourglass_top : Icons.alt_route,
        color: colors.muted,
        hit: hit,
        mark: mark,
      ),
      RowKind.turnUsage => _Notice(
        row: row,
        onDismiss: _discard,
        icon: Icons.timer_outlined,
        color: colors.muted,
        hit: hit,
        mark: mark,
        trailing: true,
      ),
      RowKind.steps => _Steps(row: row),
    };

    final lineHits = <int, Map<int, List<Utf16Range>>>{};
    for (final line in hit?.lines ?? const <TimelineLineHit>[]) {
      (lineHits[line.section] ??= {})[line.line] = line.ranges;
    }
    // The current match's line is in the section with a blob: its lines
    // are the blob's from line 0.
    final blobSection = row.sections.indexWhere((s) => s.blob != null);

    final sections = [
      for (final (i, section) in row.sections.indexed)
        Padding(
          padding: const EdgeInsets.only(top: 6),
          child: SectionBlock(
            section: section,
            links: links,
            hits: lineHits[i] ?? const {},
            mark: mark,
            currentLine: i == blobSection ? currentLine : null,
            currentLineKey: currentLineKey,
            onDownload: switch (section.blob) {
              final blob? => () => sendSession(
                SessionIntentDownloadBlob(
                  sessionId: sessionId,
                  blobId: blob.blobId,
                ),
              ),
              null => null,
            },
            onOpenFull: switch (section.blob) {
              final blob? => () => sendSession(
                SessionIntentOpenFull(
                  sessionId: sessionId,
                  blobId: blob.blobId,
                ),
              ),
              null => null,
            },
            blobMenu: switch (row.blobTarget) {
              final target? when section.blob?.blobId == target.blobId =>
                BlobMenu(
                  target: target,
                  onCrop: onCrop,
                  onDelete: (blobId) => sendSession(
                    SessionIntentDeleteBlob(
                      sessionId: sessionId,
                      blobId: blobId,
                    ),
                  ),
                  onDiscard: _discardCommand,
                ),
              _ => null,
            },
          ),
        ),
    ];

    final interactive = row.selectable || row.expandable;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (row.turnStart)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 6),
            child: Divider(height: 1, color: theme.colorScheme.outlineVariant),
          ),
        if (row.unreadRule) _UnreadRule(color: theme.colorScheme.error),
        // Imported history says so beside its time, as the TUI does.
        if (row.timeLabel != null || row.mark != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 0),
            child: Text.rich(
              TextSpan(
                style: small,
                children: [
                  if (row.timeLabel case final time?) TextSpan(text: time),
                  if (row.timeLabel != null && row.mark != null)
                    const TextSpan(text: ' · '),
                  if (row.mark case final mark?)
                    TextSpan(
                      text: mark,
                      style: const TextStyle(fontStyle: FontStyle.italic),
                    ),
                ],
              ),
            ),
          ),
        Material(
          type: MaterialType.transparency,
          child: InkWell(
            onTap: interactive ? _tap : null,
            onLongPress: interactive
                ? () {
                    final box = context.findRenderObject()! as RenderBox;
                    _menu(
                      context,
                      box.localToGlobal(box.size.center(Offset.zero)),
                    );
                  }
                : null,
            onSecondaryTapUp: interactive
                ? (details) => _menu(context, details.globalPosition)
                : null,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 4, 16, 4),
              child: Opacity(
                opacity: _opacity(row),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    body,
                    if (sections.isNotEmpty)
                      _Indented(own: _mine(row), children: sections),
                    if (note case final note?)
                      Padding(
                        key: const Key('row-note'),
                        padding: const EdgeInsets.only(top: 4),
                        child: Text(
                          note,
                          textAlign: _mine(row) ? TextAlign.end : null,
                          style: small,
                        ),
                      ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}

/// What an entry of a row's menu does: send an intent, or open the reader,
/// which is the page's own and has no intent.
sealed class _Choice {
  const _Choice();
}

final class _Send extends _Choice {
  const _Send(this.intent);

  final SessionIntent intent;
}

final class _Read extends _Choice {
  const _Read();
}

/// How strongly a row shows. Imported history is dimmed: a record from
/// outside Skywave. A collapsed call steps back too, so the messages stand
/// out to someone skimming; not one an approval waits on.
double _opacity(TimelineRow row) => switch (row.kind) {
  RowKind.importedUserMessage ||
  RowKind.importedAgentMessage ||
  RowKind.importedTool => 0.65,
  RowKind.tool || RowKind.toolCall || RowKind.toolResult =>
    !row.expanded && row.tool?.state != ToolState.needsApproval ? 0.7 : 1,
  // A switch on its way is not done yet: it steps back until the log has it.
  RowKind.contextDivider ||
  RowKind.agentSetting => row.outgoing != null ? 0.6 : 1,
  RowKind.userMessage ||
  RowKind.pendingMessage ||
  RowKind.agentMessage ||
  RowKind.approval ||
  RowKind.interrupted ||
  RowKind.stopped ||
  RowKind.renamed ||
  RowKind.created ||
  RowKind.creating ||
  RowKind.archived ||
  RowKind.agentError ||
  RowKind.turnUsage ||
  RowKind.settingRefused ||
  RowKind.agentVersion ||
  RowKind.steps => 1,
};

/// Drawn as the user's own: this device's message, or the user's in
/// imported history.
bool _mine(TimelineRow row) =>
    row.own || row.kind == RowKind.importedUserMessage;

/// The command the row offers to take back or dismiss.
String? _takenBack(TimelineRow row) =>
    _messageTakenBack(row) ?? _dismissed(row);

/// The message on its way the row offers to edit or discard.
String? _messageTakenBack(TimelineRow row) => switch (row.offers.takeBack) {
  TakeBackMessage(:final commandId) => commandId,
  // rinf's piece classes aren't sealed: this arm also covers Dismiss.
  _ => null,
};

/// The create or switch the row offers to dismiss.
String? _dismissed(TimelineRow row) => switch (row.offers.takeBack) {
  TakeBackDismiss(:final commandId) => commandId,
  // rinf's piece classes aren't sealed: this arm also covers Message.
  _ => null,
};

/// Content under an own message lines up with its bubble.
class _Indented extends StatelessWidget {
  const _Indented({required this.own, required this.children});

  final bool own;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: EdgeInsets.only(left: own ? 48 : 0),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: children,
      ),
    );
  }
}

class _UnreadRule extends StatelessWidget {
  const _UnreadRule({required this.color});

  final Color color;

  @override
  Widget build(BuildContext context) {
    final line = Expanded(child: Divider(height: 1, color: color));
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 6),
      child: Row(
        children: [
          line,
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: Text(
              'new',
              semanticsLabel: 'new messages below',
              style: Theme.of(context).textTheme.labelSmall
                  ?.copyWith(color: color, fontWeight: FontWeight.bold),
            ),
          ),
          line,
        ],
      ),
    );
  }
}

/// A message: the author, the text and its files, and for this device's own,
/// how it went out (with Edit and Discard while it can be taken back, and
/// Replace & resend when a file it carries is already in the workdir). One
/// the reader opens whole has a folded corner: its menu has Read.
class _Message extends StatelessWidget {
  const _Message({
    required this.row,
    required this.hit,
    required this.mark,
    required this.sessionId,
    required this.sendSession,
    required this.links,
    required this.onTap,
  });

  final TimelineRow row;
  final TimelineHit? hit;
  final TextStyle mark;
  final String sessionId;
  final ValueChanged<SessionIntent> sendSession;
  final LinkFailures links;

  /// The row's tap, for a tap on the text.
  final VoidCallback? onTap;

  /// A logged image opens its blob (the hub answers with the file); a
  /// queued one opens its local file; one not downloaded is fetched.
  void _tapImage(RowImage image) {
    final blob = image.blobId;
    final path = image.path;
    if (path == null) {
      if (blob != null && image.canDownload) {
        sendSession(
          SessionIntentDownloadBlob(sessionId: sessionId, blobId: blob),
        );
      }
    } else if (blob != null) {
      sendSession(SessionIntentOpenFull(sessionId: sessionId, blobId: blob));
    } else {
      openLocalImage(path);
    }
  }

  /// Resends the message so it replaces the files it found in the workdir,
  /// once the user confirms that their current content is lost.
  Future<void> _resendReplacing(BuildContext context) async {
    final names = [
      for (final file in row.files)
        if (file.found) file.name,
    ].join(', ');
    final yes = await confirmIrreversible(
      context,
      question:
          'Replace $names in the workdir with the attached file? '
          'Its current content is lost.',
      action: 'Replace',
    );
    final commandId = row.commandId;
    if (yes && context.mounted && commandId != null) {
      sendSession(
        SessionIntentResendReplacing(
          sessionId: sessionId,
          commandId: commandId,
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colors = SkyColors.of(context);
    final error = row.kind == RowKind.agentError;
    final agent =
        row.kind == RowKind.agentMessage ||
        row.kind == RowKind.importedAgentMessage;
    final mine = _mine(row);
    final (background, foreground, authorColor) = switch (row) {
      _ when error => (
        scheme.errorContainer,
        scheme.onErrorContainer,
        scheme.error,
      ),
      _ when mine => (
        scheme.primaryContainer,
        scheme.onPrimaryContainer,
        scheme.primary,
      ),
      _ when agent => (
        scheme.surfaceContainerHigh,
        scheme.onSurface,
        colors.success,
      ),
      _ => (
        scheme.tertiaryContainer,
        scheme.onTertiaryContainer,
        colors.denied,
      ),
    };
    final author = error ? 'agent error' : row.author;
    final outgoing = row.outgoing;
    final small = theme.textTheme.labelSmall?.copyWith(color: colors.muted);
    final pending = row.kind == RowKind.pendingMessage;
    final body = theme.textTheme.bodyMedium!.copyWith(color: foreground);

    final box = Container(
      padding: const EdgeInsets.fromLTRB(12, 8, 12, 10),
      decoration: BoxDecoration(
        color: pending ? background.withValues(alpha: 0.6) : background,
        borderRadius: BorderRadius.only(
          topLeft: const Radius.circular(16),
          // The folded corner takes the place of the round one.
          topRight: Radius.circular(row.readable ? 0 : 16),
          bottomLeft: Radius.circular(mine ? 16 : 4),
          bottomRight: Radius.circular(mine ? 4 : 16),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (author != null)
            Text(
              author,
              style: theme.textTheme.labelMedium?.copyWith(
                color: authorColor,
                fontWeight: FontWeight.bold,
              ),
            ),
          if (row.images.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 4, bottom: 4),
              child: Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final (index, image) in row.images.indexed)
                    _ImageThumb(
                      key: Key('row-image-$index'),
                      image: image,
                      onTap: () => _tapImage(image),
                    ),
                ],
              ),
            ),
          if (row.files.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 4, bottom: 4),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  for (final (index, file) in row.files.indexed)
                    Row(
                      key: Key('row-file-$index'),
                      children: [
                        Icon(
                          Icons.insert_drive_file_outlined,
                          size: 16,
                          color: foreground,
                        ),
                        const SizedBox(width: 6),
                        Flexible(
                          child: Text(
                            '${file.name} · ${file.sizeLabel}',
                            style: body,
                          ),
                        ),
                        if (file.found)
                          Text(
                            ' · already in the workdir',
                            style: body.copyWith(color: scheme.error),
                          ),
                      ],
                    ),
                ],
              ),
            ),
          if (row.text.isNotEmpty)
            _SelectableBody(
              onTap: onTap,
              copyMessage: row.selectable
                  ? () => sendSession(
                      SessionIntentCopy(
                        sessionId: sessionId,
                        key: row.key,
                        what: CopyWhat.main,
                      ),
                    )
                  : null,
              // Search marks land in the raw text, so a message with
              // matches shows it raw.
              child: row.markdown.isNotEmpty && (hit?.text ?? const []).isEmpty
                  ? MarkdownBody(
                      blocks: row.markdown,
                      style: body,
                      links: links,
                    )
                  : Text.rich(
                      TextSpan(
                        style: body,
                        children: highlighted(
                          row.text,
                          hit?.text ?? const [],
                          mark,
                        ),
                      ),
                    ),
            ),
        ],
      ),
    );
    final bubble = row.readable
        ? _FoldedCorner(fold: scheme.outlineVariant, child: box)
        : box;

    return Align(
      alignment: mine ? Alignment.centerRight : Alignment.centerLeft,
      child: LayoutBuilder(
        builder: (context, constraints) => ConstrainedBox(
          constraints: BoxConstraints(maxWidth: constraints.maxWidth * 0.88),
          child: Column(
            crossAxisAlignment: mine
                ? CrossAxisAlignment.end
                : CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              bubble,
              if (outgoing != null ||
                  row.deliveryLabel != null ||
                  _messageTakenBack(row) != null ||
                  row.canResendReplacing)
                Padding(
                  padding: const EdgeInsets.only(top: 4),
                  child: Wrap(
                    alignment: WrapAlignment.end,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: 6,
                    runSpacing: 2,
                    children: [
                      if (outgoing != null)
                        StateBadge(
                          label: outgoing.label,
                          color: colors.outgoing(outgoing.state),
                        ),
                      if (row.deliveryLabel case final delivery?)
                        Text(delivery, style: small),
                      if (_messageTakenBack(row) case final commandId?) ...[
                        _LinkButton(
                          label: 'Edit',
                          onPressed: () => sendSession(
                            SessionIntentEditQueued(
                              sessionId: sessionId,
                              commandId: commandId,
                            ),
                          ),
                        ),
                        _LinkButton(
                          label: 'Discard',
                          onPressed: () => sendSession(
                            SessionIntentDiscard(
                              sessionId: sessionId,
                              commandId: commandId,
                            ),
                          ),
                        ),
                      ],
                      if (row.canResendReplacing && row.commandId != null)
                        _LinkButton(
                          key: const Key('resend-replacing'),
                          label: 'Replace & resend',
                          onPressed: () => _resendReplacing(context),
                        ),
                    ],
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// A message's bubble with its top right corner folded down, as a page's: a
/// quiet sign that it opens whole in the reader. Not a control of its own;
/// Read is in the row's menu.
class _FoldedCorner extends StatelessWidget {
  const _FoldedCorner({required this.fold, required this.child});

  /// The color of the fold's underside.
  final Color fold;
  final Widget child;

  static const _size = 12.0;

  @override
  Widget build(BuildContext context) {
    return Stack(
      key: const Key('readable-corner'),
      children: [
        ClipPath(clipper: const _CutCorner(_size), child: child),
        Positioned(
          top: 0,
          right: 0,
          child: Tooltip(
            message: 'Long press or right click to read',
            child: CustomPaint(
              size: const Size.square(_size),
              painter: _Flap(fold),
            ),
          ),
        ),
      ],
    );
  }
}

/// Cuts a box's top right corner off along its diagonal.
class _CutCorner extends CustomClipper<Path> {
  const _CutCorner(this.size);

  final double size;

  @override
  Path getClip(Size box) => Path()
    ..moveTo(0, 0)
    ..lineTo(box.width - size, 0)
    ..lineTo(box.width, size)
    ..lineTo(box.width, box.height)
    ..lineTo(0, box.height)
    ..close();

  @override
  bool shouldReclip(_CutCorner oldClipper) => oldClipper.size != size;
}

/// The folded-down flap: the lower left half of its square.
class _Flap extends CustomPainter {
  const _Flap(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawPath(
      Path()
        ..moveTo(0, 0)
        ..lineTo(0, size.height)
        ..lineTo(size.width, size.height)
        ..close(),
      Paint()..color = color,
    );
  }

  @override
  bool shouldRepaint(_Flap oldDelegate) => oldDelegate.color != color;
}

/// One image on a message's row: its picture where there is a file to
/// show, else its placeholder. A tap does what [onTap] says.
class _ImageThumb extends StatelessWidget {
  const _ImageThumb({required this.image, required this.onTap, super.key});

  final RowImage image;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final path = image.path;
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: onTap,
      child: path == null
          ? _ImagePlaceholder(image: image)
          : ClipRRect(
              borderRadius: BorderRadius.circular(8),
              // Until a frame decodes, the placeholder holds the image's
              // place, so the row does not shift and the tap target exists
              // from the first layout.
              child: Image.file(
                File(path),
                height: 160,
                fit: BoxFit.contain,
                cacheHeight: 320,
                frameBuilder: (context, child, frame, wasSynchronouslyLoaded) =>
                    frame == null && !wasSynchronouslyLoaded
                    ? _ImagePlaceholder(image: image)
                    : child,
                errorBuilder: (context, error, stackTrace) =>
                    _ImagePlaceholder(image: image),
              ),
            ),
    );
  }
}

/// Stands in for an image with no file to show: its label, and a download
/// icon where a tap would fetch it.
class _ImagePlaceholder extends StatelessWidget {
  const _ImagePlaceholder({required this.image});

  final RowImage image;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final fetchable = image.blobId != null && image.canDownload;
    return Container(
      width: 120,
      height: 90,
      padding: const EdgeInsets.all(6),
      decoration: BoxDecoration(
        color: theme.colorScheme.surfaceContainerHighest,
        borderRadius: BorderRadius.circular(8),
      ),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          Icon(Icons.image_outlined, size: 18, color: colors.muted),
          Text(
            image.label,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            textAlign: TextAlign.center,
            style: theme.textTheme.labelSmall?.copyWith(color: colors.muted),
          ),
          if (fetchable) Icon(Icons.download, size: 16, color: colors.muted),
        ],
      ),
    );
  }
}

/// A message's text, selectable: a drag (a long press on touch) selects,
/// and the selection's menu copies it or, with [copyMessage], the whole
/// message. A tap is still the row's [onTap], or clears a selection.
///
/// One area per message, not one over the timeline: the row's tap and
/// menu stay on the rest of the row, an area over the lazy list would
/// lose its selection as rows scroll out and are disposed, and a long
/// press over the whole list would be either the row's menu or a
/// selection, never both.
class _SelectableBody extends StatefulWidget {
  const _SelectableBody({required this.child, this.onTap, this.copyMessage});

  final Widget child;
  final VoidCallback? onTap;
  final VoidCallback? copyMessage;

  @override
  State<_SelectableBody> createState() => _SelectableBodyState();
}

class _SelectableBodyState extends State<_SelectableBody> {
  final _area = GlobalKey<SelectionAreaState>();
  bool _selected = false;

  /// The region takes a plain tap for its own (placing nothing, as text
  /// here is read-only): this one, nearer, wins it for the row.
  void _tap() {
    if (_selected) {
      _area.currentState?.selectableRegion.clearSelection();
      ContextMenuController.removeAny();
      return;
    }
    widget.onTap?.call();
  }

  @override
  Widget build(BuildContext context) {
    return SelectionArea(
      key: _area,
      onSelectionChanged: (content) {
        _selected = content != null && content.plainText.isNotEmpty;
      },
      contextMenuBuilder: (context, area) {
        final copy = widget.copyMessage;
        return AdaptiveTextSelectionToolbar.buttonItems(
          anchors: area.contextMenuAnchors,
          buttonItems: [
            ...area.contextMenuButtonItems,
            if (copy != null)
              ContextMenuButtonItem(
                label: 'Copy message',
                onPressed: () {
                  ContextMenuController.removeAny();
                  copy();
                },
              ),
          ],
        );
      },
      child: widget.onTap == null
          ? widget.child
          : GestureDetector(onTap: _tap, child: widget.child),
    );
  }
}

class _LinkButton extends StatelessWidget {
  const _LinkButton({required this.label, required this.onPressed, super.key});

  final String label;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    return TextButton(
      style: TextButton.styleFrom(
        visualDensity: VisualDensity.compact,
        padding: const EdgeInsets.symmetric(horizontal: 8),
        minimumSize: const Size(0, 28),
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
      ),
      onPressed: onPressed,
      child: Text(label),
    );
  }
}

/// A tool item's head: its kind's icon, name and title, its state (for a
/// call that starts a subagent, how the subagent stands, and its Open),
/// and the first line of its detail.
class _ToolCard extends StatelessWidget {
  const _ToolCard({
    required this.row,
    required this.hit,
    required this.mark,
    this.onOpen,
  });

  final TimelineRow row;
  final TimelineHit? hit;
  final TextStyle mark;

  /// Shows the subagent the call starts; null for any other call.
  final VoidCallback? onOpen;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final tool = row.tool;
    if (tool == null) {
      return Text.rich(
        TextSpan(children: highlighted(row.text, hit?.text ?? const [], mark)),
      );
    }
    final color = colors.tool(tool.state);
    final mono = theme.textTheme.bodyMedium?.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
    );
    final small = theme.textTheme.bodySmall?.copyWith(color: colors.muted);
    final state = tool.status ?? tool.stateLabel;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(top: 2),
          child: Icon(toolIcon(tool.kind), size: 18, color: color),
        ),
        const SizedBox(width: 10),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Wrap(
                spacing: 8,
                runSpacing: 4,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  Text.rich(
                    TextSpan(
                      children: [
                        TextSpan(
                          text: tool.name,
                          style: theme.textTheme.bodyMedium?.copyWith(
                            fontWeight: FontWeight.bold,
                          ),
                        ),
                        const TextSpan(text: '  '),
                        TextSpan(
                          style: mono,
                          children: highlighted(
                            tool.title,
                            hit?.title ?? const [],
                            mark,
                          ),
                        ),
                      ],
                    ),
                    maxLines: row.expanded ? null : 3,
                    overflow: row.expanded ? null : TextOverflow.ellipsis,
                  ),
                  if (state.isNotEmpty) StateBadge(label: state, color: color),
                  if (onOpen case final open?)
                    _LinkButton(label: 'Open', onPressed: open),
                ],
              ),
              if (tool.detail case final detail?)
                Padding(
                  padding: const EdgeInsets.only(top: 2),
                  child: Text.rich(
                    TextSpan(
                      style: small,
                      children: highlighted(
                        detail,
                        hit?.detail ?? const [],
                        mark,
                      ),
                    ),
                    maxLines: row.expanded ? null : 2,
                    overflow: row.expanded ? null : TextOverflow.ellipsis,
                  ),
                ),
              if (tool.aside case final aside?)
                Padding(
                  padding: const EdgeInsets.only(top: 2),
                  child: Text(aside, style: small),
                ),
            ],
          ),
        ),
        if (row.expandable)
          Icon(
            row.expanded ? Icons.expand_less : Icons.expand_more,
            size: 20,
            color: colors.muted,
          ),
      ],
    );
  }
}

/// A session this device is creating: how its request stands, pending with
/// the pending icon, refused with the error icon. Recreate (its prompt
/// reopens with the refused fields) and Dismiss show as the row offers them.
class _Creating extends StatelessWidget {
  const _Creating({
    required this.row,
    required this.hit,
    required this.mark,
    required this.onRecreate,
    required this.onDismiss,
  });

  final TimelineRow row;
  final TimelineHit? hit;
  final TextStyle mark;
  final VoidCallback onRecreate;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final failed = row.outgoing?.state == OutgoingState.failed;
    final color = failed ? theme.colorScheme.error : colors.muted;
    final style = theme.textTheme.bodySmall?.copyWith(color: color);
    return Row(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        if (failed)
          Icon(Icons.error_outline, size: 14, color: color)
        else
          const AgentStateIcon(state: AgentState.creating, size: 14),
        const SizedBox(width: 6),
        Flexible(
          child: Text.rich(
            TextSpan(
              style: style,
              children: highlighted(row.text, hit?.text ?? const [], mark),
            ),
          ),
        ),
        if (row.offers.recreate)
          _LinkButton(
            key: const Key('recreate'),
            label: 'Recreate',
            onPressed: onRecreate,
          ),
        if (_dismissed(row) != null)
          _LinkButton(
            key: const Key('dismiss-create'),
            label: 'Dismiss',
            onPressed: onDismiss,
          ),
      ],
    );
  }
}

/// A line that is not a message: interrupted, stopped, renamed, archived,
/// a mode or model switch or its refusal, a turn's usage.
/// A run's steps: folded, what they did on one line and how many, with the
/// state of a step not over in place of the chevron (still, no spinner: the
/// row keeps its size while steps come and go); unfolded, `Hide N steps`
/// above them.
class _Steps extends StatelessWidget {
  const _Steps({required this.row});

  final TimelineRow row;

  @override
  Widget build(BuildContext context) {
    final colors = SkyColors.of(context);
    final muted = colors.muted;
    final style = Theme.of(context).textTheme.bodySmall?.copyWith(color: muted);
    final (icon, color) = switch (row.stepsState) {
      final state? when state == ToolState.needsApproval => (
        Icons.warning_amber_rounded,
        colors.tool(state),
      ),
      final state? => (Icons.play_arrow_rounded, colors.tool(state)),
      null => (row.expanded ? Icons.expand_more : Icons.chevron_right, muted),
    };
    return Row(
      children: [
        Icon(icon, size: 16, color: color),
        const SizedBox(width: 6),
        Expanded(
          child: Text(
            row.text,
            style: style,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
        ),
        if (row.stepsLabel case final count?) ...[
          const SizedBox(width: 8),
          Text(count, style: style),
        ],
      ],
    );
  }
}

class _Notice extends StatelessWidget {
  const _Notice({
    required this.row,
    required this.onDismiss,
    required this.icon,
    required this.color,
    required this.hit,
    required this.mark,
    this.trailing = false,
  });

  final TimelineRow row;
  final VoidCallback onDismiss;
  final IconData icon;
  final Color color;
  final TimelineHit? hit;
  final TextStyle mark;

  /// Sits at the end, like a footnote to the turn.
  final bool trailing;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.bodySmall?.copyWith(color: color);
    return Row(
      mainAxisAlignment: trailing
          ? MainAxisAlignment.end
          : MainAxisAlignment.center,
      children: [
        Icon(icon, size: 14, color: color),
        const SizedBox(width: 6),
        Flexible(
          child: Text.rich(
            TextSpan(
              style: style,
              children: highlighted(row.text, hit?.text ?? const [], mark),
            ),
          ),
        ),
        // A context or setting switch on its way shows its delivery state.
        if (row.outgoing case final outgoing?) ...[
          const SizedBox(width: 6),
          StateBadge(
            label: outgoing.label,
            color: SkyColors.of(context).outgoing(outgoing.state),
          ),
        ],
        // A failed switch can be dismissed; it has no message to edit.
        if (_dismissed(row) != null) ...[
          const SizedBox(width: 6),
          _LinkButton(label: 'Dismiss', onPressed: onDismiss),
        ],
      ],
    );
  }
}
