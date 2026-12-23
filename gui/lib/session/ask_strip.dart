import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/intents.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/pick_rule.dart';
import 'package:skywave_gui/session/section_block.dart';
import 'package:skywave_gui/session/trust_command.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// Preview lines shown until the user expands the preview.
const approvalPreviewLines = 8;

/// The approval the agent waits on, as the Now strip shows it: the state
/// icon and the call (tool, then its argument), Show in chat, what the
/// call will do, then Deny and Approve, the same size, and "Always allow
/// …" one level down as a link, while this device may answer; this
/// device's answer once it did.
///
/// The head and the buttons stay put; only what lies between scrolls when
/// the strip has less height than it needs.
class ApprovalAskView extends StatefulWidget {
  const ApprovalAskView({
    required this.approval,
    required this.sessionId,
    required this.send,
    this.onShowCall,
    super.key,
  });

  final ApprovalPanel approval;
  final String sessionId;
  final SendIntent send;

  /// Reveals the gated call in the timeline; null when it is not there.
  final VoidCallback? onShowCall;

  @override
  State<ApprovalAskView> createState() => _ApprovalAskViewState();
}

class _ApprovalAskViewState extends State<ApprovalAskView> {
  /// The preview shows all its lines.
  bool _expanded = false;

  @override
  void didUpdateWidget(ApprovalAskView old) {
    super.didUpdateWidget(old);
    if (old.approval.approvalId != widget.approval.approvalId) {
      _expanded = false;
    }
  }

  void _resolve(DecisionView decision) =>
      resolveApproval(widget.send, widget.approval, decision);

  @override
  Widget build(BuildContext context) {
    final approval = widget.approval;
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final small = theme.textTheme.bodySmall?.copyWith(color: colors.muted);

    final head = _AskHead(
      onShowCall: widget.onShowCall,
      child: Text.rich(
        TextSpan(
          children: [
            TextSpan(
              text: approval.tool,
              style: const TextStyle(fontWeight: FontWeight.bold),
            ),
            const TextSpan(text: ' '),
            TextSpan(text: approval.title, style: monoText),
          ],
        ),
        style: theme.textTheme.bodyMedium,
        maxLines: 3,
        overflow: TextOverflow.ellipsis,
      ),
    );

    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (approval.from case final from?)
          Padding(
            padding: const EdgeInsets.only(bottom: 4),
            child: Text(
              from,
              style: theme.textTheme.labelMedium?.copyWith(
                color: colors.warning,
              ),
            ),
          ),
        if (approval.detail case final detail?)
          Padding(
            padding: const EdgeInsets.only(bottom: 4),
            child: Text(detail, style: small),
          ),
        // Before what the call will do: the user decides on it, and it is
        // not all of it.
        if (approval.lost case final lost?)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(
                  Icons.warning_amber_rounded,
                  size: 18,
                  color: colors.warning,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    lost,
                    style: theme.textTheme.bodyMedium?.copyWith(
                      color: colors.warning,
                      fontWeight: FontWeight.bold,
                    ),
                  ),
                ),
              ],
            ),
          ),
        if (approval.preview case final preview?)
          ApprovalPreview(
            preview: preview,
            expanded: _expanded,
            onToggle: () => setState(() => _expanded = !_expanded),
            send: widget.send,
          ),
        if (approval.inputLabel case final input?)
          Padding(
            padding: const EdgeInsets.only(top: 4),
            child: Text(input, style: small),
          ),
        // What the approval asked differs from the call shown: Show in chat
        // reveals it, labelled.
        if (approval.askedLabel case final asked?)
          Padding(
            padding: const EdgeInsets.only(top: 4),
            child: Text(asked, style: small?.copyWith(color: colors.warning)),
          ),
      ],
    );

    final links = [
      if (approval.canAnswer && approval.suggestions.isNotEmpty)
        if (approval.alwaysLink case final always?)
          _LinkButton(
            key: const Key('approval-always'),
            label: always,
            onPressed: () => approveAlways(context, widget.send, approval),
          ),
      if (approval.canAnswer && approval.ruleCandidates.isNotEmpty)
        _LinkButton(
          key: const Key('approval-trust'),
          label: 'Trust…',
          onPressed: () =>
              trustAndApprove(context, widget.send, approval, widget.sessionId),
        ),
    ];

    final foot = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (approval.answerLabel case final answer?)
          _Answered(label: answer, outgoing: approval.answer),
        if (approval.canAnswer)
          Row(
            spacing: 8,
            children: [
              Expanded(
                child: _BigButton(
                  key: const Key('approval-deny'),
                  label: 'Deny',
                  icon: Icons.close,
                  keyHint: 'Ctrl+Shift+D',
                  danger: true,
                  onPressed: () => _resolve(DecisionView.deny),
                ),
              ),
              Expanded(
                child: _BigButton(
                  key: const Key('approval-approve'),
                  label: 'Approve',
                  icon: Icons.check,
                  keyHint: 'Ctrl+Shift+A',
                  onPressed: () => _resolve(DecisionView.approve),
                ),
              ),
            ],
          ),
      ],
    );

    return _AskLayout(head: head, body: body, foot: foot, links: links);
  }
}

/// Answers [approval] with [decision], granting the lasting rule [rule]
/// with an approval.
void resolveApproval(
  SendIntent send,
  ApprovalPanel approval,
  DecisionView decision, {
  int? rule,
}) => send.act(
  ActionIntentResolveApproval(
    approvalId: approval.approvalId,
    decision: decision,
    rule: rule,
  ),
);

/// Approves [approval] always: with its one rule at once, or with the rule
/// picked from several.
Future<void> approveAlways(
  BuildContext context,
  SendIntent send,
  ApprovalPanel approval,
) async {
  final suggestions = approval.suggestions;
  if (!approval.alwaysPicks) {
    resolveApproval(
      send,
      approval,
      DecisionView.approve,
      rule: suggestions.first.index,
    );
    return;
  }
  final picked = await pickRule(context, [
    for (final option in suggestions) option.label,
  ]);
  if (picked != null) {
    resolveApproval(
      send,
      approval,
      DecisionView.approve,
      rule: suggestions[picked].index,
    );
  }
}

/// Trusts the prefixes the person keeps, then approves: rules do not
/// re-check an approval already pending, so trusting alone would leave
/// this one waiting.
Future<void> trustAndApprove(
  BuildContext context,
  SendIntent send,
  ApprovalPanel approval,
  String sessionId,
) async {
  final rules = await askTrustCommand(
    context,
    approval.ruleCandidates,
    confirmLabel: 'Trust and approve',
  );
  if (!context.mounted || rules == null || rules.isEmpty) return;
  for (final words in rules) {
    send.act(
      ActionIntentSetSafetyRule(sessionId: sessionId, words: words, on: true),
    );
  }
  resolveApproval(send, approval, DecisionView.approve);
}

/// The approval's preview, cut to [approvalPreviewLines] until expanded.
class ApprovalPreview extends StatelessWidget {
  const ApprovalPreview({
    super.key,
    required this.preview,
    required this.expanded,
    required this.onToggle,
    required this.send,
  });

  final SectionView preview;
  final bool expanded;
  final VoidCallback onToggle;
  final SendIntent send;

  @override
  Widget build(BuildContext context) {
    final hidden = preview.lines.length - approvalPreviewLines;
    final cut = hidden > 0 && !expanded;
    final blob = preview.blob;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SectionBlock(
          section: cut
              ? preview.copyWith(
                  lines: preview.lines.take(approvalPreviewLines).toList(),
                )
              : preview,
          onDownload: blob == null
              ? null
              : () => send.act(ActionIntentDownloadBlob(blobId: blob.blobId)),
          onOpenFull: blob == null
              ? null
              : () => send(GuiIntentOpenFull(blobId: blob.blobId)),
        ),
        if (hidden > 0)
          Align(
            alignment: Alignment.centerLeft,
            child: TextButton.icon(
              style: TextButton.styleFrom(
                visualDensity: VisualDensity.compact,
                padding: const EdgeInsets.symmetric(horizontal: 8),
                tapTargetSize: MaterialTapTargetSize.shrinkWrap,
              ),
              onPressed: onToggle,
              icon: Icon(expanded ? Icons.expand_less : Icons.expand_more),
              label: Text(
                expanded
                    ? 'Show less'
                    : 'Show $hidden more line${hidden == 1 ? '' : 's'}',
              ),
            ),
          ),
      ],
    );
  }
}

/// The question the agent waits on, as the Now strip shows it: the state
/// icon and the question, Show in chat, its options, Other… for an answer
/// of the user's own, and Decline, while this device may answer; this
/// device's answer once it did.
///
/// One question that takes one option is answered by a tap on it. With
/// several questions, or one that takes several options, the picks stay
/// here until Send, which goes once every question has an answer: a
/// single-select question takes one option or the user's own text, the one
/// replacing the other; a multi-select one takes any number of options and
/// text besides. The core drops answers that do not fit.
class QuestionAskView extends StatefulWidget {
  const QuestionAskView({
    required this.question,
    required this.send,
    this.onShowCall,
    super.key,
  });

  final QuestionPanel question;
  final SendIntent send;

  /// Reveals the call that asks in the timeline; null when it is not there.
  final VoidCallback? onShowCall;

  @override
  State<QuestionAskView> createState() => _QuestionAskViewState();
}

class _QuestionAskViewState extends State<QuestionAskView> {
  /// The options picked, by question.
  late List<Set<int>> _picked;

  /// The user's own answer, by question.
  late List<TextEditingController> _own;

  /// The questions whose own answer field is open (Other…).
  late List<bool> _other;

  @override
  void initState() {
    super.initState();
    _reset();
  }

  @override
  void didUpdateWidget(QuestionAskView old) {
    super.didUpdateWidget(old);
    if (old.question.approvalId != widget.question.approvalId) {
      _dispose();
      _reset();
    }
  }

  @override
  void dispose() {
    _dispose();
    super.dispose();
  }

  void _reset() {
    final count = widget.question.questions.length;
    _picked = List.generate(count, (_) => <int>{});
    _own = List.generate(count, (_) => TextEditingController());
    _other = List.filled(count, false);
  }

  void _dispose() {
    for (final own in _own) {
      own.dispose();
    }
  }

  /// One question that takes one option: a tap on an option answers it.
  bool get _oneTap {
    final questions = widget.question.questions;
    return questions.length == 1 && !questions.single.multiSelect;
  }

  String? _ownText(int index) {
    final text = _own[index].text;
    return text.trim().isEmpty ? null : text;
  }

  bool _answered(int index) {
    final given = _picked[index].length + (_ownText(index) == null ? 0 : 1);
    return widget.question.questions[index].multiSelect
        ? given >= 1
        : given == 1;
  }

  bool get _complete =>
      [for (var i = 0; i < _picked.length; i++) _answered(i)]
          .every((answered) => answered);

  void _pick(int index, int option) {
    if (_oneTap) {
      _sendAnswers([
        QuestionAnswerView(picked: [option]),
      ]);
      return;
    }
    setState(() {
      final picked = _picked[index];
      if (widget.question.questions[index].multiSelect) {
        if (!picked.remove(option)) picked.add(option);
        return;
      }
      picked
        ..clear()
        ..add(option);
      _own[index].clear();
    });
  }

  void _write(int index) => setState(() {
    if (!widget.question.questions[index].multiSelect &&
        _ownText(index) != null) {
      _picked[index].clear();
    }
  });

  void _sendAnswers(List<QuestionAnswerView> answers) => widget.send.act(
    ActionIntentAnswerQuestion(
      approvalId: widget.question.approvalId,
      answers: answers,
    ),
  );

  void _send() => _sendAnswers([
    for (var i = 0; i < _picked.length; i++)
      QuestionAnswerView(
        picked: _picked[i].toList()..sort(),
        text: _ownText(i),
      ),
  ]);

  void _decline() => widget.send.act(
    ActionIntentResolveApproval(
      approvalId: widget.question.approvalId,
      decision: DecisionView.deny,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final question = widget.question;
    final questions = question.questions;
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final one = questions.length == 1;
    final enabled = question.canAnswer;

    final head = _AskHead(
      onShowCall: widget.onShowCall,
      child: Text(
        one ? questions.single.text : 'Questions',
        style: theme.textTheme.bodyMedium?.copyWith(
          fontWeight: FontWeight.bold,
        ),
        maxLines: 3,
        overflow: TextOverflow.ellipsis,
      ),
    );

    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (question.from case final from?)
          Padding(
            padding: const EdgeInsets.only(bottom: 4),
            child: Text(
              from,
              style: theme.textTheme.labelMedium?.copyWith(
                color: colors.warning,
              ),
            ),
          ),
        for (var i = 0; i < questions.length; i++)
          _Question(
            question: questions[i],
            // The head says the one question already.
            showText: !one,
            oneTap: _oneTap,
            picked: _picked[i],
            own: _own[i],
            other: _other[i],
            enabled: enabled,
            onPick: (option) => _pick(i, option),
            onOther: () => setState(() => _other[i] = true),
            onWrite: () => _write(i),
          ),
      ],
    );

    // Send for what a tap does not send: picks, or the user's own words.
    final sends = !_oneTap || _other.single;
    final foot = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (question.answerLabel case final answer?)
          _Answered(label: answer, outgoing: question.answer),
        if (enabled)
          Row(
            spacing: 8,
            children: [
              Expanded(
                child: _BigButton(
                  key: const Key('question-decline'),
                  label: 'Decline',
                  keyHint: 'Ctrl+Shift+D',
                  danger: true,
                  onPressed: _decline,
                ),
              ),
              if (sends)
                Expanded(
                  child: _BigButton(
                    key: const Key('question-send'),
                    label: 'Send',
                    onPressed: _complete ? _send : null,
                  ),
                ),
            ],
          ),
      ],
    );

    return _AskLayout(head: head, body: body, foot: foot);
  }
}

/// The strip's height from which the [_AskLayout.links] stay put under the
/// buttons; below it they end what scrolls, so a phone with the keyboard
/// up keeps the head and the buttons on screen.
const askLinksFixedHeight = 200.0;

/// An ask's parts: the head and the foot stay put, the body between them
/// scrolls when the strip is shorter than they need. The links sit under
/// the foot, one level down from its buttons, while the strip has room.
class _AskLayout extends StatelessWidget {
  const _AskLayout({
    required this.head,
    required this.body,
    required this.foot,
    this.links = const [],
  });

  final Widget head;
  final Widget body;
  final Widget foot;
  final List<Widget> links;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final fixed = constraints.maxHeight >= askLinksFixedHeight;
        final row = links.isEmpty
            ? null
            : Wrap(alignment: WrapAlignment.center, children: links);
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            head,
            Flexible(
              // Its scrolling stays in the strip: the app bar tints for
              // the timeline's, and would take this for it.
              child: NotificationListener<ScrollNotification>(
                onNotification: (_) => true,
                child: NotificationListener<ScrollMetricsNotification>(
                  onNotification: (_) => true,
                  child: SingleChildScrollView(
                    primary: false,
                    padding: const EdgeInsets.symmetric(horizontal: 12),
                    child: row == null || fixed
                        ? body
                        : Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [body, row],
                          ),
                  ),
                ),
              ),
            ),
            Padding(
              padding: EdgeInsets.fromLTRB(
                12,
                8,
                12,
                row != null && fixed ? 0 : 8,
              ),
              child: foot,
            ),
            if (row != null && fixed)
              Padding(padding: const EdgeInsets.only(bottom: 4), child: row),
          ],
        );
      },
    );
  }
}

/// An ask's head, the row a working strip shows: the waiting state's icon,
/// what is asked, and Show in chat when the call is in the timeline.
class _AskHead extends StatelessWidget {
  const _AskHead({required this.child, this.onShowCall});

  final Widget child;
  final VoidCallback? onShowCall;

  @override
  Widget build(BuildContext context) {
    return ConstrainedBox(
      constraints: const BoxConstraints(minHeight: 44),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(12, 6, 8, 6),
        child: Row(
          children: [
            const AgentStateIcon(
              state: AgentState.awaitingApproval,
              size: 22,
              key: Key('session-state'),
            ),
            const SizedBox(width: 10),
            Expanded(child: child),
            if (onShowCall case final show?) ...[
              const SizedBox(width: 8),
              _ShowInChat(onPressed: show),
            ],
          ],
        ),
      ),
    );
  }
}

/// Show in chat, a pill as the strip's background count.
class _ShowInChat extends StatelessWidget {
  const _ShowInChat({required this.onPressed});

  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Material(
      key: const Key('ask-show-call'),
      color: theme.colorScheme.surfaceContainerHighest,
      shape: const StadiumBorder(),
      child: InkWell(
        customBorder: const StadiumBorder(),
        onTap: onPressed,
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 30),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 10),
            child: Center(
              widthFactor: 1,
              child: Text('Show in chat', style: theme.textTheme.labelMedium),
            ),
          ),
        ),
      ),
    );
  }
}

/// Deny, Approve, Decline or Send: tall, an equal share of the row, the
/// label scaled down rather than wrapped. A key that answers it is in the
/// tooltip, and on the button where a hardware keyboard is the norm.
class _BigButton extends StatelessWidget {
  const _BigButton({
    required this.label,
    required this.onPressed,
    this.icon,
    this.keyHint,
    this.danger = false,
    super.key,
  });

  final String label;
  final VoidCallback? onPressed;
  final IconData? icon;
  final String? keyHint;

  /// Outlined in the error colour; otherwise filled.
  final bool danger;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final hint = keyHint;
    final content = FittedBox(
      fit: BoxFit.scaleDown,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (icon case final icon?) ...[
            Icon(icon, size: 18),
            const SizedBox(width: 6),
          ],
          Text(label, maxLines: 1),
          if (hint != null && enterSends) ...[
            const SizedBox(width: 8),
            Opacity(
              opacity: 0.65,
              child: Text(hint, style: theme.textTheme.labelSmall),
            ),
          ],
        ],
      ),
    );
    const size = Size.fromHeight(44);
    const padding = EdgeInsets.symmetric(horizontal: 8);
    final button = danger
        ? OutlinedButton(
            style: OutlinedButton.styleFrom(
              minimumSize: size,
              padding: padding,
              foregroundColor: scheme.error,
            ),
            onPressed: onPressed,
            child: content,
          )
        : FilledButton(
            style: FilledButton.styleFrom(minimumSize: size, padding: padding),
            onPressed: onPressed,
            child: content,
          );
    return hint == null
        ? button
        : Tooltip(message: '$label ($hint)', child: button);
  }
}

/// A control one level down from the buttons: text only.
class _LinkButton extends StatelessWidget {
  const _LinkButton({required this.label, required this.onPressed, super.key});

  final String label;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    return TextButton(
      style: TextButton.styleFrom(visualDensity: VisualDensity.compact),
      onPressed: onPressed,
      child: Text(label, textAlign: TextAlign.center),
    );
  }
}

/// This device's answer: how far it got, then what it was.
class _Answered extends StatelessWidget {
  const _Answered({required this.label, this.outgoing});

  final String label;
  final OutgoingView? outgoing;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Row(
        children: [
          if (outgoing case final outgoing?) ...[
            StateBadge(
              label: outgoing.label,
              color: colors.outgoing(outgoing.state),
            ),
            const SizedBox(width: 8),
          ],
          Expanded(child: Text(label, style: theme.textTheme.bodyMedium)),
        ],
      ),
    );
  }
}

/// One question: its header and, among several, its text; its options as
/// tiles; and Other…, which opens a field for the user's own answer.
class _Question extends StatelessWidget {
  const _Question({
    required this.question,
    required this.showText,
    required this.oneTap,
    required this.picked,
    required this.own,
    required this.other,
    required this.enabled,
    required this.onPick,
    required this.onOther,
    required this.onWrite,
  });

  final QuestionView question;
  final bool showText;

  /// A tap on an option answers: no mark of what is picked.
  final bool oneTap;
  final Set<int> picked;
  final TextEditingController own;

  /// The own answer's field is open.
  final bool other;
  final bool enabled;
  final ValueChanged<int> onPick;
  final VoidCallback onOther;
  final VoidCallback onWrite;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final small = theme.textTheme.bodySmall?.copyWith(color: colors.muted);
    final multi = question.multiSelect;
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (question.header.isNotEmpty)
            Text(
              question.header,
              style: theme.textTheme.labelMedium?.copyWith(color: colors.muted),
            ),
          if (showText) Text(question.text, style: theme.textTheme.bodyLarge),
          if (!oneTap)
            Padding(
              padding: const EdgeInsets.only(bottom: 4),
              child: Text(multi ? 'Pick any' : 'Pick one', style: small),
            ),
          for (var o = 0; o < question.options.length; o++)
            _OptionTile(
              option: question.options[o],
              mark: oneTap
                  ? null
                  : switch ((multi, picked.contains(o))) {
                      (true, true) => Icons.check_box,
                      (true, false) => Icons.check_box_outline_blank,
                      (false, true) => Icons.radio_button_checked,
                      (false, false) => Icons.radio_button_unchecked,
                    },
              picked: picked.contains(o),
              onTap: enabled ? () => onPick(o) : null,
            ),
          if (other || own.text.isNotEmpty)
            TextField(
              controller: own,
              enabled: enabled,
              autofocus: other,
              onChanged: (_) => onWrite(),
              decoration: InputDecoration(
                isDense: true,
                labelText: multi
                    ? 'Also, in your own words'
                    : 'Or your own answer',
              ),
            )
          else if (enabled)
            Align(
              alignment: Alignment.centerLeft,
              child: _LinkButton(
                key: const Key('question-other'),
                label: 'Other…',
                onPressed: onOther,
              ),
            ),
        ],
      ),
    );
  }
}

/// An option as a tile: its label, its description and preview beneath,
/// and, where picks wait for Send, its mark.
class _OptionTile extends StatelessWidget {
  const _OptionTile({
    required this.option,
    required this.mark,
    required this.picked,
    required this.onTap,
  });

  final QuestionOptionView option;
  final IconData? mark;
  final bool picked;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colors = SkyColors.of(context);
    final small = theme.textTheme.bodySmall?.copyWith(color: colors.muted);
    final mono = theme.textTheme.bodySmall?.copyWith(
      fontFamily: monoFamily,
      fontFamilyFallback: monoFallback,
    );
    final shape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(10),
      side: BorderSide(color: picked ? scheme.primary : scheme.outlineVariant),
    );
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Material(
        type: MaterialType.transparency,
        shape: shape,
        child: InkWell(
          customBorder: shape,
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (mark case final mark?) ...[
                  Icon(mark, size: 20),
                  const SizedBox(width: 8),
                ],
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Text(option.label),
                      if (option.description.isNotEmpty)
                        Text(option.description, style: small),
                      if (option.preview case final preview?)
                        Container(
                          margin: const EdgeInsets.only(top: 4),
                          padding: const EdgeInsets.all(8),
                          color: scheme.surfaceContainerHighest,
                          child: SingleChildScrollView(
                            scrollDirection: Axis.horizontal,
                            child: Text(preview, style: mono),
                          ),
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
