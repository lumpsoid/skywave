import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef UsageLimitsChannel = PageChannel<UsageLimitsShown, UsageLimitsIntent>;

/// Usage limits: the limits of the account the server's agent runs as, one
/// row per limit with its use, a bar and when it resets, under when they
/// were read. Rust keeps the last ones read and shows them offline; it
/// asks on opening only when none were read, and refresh asks again. The
/// `RouteStack` holds it over the usage page while it is open, and [onBack]
/// closes it.
class LimitsPage extends StatefulWidget {
  const LimitsPage({
    required this.channel,
    required this.link,
    required this.onBack,
    super.key,
  });

  final UsageLimitsChannel channel;
  final AppBarLink link;
  final VoidCallback onBack;

  @override
  State<LimitsPage> createState() => _LimitsPageState();
}

class _LimitsPageState extends State<LimitsPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: reopened during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<UsageLimitsShown> _subscription;

  /// The last limits Rust sent; null before the answer to `Open`.
  UsageLimitsShownLimits? _shown;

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
    widget.channel.send(UsageLimitsIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    super.dispose();
  }

  void _open() => widget.channel.send(
    UsageLimitsIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(UsageLimitsShown shown) => setState(() {
    switch (shown) {
      case UsageLimitsShownFailed(:final message):
        _failure = message;
      case final UsageLimitsShownLimits screen:
        _shown = screen;
    }
  });

  void _send(UsageLimitsIntent intent) {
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
        title: LinkTitle(title: const Text('Usage limits'), link: widget.link),
        actions: [
          ApprovalsButton(link: widget.link),
          IconButton(
            tooltip: 'Refresh',
            icon: const Icon(Icons.refresh),
            onPressed: () => _send(const UsageLimitsIntentRefresh()),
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
                padding: const EdgeInsets.symmetric(vertical: 12),
                children: [
                  if (_shown case final shown?)
                    ...limitsChildren(context, shown.limits),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// The limits as a list's children: where a read stands, when they were
/// read or why there are none, then one tile per limit. Shared by this
/// page and a session's info page.
List<Widget> limitsChildren(BuildContext context, LimitsView limits) {
  final theme = Theme.of(context);
  final muted = theme.textTheme.bodySmall?.copyWith(
    color: theme.colorScheme.onSurfaceVariant,
  );
  return [
    if (limits.statusLabel case final status?)
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
        child: Text(status, style: muted),
      ),
    if (limits.readLabel case final read?)
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
        child: Text(read, style: muted),
      ),
    if (limits.emptyLabel case final empty?)
      Padding(
        padding: const EdgeInsets.all(16),
        child: Text(empty, style: muted),
      ),
    for (final row in limits.rows) _LimitTile(row: row),
  ];
}

/// One limit: its label and use on a line, the bar, then when it resets.
class _LimitTile extends StatelessWidget {
  const _LimitTile({required this.row});

  final LimitRowView row;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final muted = theme.textTheme.bodySmall?.copyWith(
      color: scheme.onSurfaceVariant,
    );
    final color = row.warning ? scheme.error : scheme.primary;
    final fill = row.fillPercent;
    final resets = row.resetsLabel;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  row.label,
                  style: theme.textTheme.titleSmall,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              if (row.percentLabel case final percent?)
                Text(
                  percent,
                  style: theme.textTheme.titleSmall?.copyWith(
                    color: row.warning ? scheme.error : null,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 6),
          if (fill != null)
            ClipRRect(
              borderRadius: BorderRadius.circular(4),
              child: LinearProgressIndicator(
                value: fill / 100,
                minHeight: 8,
                color: color,
                backgroundColor: scheme.surfaceContainerHighest,
                semanticsLabel: row.label,
                semanticsValue: row.percentLabel,
              ),
            )
          else
            Text('use not reported', style: muted),
          if (resets != null) ...[
            const SizedBox(height: 4),
            Text(resets, style: muted),
          ],
        ],
      ),
    );
  }
}
