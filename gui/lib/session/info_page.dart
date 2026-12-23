import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/session/field_rows.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/usage/limits_page.dart';

/// A session's info page: the session (id, name, full workdir), each
/// context's agent conversation, the agent account's usage limits, what the
/// session's turns took, its agent's model, effort and mode, its models, and
/// every subagent it ran, each as its timeline row reads. Rust words it all from the replica; only the
/// limits are asked for, and refresh asks again.
class InfoPage extends StatelessWidget {
  const InfoPage({
    required this.link,
    required this.screen,
    required this.send,
    this.canGoBack = false,
    super.key,
  });

  final AppBarLink link;

  final ScreenViewSessionInfo screen;
  final bool canGoBack;
  final SendIntent send;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    final [session, ...rest] = screen.sections;
    return Scaffold(
      appBar: AppBar(
        leading: backButton(
          canGoBack: canGoBack,
          onBack: () => send.act(const ActionIntentBack()),
        ),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: link),
        title: LinkTitle(title: const Text('Session info'), link: link),
        actions: [
          ApprovalsButton(link: link),
          IconButton(
            tooltip: 'Refresh usage limits',
            icon: const Icon(Icons.refresh),
            onPressed: () => send.act(const ActionIntentRefreshUsageLimits()),
          ),
        ],
      ),
      body: ReadableWidth(
        child: ListView(
          padding: const EdgeInsets.only(bottom: 16),
          children: [
            _Section(section: session),
            _IdRow(
              label: 'Id',
              value: screen.sessionId,
              placeholder: '',
              copyTooltip: 'Copy session id',
              copiedMessage: 'Session id copied',
            ),
            if (screen.conversations.isNotEmpty) ...[
              const _Heading('Agent conversations'),
              for (final row in screen.conversations)
                _IdRow(
                  label: row.label,
                  value: row.conversation,
                  placeholder: screen.noConversationLabel,
                  copyTooltip: 'Copy conversation id',
                  copiedMessage: 'Conversation id copied',
                ),
            ],
            const _Heading('Usage limits'),
            ...limitsChildren(context, screen.limits),
            for (final section in rest) _Section(section: section),
            _Heading('Subagents (${screen.subagents.length})'),
            if (screen.subagentsEmptyLabel case final empty?)
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16),
                child: Text(empty, style: muted),
              ),
            for (final row in screen.subagents) _SubagentTile(row: row),
          ],
        ),
      ),
    );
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
