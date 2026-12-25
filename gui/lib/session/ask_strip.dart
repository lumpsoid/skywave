import 'package:material_ui/material_ui.dart';
import 'package:skywave_gui/session/composer.dart';
import 'package:skywave_gui/session/look.dart';
import 'package:skywave_gui/session/markdown_body.dart';
import 'package:skywave_gui/session/section_block.dart';
import 'package:skywave_gui/src/bindings/bindings.dart';

/// The approval the agent waits on, as the Now strip shows it: the state
/// icon and the call (tool, then its argument), Show in chat, what the
/// call will do, then Deny and Approve, the same size, and "Always allow
/// …" one level down as a link, while this device may answer; this
/// device's answer once it did.
///
/// The head and the buttons stay put; only what lies between scrolls when
/// the strip has less height than it needs.
class ApprovalAskView extends StatelessWidget {
  const ApprovalAskView({
    required this.approval,
    required this.onResolve,
    required this.onAlways,
    required this.onTrust,
    required this.onDownload,
    required this.onOpenFull,
    required this.links,
    this.onShowCall,
    super.key,
  });

  final ApprovalPromptView approval;
  final ValueChanged<DecisionView> onResolve;

  /// Approves with one of the lasting rules offered.
  final VoidCallback onAlways;

  /// Trusts the call's commands, then approves.
  final VoidCallback onTrust;

  /// Downloads the preview's blob, or opens the whole of it.
  final ValueChanged<String> onDownload;
  final ValueChanged<String> onOpenFull;

  /// Where a link in the preview that did not open is told.
  final LinkFailures links;

  /// Reveals the gated call in the timeline; null when it is not there.
  final VoidCallback? onShowCall;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final small = theme.textTheme.bodySmall?.copyWith(color: colors.muted);

    final head = _AskHead(
      onShowCall: onShowCall,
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
          SectionBlock(
            section: preview,
            links: this.links,
            onDownload: switch (preview.blob) {
              final blob? => () => onDownload(blob.blobId),
              null => null,
            },
            onOpenFull: switch (preview.blob) {
              final blob? => () => onOpenFull(blob.blobId),
              null => null,
            },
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
      if (approval.always case final always?)
        _LinkButton(
          key: const Key('approval-always'),
          label: always.label,
          onPressed: onAlways,
        ),
      if (approval.commands.isNotEmpty)
        _LinkButton(
          key: const Key('approval-trust'),
          label: 'Trust…',
          onPressed: onTrust,
        ),
    ];

    final foot = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (approval.answer case final answer?) _Answered(answer: answer),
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
                  onPressed: () => onResolve(DecisionView.deny),
                ),
              ),
              Expanded(
                child: _BigButton(
                  key: const Key('approval-approve'),
                  label: 'Approve',
                  icon: Icons.check,
                  keyHint: 'Ctrl+Shift+A',
                  onPressed: () => onResolve(DecisionView.approve),
                ),
              ),
            ],
          ),
      ],
    );

    return _AskLayout(head: head, body: body, foot: foot, links: links);
  }
}

/// The question the agent waits on, as the Now strip shows it: the state
/// icon and the question, Show in chat, its options, Other… for an answer
/// of the user's own, and Decline, while this device may answer; this
/// device's answer once it did.
///
/// Rust keeps the picks and words and says whether a tap answers and whether
/// they can be sent. Held here are the text fields, and which are open.
class QuestionAskView extends StatefulWidget {
  const QuestionAskView({
    required this.question,
    required this.onPick,
    required this.onWrite,
    required this.onSend,
    required this.onDecline,
    this.onShowCall,
    super.key,
  });

  final SessionQuestionView question;

  /// Picks an option of a part, or takes the pick back.
  final void Function(int part, int option, {required bool on}) onPick;

  /// The user's own words for a part, as edited.
  final void Function(int part, String text) onWrite;
  final VoidCallback onSend;
  final VoidCallback onDecline;

  /// Reveals the call that asks in the timeline; null when it is not there.
  final VoidCallback? onShowCall;

  @override
  State<QuestionAskView> createState() => _QuestionAskViewState();
}

class _QuestionAskViewState extends State<QuestionAskView> {
  /// The user's own answer, by part.
  late List<TextEditingController> _own;

  /// The parts whose own answer field was opened (Other…).
  late List<bool> _other;

  @override
  void initState() {
    super.initState();
    _reset();
  }

  @override
  void didUpdateWidget(QuestionAskView old) {
    super.didUpdateWidget(old);
    if (old.question.questionId != widget.question.questionId) {
      _dispose();
      _reset();
      return;
    }
    for (final (i, part) in widget.question.parts.indexed) {
      // It only grows, but for a hub that restarted and has no words: what was
      // typed stays then.
      if (part.own.rev > old.question.parts[i].own.rev) {
        _own[i].text = part.own.text;
      }
    }
  }

  @override
  void dispose() {
    _dispose();
    super.dispose();
  }

  void _reset() {
    final parts = widget.question.parts;
    _own = [
      for (final part in parts) TextEditingController(text: part.own.text),
    ];
    _other = List.filled(parts.length, false);
  }

  void _dispose() {
    for (final own in _own) {
      own.dispose();
    }
  }

  /// The field for the user's own answer to [part] shows.
  bool _writes(int part) => _other[part] || _own[part].text.isNotEmpty;

  void _write(int part, String text) {
    // Emptied, the field stays.
    setState(() => _other[part] = true);
    widget.onWrite(part, text);
  }

  @override
  Widget build(BuildContext context) {
    final question = widget.question;
    final parts = question.parts;
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final enabled = question.canAnswer;

    final head = _AskHead(
      onShowCall: widget.onShowCall,
      child: Text(
        question.title,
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
        for (var i = 0; i < parts.length; i++)
          _Question(
            part: parts[i],
            oneTap: question.oneTap,
            own: _own[i],
            writes: _writes(i),
            autofocus: _other[i],
            enabled: enabled,
            onPick: (option, {required on}) => widget.onPick(i, option, on: on),
            onOther: () => setState(() => _other[i] = true),
            onWrite: (text) => _write(i, text),
          ),
      ],
    );

    // Send for what a tap does not send: picks, or the user's own words.
    final sends = !question.oneTap || _writes(0);
    final foot = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (question.answer case final answer?) _Answered(answer: answer),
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
                  onPressed: widget.onDecline,
                ),
              ),
              if (sends)
                Expanded(
                  child: _BigButton(
                    key: const Key('question-send'),
                    label: 'Send',
                    onPressed: question.canSend ? widget.onSend : null,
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
  const _Answered({required this.answer});

  final GivenAnswerView answer;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Row(
        children: [
          StateBadge(
            label: answer.outgoing.label,
            color: colors.outgoing(answer.outgoing.state),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Text(answer.label, style: theme.textTheme.bodyMedium),
          ),
        ],
      ),
    );
  }
}

/// One question: its header and, where Rust says to show it, its text; its options as
/// tiles; and Other…, which opens a field for the user's own answer.
class _Question extends StatelessWidget {
  const _Question({
    required this.part,
    required this.oneTap,
    required this.own,
    required this.writes,
    required this.autofocus,
    required this.enabled,
    required this.onPick,
    required this.onOther,
    required this.onWrite,
  });

  final QuestionPartView part;

  /// A tap on an option answers: no mark of what is picked.
  final bool oneTap;
  final TextEditingController own;

  /// The own answer's field shows, and takes the keyboard as it opens.
  final bool writes;
  final bool autofocus;
  final bool enabled;
  final void Function(int option, {required bool on}) onPick;
  final VoidCallback onOther;
  final ValueChanged<String> onWrite;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = SkyColors.of(context);
    final small = theme.textTheme.bodySmall?.copyWith(color: colors.muted);
    final multi = part.multiSelect;
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (part.header.isNotEmpty)
            Text(
              part.header,
              style: theme.textTheme.labelMedium?.copyWith(color: colors.muted),
            ),
          if (part.showText) Text(part.text, style: theme.textTheme.bodyLarge),
          if (!oneTap)
            Padding(
              padding: const EdgeInsets.only(bottom: 4),
              child: Text(multi ? 'Pick any' : 'Pick one', style: small),
            ),
          for (final (o, option) in part.options.indexed)
            _OptionTile(
              option: option,
              mark: oneTap
                  ? null
                  : switch ((multi, option.picked)) {
                      (true, true) => Icons.check_box,
                      (true, false) => Icons.check_box_outline_blank,
                      (false, true) => Icons.radio_button_checked,
                      (false, false) => Icons.radio_button_unchecked,
                    },
              onTap: enabled ? () => onPick(o, on: !option.picked) : null,
            ),
          if (writes)
            TextField(
              controller: own,
              enabled: enabled,
              autofocus: autofocus,
              onChanged: onWrite,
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
    required this.onTap,
  });

  final QuestionChoiceView option;
  final IconData? mark;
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
      side: BorderSide(
        color: option.picked ? scheme.primary : scheme.outlineVariant,
      ),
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
