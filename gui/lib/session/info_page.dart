import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/session/field_rows.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';
import 'package:skywave_gui/usage/limits_page.dart';

typedef SessionInfoChannel = PageChannel<SessionInfoShown, SessionInfoIntent>;

/// A session's info page: the session (id, name, full workdir), each
/// context's agent conversation, the agent account's usage limits, what the
/// session's turns took, its agent's model, effort and mode, its models, and
/// every subagent it ran, each as its timeline row reads. Rust words it all
/// from the replica; only the limits are asked for, and refresh asks again.
/// The `RouteStack` holds it over its session while it is open, and [onBack]
/// closes it.
class InfoPage extends StatefulWidget {
  const InfoPage({
    required this.channel,
    required this.link,
    required this.sessionId,
    required this.onBack,
    super.key,
  });

  final SessionInfoChannel channel;
  final AppBarLink link;

  /// The session shown, the same for the page's life.
  final String sessionId;
  final VoidCallback onBack;

  @override
  State<InfoPage> createState() => _InfoPageState();
}

class _InfoPageState extends State<InfoPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: opened on another session
  /// during its exit animation, the new page's `Open` comes before this
  /// one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<SessionInfoShown> _subscription;

  /// The last particulars Rust sent; null before the answer to `Open`.
  SessionInfoShownInfo? _shown;

  /// Why the last intent failed, shown until the user's next one.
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
    widget.channel.send(SessionInfoIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() => widget.channel.send(
    SessionInfoIntentOpen(
      epoch: widget.channel.epoch.value,
      visit: _visit,
      sessionId: widget.sessionId,
    ),
  );

  void _onShown(SessionInfoShown shown) {
    switch (shown) {
      case SessionInfoShownFailed(:final message):
        setState(() => _failure = message);
      // Another session's is for the page that took this one's place.
      case final SessionInfoShownInfo info
          when info.sessionId == widget.sessionId:
        setState(() => _shown = info);
    }
  }

  void _refresh() {
    setState(() => _failure = null);
    widget.channel.send(const SessionInfoIntentRefreshLimits());
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(title: const Text('Session info'), link: widget.link),
        actions: [
          ApprovalsButton(link: widget.link),
          IconButton(
            tooltip: 'Refresh usage limits',
            icon: const Icon(Icons.refresh),
            onPressed: _refresh,
          ),
        ],
      ),
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_failure case final failure?) FailureNote(message: failure),
            Expanded(
              child: ListView(
                padding: const EdgeInsets.only(bottom: 16),
                children: [
                  if (_shown case final shown?) ..._infoChildren(shown),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _infoChildren(SessionInfoShownInfo info) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final [session, ...rest] = info.sections;
    return [
      _Section(section: session),
      _IdRow(
        label: 'Id',
        value: info.sessionId,
        placeholder: '',
        copyTooltip: 'Copy session id',
        copiedMessage: 'Session id copied',
      ),
      if (info.conversations.isNotEmpty) ...[
        const _Heading('Agent conversations'),
        for (final row in info.conversations)
          _IdRow(
            label: row.label,
            value: row.conversation,
            placeholder: info.noConversationLabel,
            copyTooltip: 'Copy conversation id',
            copiedMessage: 'Conversation id copied',
          ),
      ],
      const _Heading('Usage limits'),
      ...limitsChildren(context, info.limits),
      for (final section in rest) _Section(section: section),
      _Heading('Subagents (${info.subagents.length})'),
      if (info.subagentsEmptyLabel case final empty?)
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16),
          child: Text(empty, style: muted),
        ),
      for (final row in info.subagents) _SubagentTile(row: row),
    ];
  }
}

class _Heading extends StatelessWidget {
  const _Heading(this.title);

  final String title;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 20, 16, 8),
      child: Text(
        title,
        style: theme.textTheme.titleSmall?.copyWith(
          color: theme.colorScheme.primary,
        ),
      ),
    );
  }
}

/// A section's heading, then its [FieldRows].
class _Section extends StatelessWidget {
  const _Section({required this.section});

  final InfoSectionView section;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Heading(section.title),
        FieldRows(fields: section.fields),
      ],
    );
  }
}

/// A labelled id laid out like the Session section's fields, with a button
/// that copies it: a session's id finds its logs and transcript on the
/// server, a conversation's id finds the conversation outside Skywave. A
/// `null` value shows `placeholder` in its place, with no button.
class _IdRow extends StatelessWidget {
  const _IdRow({
    required this.label,
    required this.value,
    required this.placeholder,
    required this.copyTooltip,
    required this.copiedMessage,
  });

  final String label;
  final String? value;
  final String placeholder;
  final String copyTooltip;
  final String copiedMessage;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final column = MediaQuery.textScalerOf(context).scale(FieldRows.labelWidth);
    final id = value;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: column,
            child: Text(label, style: muted),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: id == null
                ? Text(placeholder, style: muted)
                : SelectableText(id, style: theme.textTheme.bodyMedium),
          ),
          if (id != null)
            IconButton(
              tooltip: copyTooltip,
              visualDensity: VisualDensity.compact,
              icon: const Icon(Icons.copy),
              onPressed: () {
                unawaited(Clipboard.setData(ClipboardData(text: id)));
                ScaffoldMessenger.maybeOf(context)
                    ?.showSnackBar(SnackBar(content: Text(copiedMessage)));
              },
            ),
        ],
      ),
    );
  }
}

/// A subagent: where it ran and what it was, then how it stands.
class _SubagentTile extends StatelessWidget {
  const _SubagentTile({required this.row});

  final SubagentRowView row;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final title = [if (row.trail.isNotEmpty) row.trail, row.title].join(' › ');
    return ListTile(
      leading: Icon(
        Icons.smart_toy_outlined,
        color: row.live ? scheme.primary : scheme.onSurfaceVariant,
      ),
      title: Text(title, maxLines: 2, overflow: TextOverflow.ellipsis),
      subtitle: Text(
        [?row.detail, row.statusLabel].join(' · '),
        maxLines: 2,
        overflow: TextOverflow.ellipsis,
      ),
    );
  }
}
