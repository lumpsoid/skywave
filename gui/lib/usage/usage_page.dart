import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/labels.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef UsageChannel = PageChannel<UsageShown, UsageIntent>;

/// Usage: cost and tokens across sessions over a span of days, by day,
/// session, directory or model. Rust totals them from the replica, so the
/// page works offline. The `RouteStack` holds it over Settings while it is
/// open, and [onBack] closes it.
///
/// It shows the latest totals Rust sent and sends each pick of a span or a
/// grouping; Rust keeps both for the next opening.
class UsagePage extends StatefulWidget {
  const UsagePage({
    required this.channel,
    required this.link,
    required this.onBack,
    required this.onLimits,
    super.key,
  });

  final UsageChannel channel;
  final AppBarLink link;
  final VoidCallback onBack;

  /// Opens the usage limits page.
  final VoidCallback onLimits;

  @override
  State<UsagePage> createState() => _UsagePageState();
}

class _UsagePageState extends State<UsagePage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<UsageShown> _subscription;

  /// The last totals Rust sent; null before the answer to `Open`.
  UsageShownUsage? _usage;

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
    widget.channel.send(UsageIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() => widget.channel.send(
    UsageIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(UsageShown shown) => setState(() {
    switch (shown) {
      case UsageShownFailed(:final message):
        _failure = message;
      case final UsageShownUsage screen:
        _usage = screen;
    }
  });

  void _send(UsageIntent intent) {
    setState(() => _failure = null);
    widget.channel.send(intent);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(title: const Text('Usage'), link: widget.link),
        actions: [
          ApprovalsButton(link: widget.link),
          IconButton(
            tooltip: 'Usage limits',
            icon: const Icon(Icons.speed),
            onPressed: widget.onLimits,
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
                children: [if (_usage case final usage?) ..._totals(usage)],
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _totals(UsageShownUsage usage) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
        child: Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final span in UsageSpanView.values)
              ChoiceChip(
                key: Key('usage-span-${span.name}'),
                label: Text(usageSpanLabel(span)),
                selected: usage.span == span,
                onSelected: (_) => _send(UsageIntentPickSpan(span: span)),
              ),
          ],
        ),
      ),
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
        child: Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final grouping in UsageGroupingView.values)
              ChoiceChip(
                key: Key('usage-grouping-${grouping.name}'),
                label: Text(usageGroupingLabel(grouping)),
                selected: usage.grouping == grouping,
                onSelected: (_) =>
                    _send(UsageIntentPickGrouping(grouping: grouping)),
              ),
          ],
        ),
      ),
      Card(
        margin: const EdgeInsets.all(16),
        child: _RowTile(row: usage.total, bold: true),
      ),
      if (usage.emptyLabel case final empty?)
        Padding(
          padding: const EdgeInsets.all(16),
          child: Text(empty, style: muted),
        ),
      for (final row in usage.rows) _RowTile(row: row),
      Padding(
        padding: const EdgeInsets.all(16),
        child: Text(usage.note, style: muted),
      ),
    ];
  }
}

/// One day, session, directory or model: cost on the right, tokens and
/// turns beneath the label.
class _RowTile extends StatelessWidget {
  const _RowTile({required this.row, this.bold = false});

  final UsageRowView row;
  final bool bold;

  @override
  Widget build(BuildContext context) {
    final weight = bold ? FontWeight.bold : null;
    return ListTile(
      title: Text.rich(
        TextSpan(
          text: row.label,
          children: [
            if (row.archived)
              TextSpan(
                text: '  archived',
                style: TextStyle(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                  fontWeight: FontWeight.normal,
                ),
              ),
          ],
        ),
        style: TextStyle(fontWeight: weight),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
      ),
      subtitle: Text('${row.tokensLabel} · ${row.turnsLabel}'),
      trailing: Text(row.costLabel, style: TextStyle(fontWeight: weight)),
    );
  }
}
