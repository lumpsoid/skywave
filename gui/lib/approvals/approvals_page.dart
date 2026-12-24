import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/approvals/approval_panel.dart';
import 'package:skywave_gui/link/app_bar_link.dart';
import 'package:skywave_gui/link/link_status.dart';
import 'package:skywave_gui/page_channel.dart';
import 'package:skywave_gui/screen/readable_width.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/pick_rule.dart';
import 'package:skywave_gui/session/trust_command.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';
import 'package:skywave_gui/ui/failure_note.dart';

typedef ApprovalsChannel = PageChannel<ApprovalsShown, ApprovalsIntent>;

/// The approvals waiting in every session, oldest first: each one's session
/// title with Open, then its panel (answered here, Trust… included) or the
/// note that says where it is answered. Rust sends the list; an answered
/// approval leaves it. An answer names its approval, so one to an approval
/// that no longer waits changes nothing. The `RouteStack` holds the page over
/// the one its bell was tapped on, and [onBack] closes it.
class ApprovalsPage extends StatefulWidget {
  const ApprovalsPage({
    required this.channel,
    required this.link,
    required this.onBack,
    required this.onOpenSession,
    super.key,
  });

  final ApprovalsChannel channel;
  final AppBarLink link;
  final VoidCallback onBack;
  final void Function(String sessionId) onOpenSession;

  @override
  State<ApprovalsPage> createState() => _ApprovalsPageState();
}

class _ApprovalsPageState extends State<ApprovalsPage> {
  /// The openings of the page in this run of the app.
  static int _visits = 0;

  /// Names this opening in `Open` and `Close`: opened again during its exit
  /// animation, the new page's `Open` comes before this one's `Close`.
  final int _visit = ++_visits;

  late final StreamSubscription<ApprovalsShown> _subscription;

  /// The last list Rust sent; null before the answer to `Open`.
  ApprovalsShownList? _list;

  /// Why the last answer was not given, shown until the user's next one:
  /// on the page, and in a link's dialog over it.
  final _failure = ValueNotifier<String?>(null);

  /// Where a prompt's link that did not open is told: Rust words it, and
  /// the link's dialog shows [_failure], its answer.
  late final _links = LinkFailures(
    report: (reason) => _answer(ApprovalsIntentLinkNotOpened(reason: reason)),
    failure: _failure,
  );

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
    widget.channel.send(ApprovalsIntentClose(visit: _visit));
    unawaited(_subscription.cancel());
    _failure.dispose();
    super.dispose();
  }

  void _open() => widget.channel.send(
    ApprovalsIntentOpen(epoch: widget.channel.epoch.value, visit: _visit),
  );

  void _onShown(ApprovalsShown shown) {
    switch (shown) {
      case ApprovalsShownFailed(:final message):
        setState(() => _failure.value = message);
      case final ApprovalsShownList list:
        setState(() => _list = list);
    }
  }

  void _answer(ApprovalsIntent intent) {
    setState(() => _failure.value = null);
    widget.channel.send(intent);
  }

  void _resolve(String approvalId, DecisionView decision, {int? rule}) =>
      _answer(
        ApprovalsIntentResolve(
          approvalId: approvalId,
          decision: decision,
          rule: rule,
        ),
      );

  /// Approves with the one rule offered, or with the one picked from several.
  Future<void> _approveAlways(
    String approvalId,
    ApprovalPromptView prompt,
  ) async {
    final rule = await ruleToAlwaysAllow(context, prompt);
    if (!mounted || rule == null) return;
    _resolve(approvalId, DecisionView.approve, rule: rule);
  }

  /// Trusts the prefixes the user keeps, and approves.
  Future<void> _trust(String approvalId, List<List<String>> commands) async {
    final rules = await askTrustCommand(
      context,
      commands,
      confirmLabel: 'Trust and approve',
    );
    if (!mounted || rules == null || rules.isEmpty) return;
    _answer(
      ApprovalsIntentTrustAndApprove(approvalId: approvalId, rules: rules),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        leading: BackButton(onPressed: widget.onBack),
        toolbarHeight: LinkTitle.toolbarHeight(context),
        flexibleSpace: LinkProgress(link: widget.link),
        title: LinkTitle(title: const Text('Approvals'), link: widget.link),
      ),
      body: ReadableWidth(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_failure.value case final failure?)
              FailureNote(message: failure),
            Expanded(
              child: switch (_list) {
                null => const SizedBox.shrink(),
                ApprovalsShownList(:final emptyLabel?) => _Empty(
                  label: emptyLabel,
                ),
                ApprovalsShownList(:final items) => ListView.builder(
                  padding: const EdgeInsets.symmetric(vertical: 8),
                  itemCount: items.length,
                  itemBuilder: (context, i) => _item(items[i]),
                ),
              },
            ),
          ],
        ),
      ),
    );
  }

  Widget _item(WaitingApprovalView item) {
    final theme = Theme.of(context);
    final id = item.approvalId;
    return Column(
      key: ValueKey(id),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  item.sessionTitle,
                  style: theme.textTheme.titleSmall,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              TextButton.icon(
                key: Key('approvals-open-$id'),
                icon: const Icon(Icons.open_in_new, size: 18),
                label: const Text('Open'),
                onPressed: () => widget.onOpenSession(item.sessionId),
              ),
            ],
          ),
        ),
        switch (item.ask) {
          // A list gives its children unbounded height, and the panel's body
          // needs a bound to scroll within.
          ApprovalAskHere(:final prompt) => ConstrainedBox(
            constraints: const BoxConstraints(maxHeight: 420),
            child: ApprovalPanelView(
              key: ValueKey('panel-$id'),
              prompt: prompt,
              onApprove: () => _resolve(id, DecisionView.approve),
              onDeny: () => _resolve(id, DecisionView.deny),
              onAlways: () => _approveAlways(id, prompt),
              onTrust: () => _trust(id, prompt.commands),
              links: _links,
            ),
          ),
          ApprovalAskInSession(:final note) => Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
            child: Text(
              note,
              style: theme.textTheme.bodyMedium?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          // rinf's classes aren't sealed.
          _ => const SizedBox.shrink(),
        },
      ],
    );
  }
}

class _Empty extends StatelessWidget {
  const _Empty({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Column(
        key: const Key('approvals-empty'),
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.task_alt, size: 48),
          const SizedBox(height: 8),
          Text(label, style: Theme.of(context).textTheme.bodyLarge),
        ],
      ),
    );
  }
}
